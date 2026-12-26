use std::collections::{HashMap, HashSet};
use std::net::Ipv4Addr;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use iroh::endpoint::{Connection, SendStream};
use iroh::Endpoint;
use rand::RngCore;
use tokio::sync::{mpsc, Mutex, RwLock};
use tokio_util::sync::CancellationToken;

use crate::core::files::{
    downloads_dir, prepare_local_file_with_limit, read_file_stream_header, receive_file_from_quic,
    relay_file_stream, sanitize_filename, short_blake3, stream_file_to_quic, FileStreamHeader,
};
use crate::core::mc_lan::McLanBridge;
use crate::core::packet::{is_subnet_broadcast, parse_ipv4};
use crate::core::protocol::{
    compute_password_proof, read_control_msg, write_control_msg, ControlMessage, InviteCode,
    InvitePayload, PeerSummary, DEFAULT_MTU, DEFAULT_PREFIX_LEN, DEFAULT_SUBNET_BASE,
    PROTOCOL_VERSION,
};
use crate::core::security::{
    ct_eq_32, is_benign_handshake_noise, sanitize_nickname, short_id, SecurityGuard,
};
use crate::core::state::{
    format_bytes, ConnectionPath, EngineCommand, FileTransferStatus, LanWorld, PeerInfo,
    RoomStatus, SharedFileInfo, SharedSnapshot,
};
use crate::core::storage::{
    HostRegistry, DEFAULT_FILE_SIZE_MIB, MAX_FILE_SIZE_MIB, MAX_MTU, MIN_FILE_SIZE_MIB, MIN_MTU,
};
use crate::core::transport::{
    build_endpoint, inspect_connection_metrics, send_ip_packet, spawn_packet_receiver, RelayOption,
};
use crate::core::tun::{create_tun, detect_linux_ufw_warning, TunBackend};

const TYPING_EXPIRY: Duration = Duration::from_secs(4);

#[derive(Debug, Clone)]
pub struct HostConfig {
    pub peer_name: String,
    pub room_name: String,
    pub password: Option<String>,
    pub custom_relay: Option<String>,
    pub mtu: u16,
    pub subnet_base: Ipv4Addr,
    pub prefix_len: u8,
    pub enable_mc_lan_bridge: bool,
    pub file_bandwidth_limit_mbps: u32,
    pub max_file_size_mib: u32,
    pub custom_download_dir: Option<PathBuf>,
}

impl Default for HostConfig {
    fn default() -> Self {
        Self {
            peer_name: "Host".to_string(),
            room_name: "Sala Flame".to_string(),
            password: None,
            custom_relay: None,
            mtu: DEFAULT_MTU,
            subnet_base: DEFAULT_SUBNET_BASE,
            prefix_len: DEFAULT_PREFIX_LEN,
            enable_mc_lan_bridge: true,
            file_bandwidth_limit_mbps: 0,
            max_file_size_mib: DEFAULT_FILE_SIZE_MIB,
            custom_download_dir: None,
        }
    }
}

/// Hot-path data plane entry (read-locked for zero contention during gaming).
#[derive(Clone)]
struct PeerDataPath {
    conn: Connection,
    tx_bytes: Arc<AtomicU64>,
}

/// Control-plane metadata for each connected peer (never blocks packet forwarding).
struct PeerControl {
    endpoint_id: String,
    endpoint_id_short: String,
    name: String,
    virtual_ip: Ipv4Addr,
    conn: Connection,
    control_tx: Arc<Mutex<SendStream>>,
    tx_bytes: Arc<AtomicU64>,
    rx_bytes: Arc<AtomicU64>,
    rtt_ms: Option<u32>,
    path: ConnectionPath,
}

#[derive(Clone)]
struct FileCatalogEntry {
    file_id: u64,
    owner_name: String,
    owner_ip: Ipv4Addr,
    file_name: String,
    size_bytes: u64,
    blake3_hex: String,
}

#[derive(Clone)]
struct RoomSharedServices {
    next_msg_id: Arc<AtomicU64>,
    next_file_id: Arc<AtomicU64>,
    typing_peers: Arc<Mutex<HashMap<String, Instant>>>,
    file_catalog: Arc<RwLock<HashMap<u64, FileCatalogEntry>>>,
    local_files: Arc<RwLock<HashMap<u64, PathBuf>>>,
    downloads_dir: PathBuf,
    file_bandwidth_limit_mbps: u32,
    max_file_size_bytes: u64,
}

pub struct RunningHost {
    pub invite_code: String,
    pub host_ip: Ipv4Addr,
    pub task: tokio::task::JoinHandle<Result<()>>,
}

pub async fn run_host(
    config: HostConfig,
    snapshot: SharedSnapshot,
    cmd_rx: mpsc::UnboundedReceiver<EngineCommand>,
    cancel: CancellationToken,
) -> Result<()> {
    let host_ip = host_ip_for(config.subnet_base);
    let mtu = config.mtu.clamp(MIN_MTU, MAX_MTU);
    let tun = create_tun(host_ip, config.prefix_len, mtu)?;
    let relay = RelayOption::from_optional_url(config.custom_relay.clone());
    let registry = HostRegistry::load();
    let running = start_host_with_backend(
        config,
        tun,
        relay,
        registry,
        None,
        snapshot,
        cmd_rx,
        cancel,
    )
    .await?;
    running.task.await?
}

#[allow(clippy::too_many_arguments)]
pub async fn start_host_with_backend(
    mut config: HostConfig,
    tun: Arc<dyn TunBackend>,
    relay: RelayOption,
    registry: HostRegistry,
    downloads_dir_override: Option<PathBuf>,
    snapshot: SharedSnapshot,
    mut cmd_rx: mpsc::UnboundedReceiver<EngineCommand>,
    cancel: CancellationToken,
) -> Result<RunningHost> {
    config.peer_name = sanitize_nickname(&config.peer_name);
    config.mtu = config.mtu.clamp(MIN_MTU, MAX_MTU);
    let max_file_size_mib = config
        .max_file_size_mib
        .clamp(MIN_FILE_SIZE_MIB, MAX_FILE_SIZE_MIB);
    let max_file_size_bytes = u64::from(max_file_size_mib) * 1024 * 1024;
    let host_ip = host_ip_for(config.subnet_base);
    let endpoint = build_endpoint(relay).await?;
    let endpoint_addr = endpoint.addr();
    let host_id = endpoint_addr.id.to_string();
    let host_id_short = short_id(&host_id);

    let invite_payload = InvitePayload {
        version: PROTOCOL_VERSION,
        room_name: config.room_name.clone(),
        endpoint_addr,
        requires_password: config.password.as_deref().is_some_and(|p| !p.is_empty()),
        custom_relay: config.custom_relay.clone(),
    };
    let invite_code = InviteCode::encode(&invite_payload)?;

    let ufw_warning = detect_linux_ufw_warning();
    let registry = Arc::new(Mutex::new(registry));
    let security = Arc::new(Mutex::new(SecurityGuard::new()));
    let host_name = Arc::new(RwLock::new(config.peer_name.clone()));

    {
        let reg = registry.lock().await;
        let mut snap = snapshot.write().await;
        snap.room_name = config.room_name.clone();
        snap.peer_name = config.peer_name.clone();
        snap.virtual_ip = Some(host_ip);
        snap.host_ip = host_ip;
        snap.prefix_len = config.prefix_len;
        snap.invite_code = invite_code.clone();
        snap.status = RoomStatus::Online;
        snap.host_registry = reg.list_records();
        snap.security.ufw_warning = ufw_warning.clone();
        snap.push_log(format!(
            "Rede '{}' online em {host_ip}/{}",
            config.room_name, config.prefix_len
        ));
        if let Some(cmd) = ufw_warning {
            snap.push_log(format!("Aviso firewall UFW ativo: rode '{cmd}'"));
        }
        snap.push_system_chat(
            "Rede criada! Copie e mande o código de convite para seus amigos.",
        );
    }

    let data_plane: Arc<RwLock<HashMap<Ipv4Addr, PeerDataPath>>> =
        Arc::new(RwLock::new(HashMap::new()));
    let ctrl_plane: Arc<Mutex<HashMap<Ipv4Addr, PeerControl>>> =
        Arc::new(Mutex::new(HashMap::new()));
    let host_tx_bytes = Arc::new(AtomicU64::new(0));
    let host_rx_bytes = Arc::new(AtomicU64::new(0));

    let services = RoomSharedServices {
        next_msg_id: Arc::new(AtomicU64::new(1)),
        next_file_id: Arc::new(AtomicU64::new(1)),
        typing_peers: Arc::new(Mutex::new(HashMap::new())),
        file_catalog: Arc::new(RwLock::new(HashMap::new())),
        local_files: Arc::new(RwLock::new(HashMap::new())),
        downloads_dir: downloads_dir_override
            .or_else(|| config.custom_download_dir.clone())
            .unwrap_or_else(downloads_dir),
        file_bandwidth_limit_mbps: config.file_bandwidth_limit_mbps,
        max_file_size_bytes,
    };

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

    refresh_snapshot(
        &ctrl_plane,
        &registry,
        &security,
        &host_name,
        &host_id,
        &host_id_short,
        host_ip,
        &host_tx_bytes,
        &host_rx_bytes,
        &snapshot,
    )
    .await;

    let invite_ret = invite_code.clone();
    let task = tokio::spawn(async move {
        let res = host_loop(
            config,
            host_ip,
            host_id,
            host_id_short,
            host_name,
            endpoint,
            tun,
            data_plane,
            ctrl_plane,
            registry,
            security,
            host_tx_bytes,
            host_rx_bytes,
            mc_bridge,
            services,
            &mut local_lan_rx,
            &mut cmd_rx,
            snapshot.clone(),
            cancel,
        )
        .await;
        let mut snap = snapshot.write().await;
        match &res {
            Ok(()) => {
                snap.status = RoomStatus::Stopped;
                snap.push_log("Rede encerrada.");
            }
            Err(e) => {
                snap.status = RoomStatus::Error(e.to_string());
                snap.push_log(format!("Erro no host: {e}"));
            }
        }
        res
    });

    Ok(RunningHost {
        invite_code: invite_ret,
        host_ip,
        task,
    })
}

#[allow(clippy::too_many_arguments)]
async fn host_loop(
    config: HostConfig,
    host_ip: Ipv4Addr,
    host_id: String,
    host_id_short: String,
    host_name: Arc<RwLock<String>>,
    endpoint: Endpoint,
    tun: Arc<dyn TunBackend>,
    data_plane: Arc<RwLock<HashMap<Ipv4Addr, PeerDataPath>>>,
    ctrl_plane: Arc<Mutex<HashMap<Ipv4Addr, PeerControl>>>,
    registry: Arc<Mutex<HostRegistry>>,
    security: Arc<Mutex<SecurityGuard>>,
    host_tx_bytes: Arc<AtomicU64>,
    host_rx_bytes: Arc<AtomicU64>,
    mc_bridge: Option<Arc<McLanBridge>>,
    services: RoomSharedServices,
    local_lan_rx: &mut Option<mpsc::Receiver<crate::core::mc_lan::LocalLanDetected>>,
    cmd_rx: &mut mpsc::UnboundedReceiver<EngineCommand>,
    snapshot: SharedSnapshot,
    cancel: CancellationToken,
) -> Result<()> {
    // Hot-path Task 1: Read packets from Host TUN and route via read-locked data_plane.
    let tun_read = tun.clone();
    let dp_tun = data_plane.clone();
    let host_tx_tun = host_tx_bytes.clone();
    let cancel_tun = cancel.clone();
    let subnet_base = config.subnet_base;
    let prefix_len = config.prefix_len;
    let mtu = config.mtu;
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

                    if is_subnet_broadcast(info.dst, subnet_base, prefix_len) {
                        let targets: Vec<PeerDataPath> = {
                            let map = dp_tun.read().await;
                            map.values().cloned().collect()
                        };
                        for t in targets {
                            if send_ip_packet(&t.conn, pkt).await.is_ok() {
                                host_tx_tun.fetch_add(pkt.len() as u64, Ordering::Relaxed);
                                t.tx_bytes.fetch_add(pkt.len() as u64, Ordering::Relaxed);
                            }
                        }
                    } else {
                        let target = {
                            let map = dp_tun.read().await;
                            map.get(&info.dst).cloned()
                        };
                        if let Some(t) = target {
                            if send_ip_packet(&t.conn, pkt).await.is_ok() {
                                host_tx_tun.fetch_add(pkt.len() as u64, Ordering::Relaxed);
                                t.tx_bytes.fetch_add(pkt.len() as u64, Ordering::Relaxed);
                            }
                        }
                    }
                }
            }
        }
    });

    // Periodic metrics & typing-expiry task (1s typing prune, 2s peer metrics).
    let ctrl_m = ctrl_plane.clone();
    let reg_m = registry.clone();
    let sec_m = security.clone();
    let hn_m = host_name.clone();
    let hid_m = host_id.clone();
    let hids_m = host_id_short.clone();
    let h_tx_m = host_tx_bytes.clone();
    let h_rx_m = host_rx_bytes.clone();
    let mc_m = mc_bridge.clone();
    let typing_m = services.typing_peers.clone();
    let snap_m = snapshot.clone();
    let cancel_m = cancel.clone();
    tokio::spawn(async move {
        let mut interval = tokio::time::interval(Duration::from_secs(1));
        let mut tick = 0u64;
        loop {
            tokio::select! {
                _ = cancel_m.cancelled() => break,
                _ = interval.tick() => {
                    tick += 1;
                    prune_typing(&typing_m, &snap_m).await;

                    if tick % 2 == 0 {
                        update_metrics(&ctrl_m).await;
                        refresh_snapshot(&ctrl_m, &reg_m, &sec_m, &hn_m, &hid_m, &hids_m, host_ip, &h_tx_m, &h_rx_m, &snap_m).await;
                        broadcast_peer_list(&ctrl_m, &hn_m, &hids_m, host_ip).await;

                        if let Some(ref bridge) = mc_m {
                            let worlds = bridge.list_remote_worlds().await;
                            let mut snap = snap_m.write().await;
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

    // Main loop: accept connections, UI commands, local Minecraft LAN broadcasts.
    loop {
        tokio::select! {
            _ = cancel.cancelled() => {
                broadcast_control(&ctrl_plane, &ControlMessage::Leaving, None).await;
                endpoint.close().await;
                return Ok(());
            }
            Some(cmd) = cmd_rx.recv() => {
                match cmd {
                    EngineCommand::SendChat { text, reply_to } => {
                        let trimmed = text.trim();
                        if !trimmed.is_empty() {
                            let id = services.next_msg_id.fetch_add(1, Ordering::Relaxed);
                            let sender = host_name.read().await.clone();
                            let msg = ControlMessage::ChatMessage {
                                id,
                                sender: sender.clone(),
                                sender_ip: host_ip,
                                text: trimmed.to_string(),
                                reply_to,
                                attachment_id: None,
                            };
                            snapshot.write().await.push_chat_message(
                                id,
                                sender,
                                host_ip,
                                trimmed.to_string(),
                                reply_to,
                                None,
                            );
                            broadcast_control(&ctrl_plane, &msg, None).await;
                        }
                    }
                    EngineCommand::ReactChat { msg_id, reaction } => {
                        let sender = host_name.read().await.clone();
                        snapshot.write().await.toggle_reaction(msg_id, &sender, &reaction);
                        broadcast_control(
                            &ctrl_plane,
                            &ControlMessage::ChatReact { msg_id, sender, reaction },
                            None,
                        )
                        .await;
                    }
                    EngineCommand::SetTyping(is_typing) => {
                        let sender = host_name.read().await.clone();
                        broadcast_control(
                            &ctrl_plane,
                            &ControlMessage::Typing { sender, is_typing },
                            None,
                        )
                        .await;
                    }
                    EngineCommand::ShareFile(path) => {
                        let srv = services.clone();
                        let hn = host_name.clone();
                        let cp = ctrl_plane.clone();
                        let snap = snapshot.clone();
                        tokio::spawn(async move {
                            match prepare_local_file_with_limit(&path, srv.max_file_size_bytes).await {
                                Ok(prep) => {
                                    let file_id = srv.next_file_id.fetch_add(1, Ordering::Relaxed);
                                    let owner_name = hn.read().await.clone();
                                    srv.local_files.write().await.insert(file_id, prep.path.clone());
                                    srv.file_catalog.write().await.insert(
                                        file_id,
                                        FileCatalogEntry {
                                            file_id,
                                            owner_name: owner_name.clone(),
                                            owner_ip: host_ip,
                                            file_name: prep.file_name.clone(),
                                            size_bytes: prep.size_bytes,
                                            blake3_hex: prep.blake3_hex.clone(),
                                        },
                                    );
                                    let msg_id = srv.next_msg_id.fetch_add(1, Ordering::Relaxed);
                                    let chat_text = format!(
                                        "Compartilhou {} ({})",
                                        prep.file_name,
                                        format_bytes(prep.size_bytes)
                                    );
                                    {
                                        let mut s = snap.write().await;
                                        s.upsert_shared_file(SharedFileInfo {
                                            file_id,
                                            owner_name: owner_name.clone(),
                                            owner_ip: host_ip,
                                            file_name: prep.file_name.clone(),
                                            size_bytes: prep.size_bytes,
                                            blake3_short: short_blake3(&prep.blake3_hex),
                                            status: FileTransferStatus::Completed {
                                                saved_path: prep.path,
                                            },
                                        });
                                        s.push_chat_message(
                                            msg_id,
                                            owner_name.clone(),
                                            host_ip,
                                            chat_text.clone(),
                                            None,
                                            Some(file_id),
                                        );
                                        s.push_log(format!("Documento compartilhado: {}", prep.file_name));
                                    }
                                    broadcast_control(
                                        &cp,
                                        &ControlMessage::FileOffered {
                                            file_id,
                                            owner_name: owner_name.clone(),
                                            owner_ip: host_ip,
                                            file_name: prep.file_name,
                                            size_bytes: prep.size_bytes,
                                            blake3_hex: prep.blake3_hex,
                                        },
                                        None,
                                    )
                                    .await;
                                    broadcast_control(
                                        &cp,
                                        &ControlMessage::ChatMessage {
                                            id: msg_id,
                                            sender: owner_name,
                                            sender_ip: host_ip,
                                            text: chat_text,
                                            reply_to: None,
                                            attachment_id: Some(file_id),
                                        },
                                        None,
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
                        if services.local_files.read().await.contains_key(&file_id) {
                            continue;
                        }
                        let entry_opt = services.file_catalog.read().await.get(&file_id).cloned();
                        if let Some(entry) = entry_opt {
                            if entry.owner_ip == host_ip {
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
                            let owner_tx = ctrl_plane
                                .lock()
                                .await
                                .get(&entry.owner_ip)
                                .map(|p| p.control_tx.clone());
                            if let Some(tx) = owner_tx {
                                let mut guard = tx.lock().await;
                                let _ = write_control_msg(
                                    &mut guard,
                                    &ControlMessage::FileRequest {
                                        file_id,
                                        requester_ip: host_ip,
                                    },
                                )
                                .await;
                            } else {
                                snapshot.write().await.set_file_status(
                                    file_id,
                                    FileTransferStatus::Failed("Dono do arquivo desconectado".to_string()),
                                );
                            }
                        }
                    }
                    EngineCommand::RenameSelf(new_name) => {
                        let clean = sanitize_nickname(&new_name);
                        *host_name.write().await = clean.clone();
                        {
                            let mut snap = snapshot.write().await;
                            snap.peer_name = clean.clone();
                            snap.push_log(format!("Você mudou seu nome para '{clean}'."));
                        }
                        refresh_snapshot(&ctrl_plane, &registry, &security, &host_name, &host_id, &host_id_short, host_ip, &host_tx_bytes, &host_rx_bytes, &snapshot).await;
                        broadcast_peer_list(&ctrl_plane, &host_name, &host_id_short, host_ip).await;
                    }
                    EngineCommand::KickPeer { ip, ban } => {
                        let removed = {
                            let mut map = ctrl_plane.lock().await;
                            map.remove(&ip)
                        };
                        data_plane.write().await.remove(&ip);
                        if let Some(peer) = removed {
                            let reason = if ban {
                                security.lock().await.ban_peer(peer.endpoint_id.clone());
                                "Você foi banido pelo host."
                            } else {
                                "Você foi expulso pelo host."
                            };
                            {
                                let mut tx = peer.control_tx.lock().await;
                                let _ = write_control_msg(&mut tx, &ControlMessage::Kick { reason: reason.to_string() }).await;
                                let _ = tx.finish();
                                let _ = tokio::time::timeout(Duration::from_millis(150), tx.stopped()).await;
                            }
                            peer.conn.close(2u32.into(), reason.as_bytes());
                            let mut snap = snapshot.write().await;
                            let verb = if ban { "banido" } else { "expulso" };
                            snap.push_log(format!("{} ({ip}) foi {verb}.", peer.name));
                            snap.push_system_chat(format!("{} foi {verb} da rede.", peer.name));
                            drop(snap);
                            refresh_snapshot(&ctrl_plane, &registry, &security, &host_name, &host_id, &host_id_short, host_ip, &host_tx_bytes, &host_rx_bytes, &snapshot).await;
                            broadcast_peer_list(&ctrl_plane, &host_name, &host_id_short, host_ip).await;
                        }
                    }
                    EngineCommand::Disconnect => {
                        cancel.cancel();
                    }
                }
            }
            Some(lan) = recv_optional(local_lan_rx) => {
                let owner = host_name.read().await.clone();
                let msg = ControlMessage::LanAnnounce {
                    owner_name: owner.clone(),
                    owner_ip: host_ip,
                    motd: lan.motd.clone(),
                    port: lan.port,
                };
                broadcast_control(&ctrl_plane, &msg, None).await;
                let mut snap = snapshot.write().await;
                let now = Instant::now();
                if let Some(existing) = snap
                    .lan_worlds
                    .iter_mut()
                    .find(|w| w.owner_ip == host_ip && w.remote_port == lan.port)
                {
                    existing.owner_name = owner;
                    existing.motd = lan.motd;
                    existing.last_seen = now;
                } else {
                    snap.push_log(format!("Mundo LAN local detectado: {} (porta {})", lan.motd, lan.port));
                    snap.lan_worlds.push(LanWorld {
                        owner_name: owner,
                        owner_ip: host_ip,
                        motd: lan.motd,
                        remote_port: lan.port,
                        local_proxy_port: None,
                        last_seen: now,
                    });
                }
            }
            incoming_opt = endpoint.accept() => {
                let Some(incoming) = incoming_opt else { break; };
                let cfg_c = config.clone();
                let hn_c = host_name.clone();
                let hid_c = host_id.clone();
                let hids_c = host_id_short.clone();
                let tun_c = tun.clone();
                let dp_c = data_plane.clone();
                let cp_c = ctrl_plane.clone();
                let reg_c = registry.clone();
                let sec_c = security.clone();
                let h_tx_c = host_tx_bytes.clone();
                let h_rx_c = host_rx_bytes.clone();
                let mc_c = mc_bridge.clone();
                let srv_c = services.clone();
                let snap_c = snapshot.clone();
                let cancel_c = cancel.clone();
                tokio::spawn(async move {
                    if let Err(err) = handle_incoming_peer(
                        incoming,
                        cfg_c,
                        host_ip,
                        hid_c,
                        hids_c,
                        hn_c,
                        tun_c,
                        dp_c,
                        cp_c,
                        reg_c,
                        sec_c,
                        h_tx_c,
                        h_rx_c,
                        mc_c,
                        srv_c,
                        snap_c.clone(),
                        cancel_c,
                    )
                    .await
                    {
                        let msg = err.to_string();
                        if !is_benign_handshake_noise(&msg) {
                            let mut snap = snap_c.write().await;
                            snap.push_log(format!("Segurança/Conexão: {msg}"));
                        }
                    }
                });
            }
        }
    }

    Ok(())
}

#[allow(clippy::too_many_arguments)]
async fn handle_incoming_peer(
    incoming: iroh::endpoint::Incoming,
    config: HostConfig,
    host_ip: Ipv4Addr,
    host_id: String,
    host_id_short: String,
    host_name: Arc<RwLock<String>>,
    tun: Arc<dyn TunBackend>,
    data_plane: Arc<RwLock<HashMap<Ipv4Addr, PeerDataPath>>>,
    ctrl_plane: Arc<Mutex<HashMap<Ipv4Addr, PeerControl>>>,
    registry: Arc<Mutex<HostRegistry>>,
    security: Arc<Mutex<SecurityGuard>>,
    host_tx_bytes: Arc<AtomicU64>,
    host_rx_bytes: Arc<AtomicU64>,
    mc_bridge: Option<Arc<McLanBridge>>,
    services: RoomSharedServices,
    snapshot: SharedSnapshot,
    cancel: CancellationToken,
) -> Result<()> {
    let conn = incoming.await.context("falha no handshake QUIC")?;
    let peer_id = conn.remote_id().to_string();
    let peer_id_short = short_id(&peer_id);

    let (mut ctrl_send, mut ctrl_recv) = conn
        .accept_bi()
        .await
        .context("falha ao aceitar canal de controle")?;

    let Some(ControlMessage::ClientHello) = read_control_msg(&mut ctrl_recv).await? else {
        return Ok(());
    };

    // Security gate: ban check + rate limit + brute-force lockout.
    let gate_res = security.lock().await.check_allowed(&peer_id);
    if let Err(reason) = gate_res {
        let _ = write_control_msg(
            &mut ctrl_send,
            &ControlMessage::JoinRejected {
                reason: reason.clone(),
            },
        )
        .await;
        let _ = ctrl_send.finish();
        let _ = tokio::time::timeout(Duration::from_millis(150), ctrl_send.stopped()).await;
        conn.close(1u32.into(), b"blocked");
        anyhow::bail!("peer {peer_id_short} bloqueado: {reason}");
    }

    let mut nonce = [0u8; 32];
    rand::rng().fill_bytes(&mut nonce);
    let required_pass = config.password.as_deref().filter(|p| !p.is_empty());

    write_control_msg(
        &mut ctrl_send,
        &ControlMessage::HelloChallenge {
            nonce,
            room_name: config.room_name.clone(),
            requires_password: required_pass.is_some(),
        },
    )
    .await?;

    let Some(ControlMessage::JoinRequest {
        peer_name,
        password_proof,
    }) = read_control_msg(&mut ctrl_recv).await?
    else {
        return Ok(());
    };

    if let Some(pass) = required_pass {
        let expected = compute_password_proof(&nonce, pass);
        let ok = password_proof
            .as_ref()
            .is_some_and(|p| ct_eq_32(p, &expected));
        if !ok {
            security.lock().await.record_auth_failure(&peer_id);
            let _ = write_control_msg(
                &mut ctrl_send,
                &ControlMessage::JoinRejected {
                    reason: "Senha incorreta.".to_string(),
                },
            )
            .await;
            let _ = ctrl_send.finish();
            let _ = tokio::time::timeout(Duration::from_millis(200), ctrl_send.stopped()).await;
            conn.close(1u32.into(), b"wrong password");
            anyhow::bail!("senha incorreta de '{peer_id_short}'");
        }
    }
    security.lock().await.record_auth_success(&peer_id);

    let clean_name = sanitize_nickname(&peer_name);
    let assigned_ip = {
        let active_ips: HashSet<Ipv4Addr> = ctrl_plane.lock().await.keys().copied().collect();
        let mut reg = registry.lock().await;
        match reg.register_or_allocate(&peer_id, &clean_name, config.subnet_base, &active_ips) {
            Some(ip) => ip,
            None => {
                let _ = write_control_msg(
                    &mut ctrl_send,
                    &ControlMessage::JoinRejected {
                        reason: "Rede cheia (sem IPs disponíveis).".to_string(),
                    },
                )
                .await;
                let _ = ctrl_send.finish();
                anyhow::bail!("rede cheia");
            }
        }
    };

    let (rtt_ms, path) = inspect_connection_metrics(&conn);
    let tx_bytes = Arc::new(AtomicU64::new(0));
    let rx_bytes = Arc::new(AtomicU64::new(0));
    let ctrl_tx = Arc::new(Mutex::new(ctrl_send));

    data_plane.write().await.insert(
        assigned_ip,
        PeerDataPath {
            conn: conn.clone(),
            tx_bytes: tx_bytes.clone(),
        },
    );
    ctrl_plane.lock().await.insert(
        assigned_ip,
        PeerControl {
            endpoint_id: peer_id.clone(),
            endpoint_id_short: peer_id_short.clone(),
            name: clean_name.clone(),
            virtual_ip: assigned_ip,
            conn: conn.clone(),
            control_tx: ctrl_tx.clone(),
            tx_bytes: tx_bytes.clone(),
            rx_bytes: rx_bytes.clone(),
            rtt_ms,
            path,
        },
    );

    {
        let current_host_name = host_name.read().await.clone();
        let existing_files: Vec<FileCatalogEntry> =
            services.file_catalog.read().await.values().cloned().collect();
        let mut guard = ctrl_tx.lock().await;
        write_control_msg(
            &mut guard,
            &ControlMessage::JoinAccepted {
                assigned_ip,
                host_ip,
                prefix_len: config.prefix_len,
                mtu: config.mtu,
                room_name: config.room_name.clone(),
                host_name: current_host_name,
            },
        )
        .await?;
        for f in existing_files {
            let _ = write_control_msg(
                &mut guard,
                &ControlMessage::FileOffered {
                    file_id: f.file_id,
                    owner_name: f.owner_name,
                    owner_ip: f.owner_ip,
                    file_name: f.file_name,
                    size_bytes: f.size_bytes,
                    blake3_hex: f.blake3_hex,
                },
            )
            .await;
        }
    }

    {
        let mut snap = snapshot.write().await;
        snap.push_log(format!("{clean_name} [{peer_id_short}] entrou ({assigned_ip})"));
        snap.push_system_chat(format!("{clean_name} entrou na rede ({assigned_ip})"));
    }
    refresh_snapshot(
        &ctrl_plane,
        &registry,
        &security,
        &host_name,
        &host_id,
        &host_id_short,
        host_ip,
        &host_tx_bytes,
        &host_rx_bytes,
        &snapshot,
    )
    .await;
    broadcast_peer_list(&ctrl_plane, &host_name, &host_id_short, host_ip).await;

    // Dedicated QUIC bidirectional stream acceptor for incoming file transfers from this peer.
    let conn_files = conn.clone();
    let srv_files = services.clone();
    let dp_files = data_plane.clone();
    let snap_files = snapshot.clone();
    let cancel_files = cancel.clone();
    let file_accept_task = tokio::spawn(async move {
        loop {
            tokio::select! {
                _ = cancel_files.cancelled() => break,
                bi_res = conn_files.accept_bi() => {
                    let Ok((_send, mut recv)) = bi_res else { break; };
                    let srv_f = srv_files.clone();
                    let dp_f = dp_files.clone();
                    let snap_f = snap_files.clone();
                    tokio::spawn(async move {
                        let Ok(header) = read_file_stream_header(&mut recv).await else {
                            return;
                        };
                        // Verify this peer actually owns the offered file_id.
                        let valid_owner = srv_f
                            .file_catalog
                            .read()
                            .await
                            .get(&header.file_id)
                            .is_some_and(|e| e.owner_ip == assigned_ip);
                        if !valid_owner {
                            return;
                        }

                        if header.requester_ip == host_ip {
                            let _ = receive_file_from_quic(
                                &header,
                                &mut recv,
                                &srv_f.downloads_dir,
                                srv_f.max_file_size_bytes,
                                &snap_f,
                            )
                            .await;
                        } else {
                            let target_conn = dp_f
                                .read()
                                .await
                                .get(&header.requester_ip)
                                .map(|p| p.conn.clone());
                            if let Some(tconn) = target_conn {
                                if let Ok((mut tsend, _trecv)) = tconn.open_bi().await {
                                    let _ = relay_file_stream(
                                        &header,
                                        &mut recv,
                                        &mut tsend,
                                        srv_f.file_bandwidth_limit_mbps,
                                    )
                                    .await;
                                }
                            }
                        }
                    });
                }
            }
        }
    });

    // Hot-path packet forwarder using read-locked data_plane.
    let (pkt_tx, mut pkt_rx) = mpsc::channel::<Vec<u8>>(512);
    spawn_packet_receiver(conn.clone(), pkt_tx);

    let dp_pkt = data_plane.clone();
    let tun_pkt = tun.clone();
    let h_rx_pkt = host_rx_bytes.clone();
    let rx_counter = rx_bytes.clone();
    let subnet_base = config.subnet_base;
    let prefix_len = config.prefix_len;
    let cancel_pkt = cancel.clone();
    let pkt_task = tokio::spawn(async move {
        loop {
            tokio::select! {
                _ = cancel_pkt.cancelled() => break,
                pkt_opt = pkt_rx.recv() => {
                    let Some(pkt) = pkt_opt else { break; };
                    let Some(info) = parse_ipv4(&pkt) else { continue; };

                    // Anti-spoofing: strictly enforce source IP ownership.
                    if info.src != assigned_ip {
                        continue;
                    }
                    rx_counter.fetch_add(pkt.len() as u64, Ordering::Relaxed);

                    if info.dst == host_ip {
                        if tun_pkt.send(&pkt).await.is_ok() {
                            h_rx_pkt.fetch_add(pkt.len() as u64, Ordering::Relaxed);
                        }
                    } else if is_subnet_broadcast(info.dst, subnet_base, prefix_len) {
                        if tun_pkt.send(&pkt).await.is_ok() {
                            h_rx_pkt.fetch_add(pkt.len() as u64, Ordering::Relaxed);
                        }
                        let targets: Vec<PeerDataPath> = {
                            let map = dp_pkt.read().await;
                            map.iter()
                                .filter(|(&ip, _)| ip != assigned_ip)
                                .map(|(_, p)| p.clone())
                                .collect()
                        };
                        for t in targets {
                            if send_ip_packet(&t.conn, &pkt).await.is_ok() {
                                t.tx_bytes.fetch_add(pkt.len() as u64, Ordering::Relaxed);
                            }
                        }
                    } else {
                        let target = {
                            let map = dp_pkt.read().await;
                            map.get(&info.dst).cloned()
                        };
                        if let Some(t) = target {
                            if send_ip_packet(&t.conn, &pkt).await.is_ok() {
                                t.tx_bytes.fetch_add(pkt.len() as u64, Ordering::Relaxed);
                            }
                        }
                    }
                }
            }
        }
    });

    // Control loop for this peer.
    let mut current_name = clean_name;
    loop {
        tokio::select! {
            _ = cancel.cancelled() => break,
            msg_res = read_control_msg(&mut ctrl_recv) => {
                match msg_res {
                    Ok(Some(ControlMessage::ChatMessage { text, reply_to, .. })) => {
                        let trimmed = text.trim();
                        if !trimmed.is_empty() {
                            let id = services.next_msg_id.fetch_add(1, Ordering::Relaxed);
                            update_typing(&services.typing_peers, &snapshot, &current_name, false).await;
                            let fwd = ControlMessage::ChatMessage {
                                id,
                                sender: current_name.clone(),
                                sender_ip: assigned_ip,
                                text: trimmed.to_string(),
                                reply_to,
                                attachment_id: None,
                            };
                            snapshot.write().await.push_chat_message(
                                id,
                                current_name.clone(),
                                assigned_ip,
                                trimmed.to_string(),
                                reply_to,
                                None,
                            );
                            // Broadcast to ALL peers including sender so everyone shares canonical msg_id.
                            broadcast_control(&ctrl_plane, &fwd, None).await;
                        }
                    }
                    Ok(Some(ControlMessage::ChatReact { msg_id, reaction, .. })) => {
                        snapshot.write().await.toggle_reaction(msg_id, &current_name, &reaction);
                        broadcast_control(
                            &ctrl_plane,
                            &ControlMessage::ChatReact {
                                msg_id,
                                sender: current_name.clone(),
                                reaction,
                            },
                            None,
                        )
                        .await;
                    }
                    Ok(Some(ControlMessage::Typing { is_typing, .. })) => {
                        update_typing(&services.typing_peers, &snapshot, &current_name, is_typing).await;
                        broadcast_control(
                            &ctrl_plane,
                            &ControlMessage::Typing {
                                sender: current_name.clone(),
                                is_typing,
                            },
                            Some(assigned_ip),
                        )
                        .await;
                    }
                    Ok(Some(ControlMessage::FileOffered {
                        file_id,
                        file_name,
                        size_bytes,
                        blake3_hex,
                        ..
                    })) => {
                        if file_id == 0 || size_bytes > services.max_file_size_bytes {
                            continue;
                        }
                        let clean_file_name = sanitize_filename(&file_name);
                        services.file_catalog.write().await.insert(
                            file_id,
                            FileCatalogEntry {
                                file_id,
                                owner_name: current_name.clone(),
                                owner_ip: assigned_ip,
                                file_name: clean_file_name.clone(),
                                size_bytes,
                                blake3_hex: blake3_hex.clone(),
                            },
                        );
                        let msg_id = services.next_msg_id.fetch_add(1, Ordering::Relaxed);
                        let chat_text = format!(
                            "Compartilhou {} ({})",
                            clean_file_name,
                            format_bytes(size_bytes)
                        );
                        {
                            let mut s = snapshot.write().await;
                            s.upsert_shared_file(SharedFileInfo {
                                file_id,
                                owner_name: current_name.clone(),
                                owner_ip: assigned_ip,
                                file_name: clean_file_name.clone(),
                                size_bytes,
                                blake3_short: short_blake3(&blake3_hex),
                                status: FileTransferStatus::Available,
                            });
                            s.push_chat_message(
                                msg_id,
                                current_name.clone(),
                                assigned_ip,
                                chat_text.clone(),
                                None,
                                Some(file_id),
                            );
                        }
                        broadcast_control(
                            &ctrl_plane,
                            &ControlMessage::FileOffered {
                                file_id,
                                owner_name: current_name.clone(),
                                owner_ip: assigned_ip,
                                file_name: clean_file_name,
                                size_bytes,
                                blake3_hex,
                            },
                            Some(assigned_ip),
                        )
                        .await;
                        broadcast_control(
                            &ctrl_plane,
                            &ControlMessage::ChatMessage {
                                id: msg_id,
                                sender: current_name.clone(),
                                sender_ip: assigned_ip,
                                text: chat_text,
                                reply_to: None,
                                attachment_id: Some(file_id),
                            },
                            None,
                        )
                        .await;
                    }
                    Ok(Some(ControlMessage::FileRequest { file_id, .. })) => {
                        let entry_opt = services.file_catalog.read().await.get(&file_id).cloned();
                        if let Some(entry) = entry_opt {
                            if entry.owner_ip == host_ip {
                                let local_path = services.local_files.read().await.get(&file_id).cloned();
                                if let Some(path) = local_path {
                                    let conn_send = conn.clone();
                                    let header = FileStreamHeader {
                                        file_id,
                                        requester_ip: assigned_ip,
                                        file_name: entry.file_name,
                                        size_bytes: entry.size_bytes,
                                        blake3_hex: entry.blake3_hex,
                                    };
                                    let limit_mbps = services.file_bandwidth_limit_mbps;
                                    tokio::spawn(async move {
                                        if let Ok((mut send, _recv)) = conn_send.open_bi().await {
                                            let _ = stream_file_to_quic(
                                                &path,
                                                &header,
                                                &mut send,
                                                limit_mbps,
                                            )
                                            .await;
                                        }
                                    });
                                }
                            } else if entry.owner_ip != assigned_ip {
                                let owner_tx = ctrl_plane
                                    .lock()
                                    .await
                                    .get(&entry.owner_ip)
                                    .map(|p| p.control_tx.clone());
                                if let Some(tx) = owner_tx {
                                    let mut guard = tx.lock().await;
                                    let _ = write_control_msg(
                                        &mut guard,
                                        &ControlMessage::FileRequest {
                                            file_id,
                                            requester_ip: assigned_ip,
                                        },
                                    )
                                    .await;
                                }
                            }
                        }
                    }
                    Ok(Some(ControlMessage::RenamePeer { new_name })) => {
                        let sanitized = sanitize_nickname(&new_name);
                        let old = current_name.clone();
                        update_typing(&services.typing_peers, &snapshot, &old, false).await;
                        current_name = sanitized.clone();
                        if let Some(p) = ctrl_plane.lock().await.get_mut(&assigned_ip) {
                            p.name = sanitized.clone();
                        }
                        registry.lock().await.update_name(&peer_id, &sanitized);
                        {
                            let mut snap = snapshot.write().await;
                            snap.push_log(format!("{old} agora se chama '{sanitized}' ({assigned_ip})"));
                            snap.push_system_chat(format!("{old} mudou o nome para {sanitized}"));
                        }
                        refresh_snapshot(&ctrl_plane, &registry, &security, &host_name, &host_id, &host_id_short, host_ip, &host_tx_bytes, &host_rx_bytes, &snapshot).await;
                        broadcast_peer_list(&ctrl_plane, &host_name, &host_id_short, host_ip).await;
                    }
                    Ok(Some(ControlMessage::LanAnnounce { motd, port, .. })) => {
                        let fwd = ControlMessage::LanAnnounce {
                            owner_name: current_name.clone(),
                            owner_ip: assigned_ip,
                            motd: motd.clone(),
                            port,
                        };
                        if let Some(ref bridge) = mc_bridge {
                            bridge
                                .upsert_remote_world(current_name.clone(), assigned_ip, motd, port)
                                .await;
                        }
                        broadcast_control(&ctrl_plane, &fwd, Some(assigned_ip)).await;
                    }
                    Ok(Some(ControlMessage::Ping { seq })) => {
                        let mut guard = ctrl_tx.lock().await;
                        let _ = write_control_msg(&mut guard, &ControlMessage::Pong { seq }).await;
                    }
                    Ok(Some(ControlMessage::Leaving)) | Ok(None) | Err(_) => break,
                    _ => {}
                }
            }
        }
    }

    file_accept_task.abort();
    pkt_task.abort();
    update_typing(&services.typing_peers, &snapshot, &current_name, false).await;
    broadcast_control(
        &ctrl_plane,
        &ControlMessage::Typing {
            sender: current_name.clone(),
            is_typing: false,
        },
        Some(assigned_ip),
    )
    .await;
    data_plane.write().await.remove(&assigned_ip);
    let was_present = ctrl_plane.lock().await.remove(&assigned_ip).is_some();
    if was_present {
        {
            let mut snap = snapshot.write().await;
            snap.push_log(format!("{current_name} saiu ({assigned_ip})"));
            snap.push_system_chat(format!("{current_name} saiu da rede"));
        }
        refresh_snapshot(
            &ctrl_plane,
            &registry,
            &security,
            &host_name,
            &host_id,
            &host_id_short,
            host_ip,
            &host_tx_bytes,
            &host_rx_bytes,
            &snapshot,
        )
        .await;
        broadcast_peer_list(&ctrl_plane, &host_name, &host_id_short, host_ip).await;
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

#[inline]
fn host_ip_for(subnet_base: Ipv4Addr) -> Ipv4Addr {
    let o = subnet_base.octets();
    Ipv4Addr::new(o[0], o[1], o[2], 1)
}

async fn update_metrics(ctrl_plane: &Arc<Mutex<HashMap<Ipv4Addr, PeerControl>>>) {
    let mut map = ctrl_plane.lock().await;
    for p in map.values_mut() {
        let (rtt, path) = inspect_connection_metrics(&p.conn);
        p.rtt_ms = rtt;
        p.path = path;
    }
}

#[allow(clippy::too_many_arguments)]
async fn refresh_snapshot(
    ctrl_plane: &Arc<Mutex<HashMap<Ipv4Addr, PeerControl>>>,
    registry: &Arc<Mutex<HostRegistry>>,
    security: &Arc<Mutex<SecurityGuard>>,
    host_name: &Arc<RwLock<String>>,
    host_id: &str,
    host_id_short: &str,
    host_ip: Ipv4Addr,
    host_tx: &Arc<AtomicU64>,
    host_rx: &Arc<AtomicU64>,
    snapshot: &SharedSnapshot,
) {
    let hname = host_name.read().await.clone();
    let mut list = vec![PeerInfo {
        endpoint_id: host_id.to_string(),
        endpoint_id_short: host_id_short.to_string(),
        name: hname,
        virtual_ip: host_ip,
        is_host: true,
        is_self: true,
        rtt_ms: None,
        path: ConnectionPath::Direct,
        tx_bytes: host_tx.load(Ordering::Relaxed),
        rx_bytes: host_rx.load(Ordering::Relaxed),
    }];

    {
        let map = ctrl_plane.lock().await;
        for p in map.values() {
            list.push(PeerInfo {
                endpoint_id: p.endpoint_id.clone(),
                endpoint_id_short: p.endpoint_id_short.clone(),
                name: p.name.clone(),
                virtual_ip: p.virtual_ip,
                is_host: false,
                is_self: false,
                rtt_ms: p.rtt_ms,
                path: p.path,
                tx_bytes: p.tx_bytes.load(Ordering::Relaxed),
                rx_bytes: p.rx_bytes.load(Ordering::Relaxed),
            });
        }
    }
    list.sort_by_key(|p| p.virtual_ip);

    let records = registry.lock().await.list_records();
    let (blocked, banned) = {
        let g = security.lock().await;
        (g.blocked_attempts, g.banned_count())
    };

    let mut snap = snapshot.write().await;
    snap.peers = list;
    snap.host_registry = records;
    snap.security.blocked_attempts = blocked;
    snap.security.banned_count = banned;
}

async fn broadcast_peer_list(
    ctrl_plane: &Arc<Mutex<HashMap<Ipv4Addr, PeerControl>>>,
    host_name: &Arc<RwLock<String>>,
    host_id_short: &str,
    host_ip: Ipv4Addr,
) {
    let hname = host_name.read().await.clone();
    let mut summaries = vec![PeerSummary {
        endpoint_id_short: host_id_short.to_string(),
        name: hname,
        virtual_ip: host_ip,
        is_host: true,
        rtt_ms: None,
        path: ConnectionPath::Direct,
        tx_bytes: 0,
        rx_bytes: 0,
    }];

    {
        let map = ctrl_plane.lock().await;
        for p in map.values() {
            summaries.push(PeerSummary {
                endpoint_id_short: p.endpoint_id_short.clone(),
                name: p.name.clone(),
                virtual_ip: p.virtual_ip,
                is_host: false,
                rtt_ms: p.rtt_ms,
                path: p.path,
                tx_bytes: p.tx_bytes.load(Ordering::Relaxed),
                rx_bytes: p.rx_bytes.load(Ordering::Relaxed),
            });
        }
    }
    summaries.sort_by_key(|p| p.virtual_ip);

    broadcast_control(
        ctrl_plane,
        &ControlMessage::PeerListUpdate { peers: summaries },
        None,
    )
    .await;
}

async fn broadcast_control(
    ctrl_plane: &Arc<Mutex<HashMap<Ipv4Addr, PeerControl>>>,
    msg: &ControlMessage,
    exclude_ip: Option<Ipv4Addr>,
) {
    let targets: Vec<Arc<Mutex<SendStream>>> = {
        let map = ctrl_plane.lock().await;
        map.values()
            .filter(|p| Some(p.virtual_ip) != exclude_ip)
            .map(|p| p.control_tx.clone())
            .collect()
    };
    for tx in targets {
        let mut guard = tx.lock().await;
        let _ = write_control_msg(&mut guard, msg).await;
    }
}
