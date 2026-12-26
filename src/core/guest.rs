use std::collections::HashMap;
use std::net::Ipv4Addr;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{bail, Context, Result};
use tokio::sync::{mpsc, Mutex, RwLock};
use tokio_util::sync::CancellationToken;

use crate::core::files::{
    downloads_dir, prepare_local_file_with_limit, read_file_stream_header, receive_file_from_quic,
    sanitize_filename, short_blake3, stream_file_to_quic, FileStreamHeader, PreparedFile,
};
use crate::core::mc_lan::McLanBridge;
use crate::core::packet::{is_in_subnet, is_subnet_broadcast, parse_ipv4, prefix_mask};
use crate::core::protocol::{
    compute_password_proof, read_control_msg, write_control_msg, ControlMessage, InviteCode, ALPN,
};
use crate::core::security::sanitize_nickname;
use crate::core::state::{
    EngineCommand, FileTransferStatus, LanWorld, PeerInfo, RoomStatus, SharedFileInfo,
    SharedSnapshot,
};
use crate::core::storage::{
    DEFAULT_FILE_SIZE_MIB, MAX_FILE_SIZE_MIB, MAX_MTU, MIN_FILE_SIZE_MIB, MIN_MTU,
};
use crate::core::transport::{
    build_endpoint, inspect_connection_metrics, send_ip_packet, spawn_packet_receiver, RelayOption,
};
use crate::core::tun::{create_tun, detect_linux_ufw_warning, TunBackend};

const TYPING_EXPIRY: Duration = Duration::from_secs(4);

#[derive(Debug, Clone)]
pub struct GuestConfig {
    pub peer_name: String,
    pub invite_code: String,
    pub password: Option<String>,
    pub mtu_override: Option<u16>,
    pub enable_mc_lan_bridge: bool,
    pub file_bandwidth_limit_mbps: u32,
    pub max_file_size_mib: u32,
    pub custom_download_dir: Option<PathBuf>,
}

impl Default for GuestConfig {
    fn default() -> Self {
        Self {
            peer_name: "Convidado".to_string(),
            invite_code: String::new(),
            password: None,
            mtu_override: None,
            enable_mc_lan_bridge: true,
            file_bandwidth_limit_mbps: 0,
            max_file_size_mib: DEFAULT_FILE_SIZE_MIB,
            custom_download_dir: None,
        }
    }
}

pub async fn run_guest(
    config: GuestConfig,
    snapshot: SharedSnapshot,
    cmd_rx: mpsc::UnboundedReceiver<EngineCommand>,
    cancel: CancellationToken,
) -> Result<()> {
    let invite = InviteCode::decode(&config.invite_code)?;
    let relay = RelayOption::from_optional_url(invite.custom_relay.clone());
    run_guest_inner(config, relay, None, None, snapshot, cmd_rx, cancel).await
}

pub async fn run_guest_with_backend(
    config: GuestConfig,
    tun: Arc<dyn TunBackend>,
    relay: RelayOption,
    downloads_dir_override: Option<PathBuf>,
    snapshot: SharedSnapshot,
    cmd_rx: mpsc::UnboundedReceiver<EngineCommand>,
    cancel: CancellationToken,
) -> Result<()> {
    run_guest_inner(
        config,
        relay,
        Some(tun),
        downloads_dir_override,
        snapshot,
        cmd_rx,
        cancel,
    )
    .await
}

async fn run_guest_inner(
    mut config: GuestConfig,
    relay: RelayOption,
    injected_tun: Option<Arc<dyn TunBackend>>,
    downloads_dir_override: Option<PathBuf>,
    snapshot: SharedSnapshot,
    mut cmd_rx: mpsc::UnboundedReceiver<EngineCommand>,
    cancel: CancellationToken,
) -> Result<()> {
    config.peer_name = sanitize_nickname(&config.peer_name);
    let invite = InviteCode::decode(&config.invite_code)?;
    {
        let mut snap = snapshot.write().await;
        snap.room_name = invite.room_name.clone();
        snap.peer_name = config.peer_name.clone();
        snap.invite_code = config.invite_code.trim().to_string();
        snap.status = RoomStatus::Connecting;
        snap.security.ufw_warning = detect_linux_ufw_warning();
        snap.push_log(format!("Conectando à rede '{}'...", invite.room_name));
    }

    let endpoint = build_endpoint(relay).await?;
    let conn = endpoint
        .connect(invite.endpoint_addr, ALPN)
        .await
        .context("não foi possível conectar ao host da rede")?;

    let (mut ctrl_send, mut ctrl_recv) = conn
        .open_bi()
        .await
        .context("falha ao abrir canal de controle")?;

    // QUIC streams are lazy: send ClientHello first so host accept_bi() wakes up.
    write_control_msg(&mut ctrl_send, &ControlMessage::ClientHello).await?;

    let Some(ControlMessage::HelloChallenge {
        nonce,
        room_name,
        requires_password,
    }) = read_control_msg(&mut ctrl_recv).await?
    else {
        bail!("host encerrou handshake inesperadamente");
    };

    let password_proof = if requires_password {
        let pass = config
            .password
            .as_deref()
            .filter(|p| !p.is_empty())
            .ok_or_else(|| anyhow::anyhow!("esta rede exige senha"))?;
        Some(compute_password_proof(&nonce, pass))
    } else {
        None
    };

    write_control_msg(
        &mut ctrl_send,
        &ControlMessage::JoinRequest {
            peer_name: config.peer_name.clone(),
            password_proof,
        },
    )
    .await?;

    let (assigned_ip, host_ip, prefix_len, server_mtu, accepted_room, _host_name) =
        match read_control_msg(&mut ctrl_recv).await? {
            Some(ControlMessage::JoinAccepted {
                assigned_ip,
                host_ip,
                prefix_len,
                mtu,
                room_name,
                host_name,
            }) => (assigned_ip, host_ip, prefix_len, mtu, room_name, host_name),
            Some(ControlMessage::JoinRejected { reason }) => {
                bail!("entrada recusada: {reason}");
            }
            _ => bail!("resposta inválida do host"),
        };

    let mtu = config
        .mtu_override
        .unwrap_or(server_mtu)
        .clamp(MIN_MTU, MAX_MTU);
    let max_file_size_mib = config
        .max_file_size_mib
        .clamp(MIN_FILE_SIZE_MIB, MAX_FILE_SIZE_MIB);
    let max_file_size_bytes = u64::from(max_file_size_mib) * 1024 * 1024;
    let file_bandwidth_limit_mbps = config.file_bandwidth_limit_mbps;
    let subnet_base = Ipv4Addr::from(u32::from(host_ip) & prefix_mask(prefix_len));
    let tun = match injected_tun {
        Some(t) => t,
        None => create_tun(assigned_ip, prefix_len, mtu)?,
    };

    {
        let mut snap = snapshot.write().await;
        snap.room_name = if accepted_room.is_empty() {
            room_name
        } else {
            accepted_room
        };
        snap.virtual_ip = Some(assigned_ip);
        snap.host_ip = host_ip;
        snap.prefix_len = prefix_len;
        snap.status = RoomStatus::Online;
        snap.push_log(format!("Conectado! Seu IP virtual é {assigned_ip}/{prefix_len}"));
        snap.push_system_chat(format!("Você entrou na rede! Seu IP virtual: {assigned_ip}"));
    }

    let ctrl_tx = Arc::new(Mutex::new(ctrl_send));
    let tx_bytes = Arc::new(AtomicU64::new(0));
    let rx_bytes = Arc::new(AtomicU64::new(0));
    let guest_name = Arc::new(RwLock::new(config.peer_name.clone()));
    let typing_peers: Arc<Mutex<HashMap<String, Instant>>> = Arc::new(Mutex::new(HashMap::new()));
    let local_files: Arc<RwLock<HashMap<u64, PreparedFile>>> =
        Arc::new(RwLock::new(HashMap::new()));
    let dl_dir = downloads_dir_override
        .or_else(|| config.custom_download_dir.clone())
        .unwrap_or_else(downloads_dir);

    let (mc_bridge, mut local_lan_rx) = if config.enable_mc_lan_bridge {
        let (bridge, rx) = McLanBridge::start(cancel.clone());
        let bridge = Arc::new(bridge);
        if let Some(note) = bridge.note() {
            let mut snap = snapshot.write().await;
            snap.mc_bridge_note = Some(note.to_string());
            snap.push_log(note.to_string());
        }
        (Some(bridge), Some(rx))
    } else {
        (None, None)
    };

    // Dedicated QUIC bidirectional stream acceptor for incoming file downloads.
    let conn_files = conn.clone();
    let dl_dir_bg = dl_dir.clone();
    let snap_files = snapshot.clone();
    let cancel_files = cancel.clone();
    tokio::spawn(async move {
        loop {
            tokio::select! {
                _ = cancel_files.cancelled() => break,
                bi_res = conn_files.accept_bi() => {
                    let Ok((_send, mut recv)) = bi_res else { break; };
                    let dir = dl_dir_bg.clone();
                    let snap = snap_files.clone();
                    tokio::spawn(async move {
                        let Ok(header) = read_file_stream_header(&mut recv).await else {
                            return;
                        };
                        let _ = receive_file_from_quic(
                            &header,
                            &mut recv,
                            &dir,
                            max_file_size_bytes,
                            &snap,
                        )
                        .await;
                    });
                }
            }
        }
    });

    // TUN -> Host hot path.
    let tun_read = tun.clone();
    let conn_tun = conn.clone();
    let tx_counter = tx_bytes.clone();
    let cancel_tun = cancel.clone();
    tokio::spawn(async move {
        let mut buf = vec![0u8; (mtu as usize).max(1500) + 128];
        loop {
            tokio::select! {
                _ = cancel_tun.cancelled() => break,
                res = tun_read.recv(&mut buf) => {
                    let Ok(n) = res else {
                        tokio::time::sleep(Duration::from_millis(10)).await;
                        continue;
                    };
                    let pkt = &buf[..n];
                    let Some(info) = parse_ipv4(pkt) else { continue; };
                    let dst_ok = (is_in_subnet(info.dst, subnet_base, prefix_len)
                        && info.dst != assigned_ip)
                        || is_subnet_broadcast(info.dst, subnet_base, prefix_len);
                    if !dst_ok {
                        continue;
                    }
                    if send_ip_packet(&conn_tun, pkt).await.is_ok() {
                        tx_counter.fetch_add(pkt.len() as u64, Ordering::Relaxed);
                    }
                }
            }
        }
    });

    // Host -> TUN hot path.
    let (pkt_tx, mut pkt_rx) = mpsc::channel::<Vec<u8>>(512);
    spawn_packet_receiver(conn.clone(), pkt_tx);

    let tun_write = tun.clone();
    let rx_counter = rx_bytes.clone();
    let cancel_rx = cancel.clone();
    tokio::spawn(async move {
        loop {
            tokio::select! {
                _ = cancel_rx.cancelled() => break,
                pkt_opt = pkt_rx.recv() => {
                    let Some(pkt) = pkt_opt else { break; };
                    if tun_write.send(&pkt).await.is_ok() {
                        rx_counter.fetch_add(pkt.len() as u64, Ordering::Relaxed);
                    }
                }
            }
        }
    });

    // Heartbeat, metrics & typing-expiry task (1s typing prune, 2s heartbeat/metrics).
    let ctrl_ping = ctrl_tx.clone();
    let conn_m = conn.clone();
    let snap_m = snapshot.clone();
    let mc_m = mc_bridge.clone();
    let typing_m = typing_peers.clone();
    let tx_m = tx_bytes.clone();
    let rx_m = rx_bytes.clone();
    let cancel_m = cancel.clone();
    tokio::spawn(async move {
        let mut interval = tokio::time::interval(Duration::from_secs(1));
        let mut tick = 0u64;
        let mut seq = 0u64;
        loop {
            tokio::select! {
                _ = cancel_m.cancelled() => break,
                _ = interval.tick() => {
                    tick += 1;
                    prune_typing(&typing_m, &snap_m).await;

                    if tick % 2 == 0 {
                        seq += 1;
                        {
                            let mut guard = ctrl_ping.lock().await;
                            let _ = write_control_msg(&mut guard, &ControlMessage::Ping { seq }).await;
                        }
                        let (rtt_ms, path) = inspect_connection_metrics(&conn_m);
                        let worlds = if let Some(ref bridge) = mc_m {
                            Some(bridge.list_remote_worlds().await)
                        } else {
                            None
                        };
                        let mut snap = snap_m.write().await;
                        for peer in &mut snap.peers {
                            if peer.is_self {
                                peer.tx_bytes = tx_m.load(Ordering::Relaxed);
                                peer.rx_bytes = rx_m.load(Ordering::Relaxed);
                                peer.rtt_ms = rtt_ms;
                                peer.path = path;
                            } else if peer.is_host {
                                peer.rtt_ms = rtt_ms;
                                peer.path = path;
                            }
                        }
                        if let Some(worlds) = worlds {
                            snap.lan_worlds = worlds
                                .into_iter()
                                .map(|w| LanWorld {
                                    owner_name: w.owner_name,
                                    owner_ip: w.owner_ip,
                                    motd: w.motd,
                                    remote_port: w.remote_port,
                                    local_proxy_port: Some(w.local_proxy_port),
                                    last_seen: w.last_seen,
                                })
                                .collect();
                        }
                    }
                }
            }
        }
    });

    loop {
        tokio::select! {
            _ = cancel.cancelled() => {
                let mut guard = ctrl_tx.lock().await;
                let _ = write_control_msg(&mut guard, &ControlMessage::Leaving).await;
                let _ = guard.finish();
                conn.close(0u32.into(), b"leaving");
                endpoint.close().await;
                break;
            }
            Some(cmd) = cmd_rx.recv() => {
                match cmd {
                    EngineCommand::SendChat { text, reply_to } => {
                        let trimmed = text.trim();
                        if !trimmed.is_empty() {
                            let sender = guest_name.read().await.clone();
                            let msg = ControlMessage::ChatMessage {
                                id: 0,
                                sender,
                                sender_ip: assigned_ip,
                                text: trimmed.to_string(),
                                reply_to,
                                attachment_id: None,
                            };
                            let mut guard = ctrl_tx.lock().await;
                            let _ = write_control_msg(&mut guard, &msg).await;
                        }
                    }
                    EngineCommand::ReactChat { msg_id, reaction } => {
                        let sender = guest_name.read().await.clone();
                        let mut guard = ctrl_tx.lock().await;
                        let _ = write_control_msg(
                            &mut guard,
                            &ControlMessage::ChatReact { msg_id, sender, reaction },
                        )
                        .await;
                    }
                    EngineCommand::SetTyping(is_typing) => {
                        let sender = guest_name.read().await.clone();
                        let mut guard = ctrl_tx.lock().await;
                        let _ = write_control_msg(
                            &mut guard,
                            &ControlMessage::Typing { sender, is_typing },
                        )
                        .await;
                    }
                    EngineCommand::ShareFile(path) => {
                        let lf = local_files.clone();
                        let gn = guest_name.clone();
                        let ctx = ctrl_tx.clone();
                        let snap = snapshot.clone();
                        tokio::spawn(async move {
                            match prepare_local_file_with_limit(&path, max_file_size_bytes).await {
                                Ok(prep) => {
                                    let file_id = rand::random::<u64>().max(1);
                                    let owner_name = gn.read().await.clone();
                                    lf.write().await.insert(file_id, prep.clone());
                                    {
                                        let mut s = snap.write().await;
                                        s.upsert_shared_file(SharedFileInfo {
                                            file_id,
                                            owner_name: owner_name.clone(),
                                            owner_ip: assigned_ip,
                                            file_name: prep.file_name.clone(),
                                            size_bytes: prep.size_bytes,
                                            blake3_short: short_blake3(&prep.blake3_hex),
                                            status: FileTransferStatus::Completed {
                                                saved_path: prep.path,
                                            },
                                        });
                                        s.push_log(format!("Documento compartilhado: {}", prep.file_name));
                                    }
                                    let mut guard = ctx.lock().await;
                                    let _ = write_control_msg(
                                        &mut guard,
                                        &ControlMessage::FileOffered {
                                            file_id,
                                            owner_name,
                                            owner_ip: assigned_ip,
                                            file_name: prep.file_name,
                                            size_bytes: prep.size_bytes,
                                            blake3_hex: prep.blake3_hex,
                                        },
                                    )
                                    .await;
                                }
                                Err(err) => {
                                    snap.write()
                                        .await
                                        .push_log(format!("Falha ao compartilhar arquivo: {err}"));
                                }
                            }
                        });
                    }
                    EngineCommand::DownloadFile { file_id } => {
                        if local_files.read().await.contains_key(&file_id) {
                            continue;
                        }
                        let already_downloading = snapshot
                            .read()
                            .await
                            .shared_files
                            .iter()
                            .any(|f| {
                                f.file_id == file_id
                                    && matches!(f.status, FileTransferStatus::Downloading { .. })
                            });
                        if already_downloading {
                            continue;
                        }
                        snapshot.write().await.set_file_status(
                            file_id,
                            FileTransferStatus::Downloading { received_bytes: 0 },
                        );
                        let mut guard = ctrl_tx.lock().await;
                        let _ = write_control_msg(
                            &mut guard,
                            &ControlMessage::FileRequest {
                                file_id,
                                requester_ip: assigned_ip,
                            },
                        )
                        .await;
                    }
                    EngineCommand::RenameSelf(new_name) => {
                        let clean = sanitize_nickname(&new_name);
                        *guest_name.write().await = clean.clone();
                        snapshot.write().await.peer_name = clean.clone();
                        let mut guard = ctrl_tx.lock().await;
                        let _ = write_control_msg(&mut guard, &ControlMessage::RenamePeer { new_name: clean }).await;
                    }
                    EngineCommand::KickPeer { .. } => {}
                    EngineCommand::Disconnect => {
                        cancel.cancel();
                    }
                }
            }
            Some(lan) = recv_optional(&mut local_lan_rx) => {
                let current_name = guest_name.read().await.clone();
                let msg = ControlMessage::LanAnnounce {
                    owner_name: current_name.clone(),
                    owner_ip: assigned_ip,
                    motd: lan.motd.clone(),
                    port: lan.port,
                };
                {
                    let mut guard = ctrl_tx.lock().await;
                    let _ = write_control_msg(&mut guard, &msg).await;
                }
                let mut snap = snapshot.write().await;
                if !snap.lan_worlds.iter().any(|w| w.owner_ip == assigned_ip && w.remote_port == lan.port) {
                    snap.push_log(format!("Mundo LAN local compartilhado: {} (porta {})", lan.motd, lan.port));
                    snap.lan_worlds.push(LanWorld {
                        owner_name: current_name,
                        owner_ip: assigned_ip,
                        motd: lan.motd,
                        remote_port: lan.port,
                        local_proxy_port: None,
                        last_seen: Instant::now(),
                    });
                }
            }
            msg_res = read_control_msg(&mut ctrl_recv) => {
                match msg_res {
                    Ok(Some(ControlMessage::PeerListUpdate { peers })) => {
                        let (rtt_ms, path) = inspect_connection_metrics(&conn);
                        let mut snap = snapshot.write().await;
                        snap.peers = peers
                            .into_iter()
                            .map(|p| {
                                let is_self = p.virtual_ip == assigned_ip;
                                PeerInfo {
                                    endpoint_id: String::new(),
                                    endpoint_id_short: p.endpoint_id_short,
                                    name: p.name,
                                    virtual_ip: p.virtual_ip,
                                    is_host: p.is_host,
                                    is_self,
                                    rtt_ms: if is_self || p.is_host { rtt_ms } else { p.rtt_ms },
                                    path: if is_self || p.is_host { path } else { p.path },
                                    tx_bytes: if is_self { tx_bytes.load(Ordering::Relaxed) } else { p.tx_bytes },
                                    rx_bytes: if is_self { rx_bytes.load(Ordering::Relaxed) } else { p.rx_bytes },
                                }
                            })
                            .collect();
                    }
                    Ok(Some(ControlMessage::ChatMessage {
                        id,
                        sender,
                        sender_ip,
                        text,
                        reply_to,
                        attachment_id,
                    })) => {
                        update_typing(&typing_peers, &snapshot, &sender, false).await;
                        snapshot.write().await.push_chat_message(
                            id,
                            sender,
                            sender_ip,
                            text,
                            reply_to,
                            attachment_id,
                        );
                    }
                    Ok(Some(ControlMessage::ChatReact { msg_id, sender, reaction })) => {
                        snapshot.write().await.toggle_reaction(msg_id, &sender, &reaction);
                    }
                    Ok(Some(ControlMessage::Typing { sender, is_typing })) => {
                        let my_name = guest_name.read().await.clone();
                        if sender != my_name {
                            update_typing(&typing_peers, &snapshot, &sender, is_typing).await;
                        }
                    }
                    Ok(Some(ControlMessage::FileOffered {
                        file_id,
                        owner_name,
                        owner_ip,
                        file_name,
                        size_bytes,
                        blake3_hex,
                    })) => {
                        let clean_name = sanitize_filename(&file_name);
                        snapshot.write().await.upsert_shared_file(SharedFileInfo {
                            file_id,
                            owner_name,
                            owner_ip,
                            file_name: clean_name,
                            size_bytes,
                            blake3_short: short_blake3(&blake3_hex),
                            status: FileTransferStatus::Available,
                        });
                    }
                    Ok(Some(ControlMessage::FileRequest { file_id, requester_ip })) => {
                        let prep_opt = local_files.read().await.get(&file_id).cloned();
                        if let Some(prep) = prep_opt {
                            let conn_send = conn.clone();
                            let header = FileStreamHeader {
                                file_id,
                                requester_ip,
                                file_name: prep.file_name,
                                size_bytes: prep.size_bytes,
                                blake3_hex: prep.blake3_hex,
                            };
                            tokio::spawn(async move {
                                if let Ok((mut send, _recv)) = conn_send.open_bi().await {
                                    let _ = stream_file_to_quic(
                                        &prep.path,
                                        &header,
                                        &mut send,
                                        file_bandwidth_limit_mbps,
                                    )
                                    .await;
                                }
                            });
                        }
                    }
                    Ok(Some(ControlMessage::LanAnnounce { owner_name, owner_ip, motd, port })) => {
                        if owner_ip != assigned_ip {
                            if let Some(ref bridge) = mc_bridge {
                                bridge
                                    .upsert_remote_world(owner_name, owner_ip, motd, port)
                                    .await;
                            }
                        }
                    }
                    Ok(Some(ControlMessage::Kick { reason })) => {
                        let mut snap = snapshot.write().await;
                        snap.push_log(reason.clone());
                        snap.status = RoomStatus::Error(reason);
                        break;
                    }
                    Ok(Some(ControlMessage::Pong { .. })) => {}
                    Ok(Some(ControlMessage::Leaving)) | Ok(None) => {
                        let mut snap = snapshot.write().await;
                        snap.push_log("Host encerrou a rede.");
                        snap.status = RoomStatus::Stopped;
                        break;
                    }
                    Err(e) => {
                        let mut snap = snapshot.write().await;
                        snap.push_log(format!("Conexão perdida: {e}"));
                        snap.status = RoomStatus::Error(e.to_string());
                        break;
                    }
                    _ => {}
                }
            }
        }
    }

    Ok(())
}

async fn recv_optional<T>(rx: &mut Option<mpsc::Receiver<T>>) -> Option<T> {
    match rx {
        Some(r) => r.recv().await,
        None => std::future::pending().await,
    }
}

async fn update_typing(
    typing_peers: &Arc<Mutex<HashMap<String, Instant>>>,
    snapshot: &SharedSnapshot,
    sender: &str,
    is_typing: bool,
) {
    let list = {
        let mut map = typing_peers.lock().await;
        if is_typing {
            map.insert(sender.to_string(), Instant::now());
        } else {
            map.remove(sender);
        }
        let mut names: Vec<String> = map.keys().cloned().collect();
        names.sort();
        names
    };
    snapshot.write().await.typing_peers = list;
}

async fn prune_typing(
    typing_peers: &Arc<Mutex<HashMap<String, Instant>>>,
    snapshot: &SharedSnapshot,
) {
    let changed_list = {
        let mut map = typing_peers.lock().await;
        let before = map.len();
        map.retain(|_, ts| ts.elapsed() < TYPING_EXPIRY);
        if map.len() != before {
            let mut names: Vec<String> = map.keys().cloned().collect();
            names.sort();
            Some(names)
        } else {
            None
        }
    };
    if let Some(list) = changed_list {
        snapshot.write().await.typing_peers = list;
    }
}
