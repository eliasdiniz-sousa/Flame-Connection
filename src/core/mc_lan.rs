use std::collections::HashMap;
use std::net::{Ipv4Addr, SocketAddr, SocketAddrV4};
use std::sync::Arc;
use std::time::{Duration, Instant};

use socket2::{Domain, Protocol, Socket, Type};
use tokio::net::{TcpListener, TcpStream, UdpSocket};
use tokio::sync::{mpsc, Mutex};
use tokio::task::JoinHandle;
use tokio_util::sync::CancellationToken;

pub const MC_MULTICAST_ADDR: Ipv4Addr = Ipv4Addr::new(224, 0, 2, 60);
pub const MC_MULTICAST_PORT: u16 = 4445;
pub const FLAME_MOTD_PREFIX: &str = "[Flame";

#[derive(Debug, Clone)]
pub struct LocalLanDetected {
    pub motd: String,
    pub port: u16,
}

#[derive(Debug, Clone)]
pub struct RemoteLanWorld {
    pub owner_name: String,
    pub owner_ip: Ipv4Addr,
    pub motd: String,
    pub remote_port: u16,
    pub local_proxy_port: u16,
    pub last_seen: Instant,
}

/// Parses a Minecraft Java LAN multicast packet:
/// `[MOTD]World Name[/MOTD][AD]51234[/AD]`
///
/// Ignores packets starting with `[Flame` to prevent feedback loops.
pub fn parse_mc_lan_packet(payload: &str) -> Option<(String, u16)> {
    let motd_start = payload.find("[MOTD]")? + "[MOTD]".len();
    let motd_end = payload[motd_start..].find("[/MOTD]")? + motd_start;
    let motd = payload[motd_start..motd_end].trim();

    if motd.starts_with(FLAME_MOTD_PREFIX) {
        return None;
    }

    let ad_start = payload.find("[AD]")? + "[AD]".len();
    let ad_end = payload[ad_start..].find("[/AD]")? + ad_start;
    let port = payload[ad_start..ad_end].trim().parse::<u16>().ok()?;
    if port == 0 {
        return None;
    }

    Some((motd.to_string(), port))
}

pub fn format_mc_lan_packet(owner_name: &str, motd: &str, local_port: u16) -> String {
    format!("[MOTD]{FLAME_MOTD_PREFIX} {owner_name}] {motd}[/MOTD][AD]{local_port}[/AD]")
}

struct RemoteEntry {
    world: RemoteLanWorld,
    proxy_task: JoinHandle<()>,
}

/// Bridges Minecraft Java Edition LAN multicast announcements across Flame Connect.
pub struct McLanBridge {
    entries: Arc<Mutex<HashMap<(Ipv4Addr, u16), RemoteEntry>>>,
    note: Option<String>,
}

impl McLanBridge {
    pub fn start(cancel: CancellationToken) -> (Self, mpsc::Receiver<LocalLanDetected>) {
        let entries: Arc<Mutex<HashMap<(Ipv4Addr, u16), RemoteEntry>>> =
            Arc::new(Mutex::new(HashMap::new()));
        let (local_tx, local_rx) = mpsc::channel::<LocalLanDetected>(16);

        let note = match create_multicast_socket() {
            Ok(sock) => {
                let sock = Arc::new(sock);

                let sock_rx = sock.clone();
                let cancel_rx = cancel.clone();
                tokio::spawn(async move {
                    let mut buf = [0u8; 1500];
                    let mut last_sent: Option<(String, u16, Instant)> = None;
                    loop {
                        tokio::select! {
                            _ = cancel_rx.cancelled() => break,
                            res = sock_rx.recv_from(&mut buf) => {
                                let Ok((n, _src)) = res else { continue; };
                                let Ok(text) = std::str::from_utf8(&buf[..n]) else { continue; };
                                let Some((motd, port)) = parse_mc_lan_packet(text) else { continue; };

                                let should_send = !matches!(
                                    &last_sent,
                                    Some((prev_motd, prev_port, ts))
                                        if prev_motd == &motd
                                            && *prev_port == port
                                            && ts.elapsed() < Duration::from_millis(2500)
                                );
                                if should_send {
                                    last_sent = Some((motd.clone(), port, Instant::now()));
                                    let _ = local_tx.send(LocalLanDetected { motd, port }).await;
                                }
                            }
                        }
                    }
                });

                let entries_bg = entries.clone();
                let sock_tx = sock;
                let cancel_tx = cancel;
                tokio::spawn(async move {
                    let target =
                        SocketAddr::V4(SocketAddrV4::new(MC_MULTICAST_ADDR, MC_MULTICAST_PORT));
                    let mut tick = tokio::time::interval(Duration::from_millis(1500));
                    loop {
                        tokio::select! {
                            _ = cancel_tx.cancelled() => {
                                let mut map = entries_bg.lock().await;
                                for (_, entry) in map.drain() {
                                    entry.proxy_task.abort();
                                }
                                break;
                            }
                            _ = tick.tick() => {
                                let mut map = entries_bg.lock().await;
                                let stale: Vec<(Ipv4Addr, u16)> = map
                                    .iter()
                                    .filter(|(_, e)| e.world.last_seen.elapsed() > Duration::from_secs(8))
                                    .map(|(k, _)| *k)
                                    .collect();
                                for key in stale {
                                    if let Some(removed) = map.remove(&key) {
                                        removed.proxy_task.abort();
                                    }
                                }
                                for entry in map.values() {
                                    let pkt = format_mc_lan_packet(
                                        &entry.world.owner_name,
                                        &entry.world.motd,
                                        entry.world.local_proxy_port,
                                    );
                                    let _ = sock_tx.send_to(pkt.as_bytes(), target).await;
                                }
                            }
                        }
                    }
                });

                None
            }
            Err(err) => Some(format!(
                "Descoberta LAN automática indisponível ({err}). Use Conexão Direta pelo IP virtual."
            )),
        };

        (Self { entries, note }, local_rx)
    }

    pub fn note(&self) -> Option<&str> {
        self.note.as_deref()
    }

    pub async fn upsert_remote_world(
        &self,
        owner_name: String,
        owner_ip: Ipv4Addr,
        motd: String,
        remote_port: u16,
    ) {
        let key = (owner_ip, remote_port);
        let mut map = self.entries.lock().await;
        if let Some(entry) = map.get_mut(&key) {
            entry.world.owner_name = owner_name;
            entry.world.motd = motd;
            entry.world.last_seen = Instant::now();
            return;
        }

        // Bind 0.0.0.0:0 so local Minecraft clients connecting to the multicast sender IP succeed.
        let listener = match TcpListener::bind(SocketAddrV4::new(Ipv4Addr::UNSPECIFIED, 0)).await {
            Ok(l) => l,
            Err(_) => return,
        };
        let local_proxy_port = match listener.local_addr() {
            Ok(addr) => addr.port(),
            Err(_) => return,
        };

        let remote_addr = SocketAddr::V4(SocketAddrV4::new(owner_ip, remote_port));
        let proxy_task = tokio::spawn(async move {
            loop {
                let Ok((mut inbound, _)) = listener.accept().await else {
                    break;
                };
                tokio::spawn(async move {
                    if let Ok(mut outbound) = TcpStream::connect(remote_addr).await {
                        let _ = tokio::io::copy_bidirectional(&mut inbound, &mut outbound).await;
                    }
                });
            }
        });

        map.insert(
            key,
            RemoteEntry {
                world: RemoteLanWorld {
                    owner_name,
                    owner_ip,
                    motd,
                    remote_port,
                    local_proxy_port,
                    last_seen: Instant::now(),
                },
                proxy_task,
            },
        );
    }

    pub async fn list_remote_worlds(&self) -> Vec<RemoteLanWorld> {
        let map = self.entries.lock().await;
        map.values().map(|e| e.world.clone()).collect()
    }
}

fn create_multicast_socket() -> std::io::Result<UdpSocket> {
    let socket = Socket::new(Domain::IPV4, Type::DGRAM, Some(Protocol::UDP))?;
    socket.set_reuse_address(true)?;
    #[cfg(all(unix, not(target_os = "solaris"), not(target_os = "illumos")))]
    {
        let _ = socket.set_reuse_port(true);
    }
    socket.set_nonblocking(true)?;
    let bind_addr = SocketAddrV4::new(Ipv4Addr::UNSPECIFIED, MC_MULTICAST_PORT);
    socket.bind(&bind_addr.into())?;
    socket.join_multicast_v4(&MC_MULTICAST_ADDR, &Ipv4Addr::UNSPECIFIED)?;
    socket.set_multicast_loop_v4(true)?;
    let std_sock: std::net::UdpSocket = socket.into();
    UdpSocket::from_std(std_sock)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_standard_minecraft_lan_packet() {
        let pkt = "[MOTD]Elias - Survival[/MOTD][AD]45719[/AD]";
        let parsed = parse_mc_lan_packet(pkt).expect("valid");
        assert_eq!(parsed.0, "Elias - Survival");
        assert_eq!(parsed.1, 45719);
    }

    #[test]
    fn ignores_flame_rebroadcast() {
        let formatted = format_mc_lan_packet("Elias", "Survival", 45719);
        assert_eq!(
            formatted,
            "[MOTD][Flame Elias] Survival[/MOTD][AD]45719[/AD]"
        );
        assert!(parse_mc_lan_packet(&formatted).is_none());
    }
}
