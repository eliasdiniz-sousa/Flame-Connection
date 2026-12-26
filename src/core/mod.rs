pub mod clipboard;
pub mod files;
pub mod guest;
pub mod host;
pub mod mc_lan;
pub mod packet;
pub mod protocol;
pub mod security;
pub mod state;
pub mod storage;
pub mod transport;
pub mod tun;

use std::sync::Arc;
use std::time::Duration;

use tokio::runtime::Handle;
use tokio::sync::{mpsc, RwLock};
use tokio_util::sync::CancellationToken;

pub use guest::GuestConfig;
pub use host::HostConfig;
pub use state::{EngineCommand, Role, RoomSnapshot, RoomStatus, SharedSnapshot};

/// High-level, frontend-agnostic controller for Flame Connect.
/// Can be embedded identically inside the GUI, a future CLI, or a future TUI.
pub struct FlameEngine {
    snapshot: SharedSnapshot,
    cmd_tx: mpsc::UnboundedSender<EngineCommand>,
    cancel: CancellationToken,
    task: tokio::task::JoinHandle<()>,
}

impl FlameEngine {
    pub fn start_host(rt: &Handle, config: HostConfig) -> Self {
        let snapshot = Arc::new(RwLock::new(RoomSnapshot::new(
            Role::Host,
            config.room_name.clone(),
            config.peer_name.clone(),
            String::new(),
        )));
        let (cmd_tx, cmd_rx) = mpsc::unbounded_channel();
        let cancel = CancellationToken::new();

        let snap_bg = snapshot.clone();
        let cancel_bg = cancel.clone();
        let task = rt.spawn(async move {
            if let Err(err) = host::run_host(config, snap_bg.clone(), cmd_rx, cancel_bg).await {
                let mut snap = snap_bg.write().await;
                snap.status = RoomStatus::Error(format!("{err:#}"));
                snap.push_log(format!("Erro: {err:#}"));
            }
        });

        Self {
            snapshot,
            cmd_tx,
            cancel,
            task,
        }
    }

    pub fn start_guest(rt: &Handle, config: GuestConfig) -> Self {
        let snapshot = Arc::new(RwLock::new(RoomSnapshot::new(
            Role::Guest,
            "Conectando...".to_string(),
            config.peer_name.clone(),
            config.invite_code.clone(),
        )));
        let (cmd_tx, cmd_rx) = mpsc::unbounded_channel();
        let cancel = CancellationToken::new();

        let snap_bg = snapshot.clone();
        let cancel_bg = cancel.clone();
        let task = rt.spawn(async move {
            if let Err(err) = guest::run_guest(config, snap_bg.clone(), cmd_rx, cancel_bg).await {
                let mut snap = snap_bg.write().await;
                snap.status = RoomStatus::Error(format!("{err:#}"));
                snap.push_log(format!("Erro: {err:#}"));
            }
        });

        Self {
            snapshot,
            cmd_tx,
            cancel,
            task,
        }
    }

    pub fn send_command(&self, cmd: EngineCommand) {
        let _ = self.cmd_tx.send(cmd);
    }

    pub fn snapshot(&self) -> Option<RoomSnapshot> {
        self.snapshot.try_read().ok().map(|g| g.clone())
    }

    pub fn stop(self) {
        let _ = self.cmd_tx.send(EngineCommand::Disconnect);
        self.cancel.cancel();
        let task = self.task;
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(300));
            task.abort();
        });
    }
}

#[cfg(test)]
mod e2e_tests {
    use std::net::Ipv4Addr;
    use std::sync::Arc;
    use std::time::Duration;

    use tokio::sync::{mpsc, RwLock};
    use tokio_util::sync::CancellationToken;

    use super::guest::{run_guest_with_backend, GuestConfig};
    use super::host::{start_host_with_backend, HostConfig};
    use super::packet::{make_test_ipv4, parse_ipv4};
    use super::protocol::{DEFAULT_MTU, DEFAULT_PREFIX_LEN, DEFAULT_SUBNET_BASE};
    use super::state::{
        EngineCommand, FileTransferStatus, Role, RoomSnapshot, RoomStatus,
    };
    use super::storage::HostRegistry;
    use super::transport::RelayOption;
    use super::tun::MemoryTun;

    async fn wait_online(snap: &Arc<RwLock<RoomSnapshot>>) -> Ipv4Addr {
        tokio::time::timeout(Duration::from_secs(10), async {
            loop {
                if let Some(ip) = {
                    let s = snap.read().await;
                    if s.status == RoomStatus::Online {
                        s.virtual_ip
                    } else {
                        None
                    }
                } {
                    return ip;
                }
                tokio::time::sleep(Duration::from_millis(40)).await;
            }
        })
        .await
        .expect("guest online")
    }

    #[tokio::test]
    async fn e2e_security_packets_rename_and_kick() {
        let cancel = CancellationToken::new();
        let (host_tun, host_in_tx, mut host_out_rx) = MemoryTun::pair();
        let host_snap = Arc::new(RwLock::new(RoomSnapshot::new(
            Role::Host,
            "Flame E2E".to_string(),
            "Elias".to_string(),
            String::new(),
        )));
        let (host_cmd_tx, host_cmd_rx) = mpsc::unbounded_channel();

        let running_host = start_host_with_backend(
            HostConfig {
                peer_name: "Elias".to_string(),
                room_name: "Flame E2E".to_string(),
                password: Some("fogo123".to_string()),
                custom_relay: None,
                mtu: DEFAULT_MTU,
                subnet_base: DEFAULT_SUBNET_BASE,
                prefix_len: DEFAULT_PREFIX_LEN,
                ..HostConfig::default()
            },
            host_tun,
            RelayOption::Disabled,
            HostRegistry::in_memory(),
            None,
            host_snap.clone(),
            host_cmd_rx,
            cancel.clone(),
        )
        .await
        .expect("host start");

        let invite = running_host.invite_code.clone();
        assert!(invite.starts_with("flame://"));

        // Wrong password rejected + recorded in security metrics.
        let (bad_tun, _, _) = MemoryTun::pair();
        let bad_snap = Arc::new(RwLock::new(RoomSnapshot::new(
            Role::Guest,
            String::new(),
            "Bad".to_string(),
            invite.clone(),
        )));
        let (_, bad_cmd_rx) = mpsc::unbounded_channel();
        let bad_res = run_guest_with_backend(
            GuestConfig {
                peer_name: "Bad".to_string(),
                invite_code: invite.clone(),
                password: Some("wrong".to_string()),
                mtu_override: None,
                ..GuestConfig::default()
            },
            bad_tun,
            RelayOption::Disabled,
            None,
            bad_snap,
            bad_cmd_rx,
            cancel.child_token(),
        )
        .await;
        assert!(bad_res.is_err());

        // Guest 1 joins.
        let (g1_tun, g1_in_tx, mut g1_out_rx) = MemoryTun::pair();
        let g1_snap = Arc::new(RwLock::new(RoomSnapshot::new(
            Role::Guest,
            String::new(),
            "Amigo1".to_string(),
            invite.clone(),
        )));
        let (g1_cmd_tx, g1_cmd_rx) = mpsc::unbounded_channel();
        let g1_invite = invite.clone();
        let g1_snap_bg = g1_snap.clone();
        let g1_cancel = cancel.child_token();
        let g1_task = tokio::spawn(async move {
            run_guest_with_backend(
                GuestConfig {
                    peer_name: "Amigo1".to_string(),
                    invite_code: g1_invite,
                    password: Some("fogo123".to_string()),
                    mtu_override: None,
                    ..GuestConfig::default()
                },
                g1_tun,
                RelayOption::Disabled,
                None,
                g1_snap_bg,
                g1_cmd_rx,
                g1_cancel,
            )
            .await
        });
        let g1_ip = wait_online(&g1_snap).await;
        assert_eq!(g1_ip, Ipv4Addr::new(10, 77, 0, 2));

        // Guest 2 joins.
        let (g2_tun, _, mut g2_out_rx) = MemoryTun::pair();
        let g2_snap = Arc::new(RwLock::new(RoomSnapshot::new(
            Role::Guest,
            String::new(),
            "Amigo2".to_string(),
            invite.clone(),
        )));
        let (_, g2_cmd_rx) = mpsc::unbounded_channel();
        let g2_snap_bg = g2_snap.clone();
        let g2_cancel = cancel.child_token();
        let g2_task = tokio::spawn(async move {
            run_guest_with_backend(
                GuestConfig {
                    peer_name: "Amigo2".to_string(),
                    invite_code: invite,
                    password: Some("fogo123".to_string()),
                    mtu_override: None,
                    ..GuestConfig::default()
                },
                g2_tun,
                RelayOption::Disabled,
                None,
                g2_snap_bg,
                g2_cmd_rx,
                g2_cancel,
            )
            .await
        });
        let g2_ip = wait_online(&g2_snap).await;
        assert_eq!(g2_ip, Ipv4Addr::new(10, 77, 0, 3));

        // Host -> Guest 1 packet.
        let p1 = make_test_ipv4(Ipv4Addr::new(10, 77, 0, 1), g1_ip, 17, b"ping");
        host_in_tx.send(p1.clone()).await.unwrap();
        let r1 = tokio::time::timeout(Duration::from_secs(5), g1_out_rx.recv())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(r1, p1);

        // Oversized packet Guest 1 -> Host (stream fallback).
        let big = make_test_ipv4(g1_ip, Ipv4Addr::new(10, 77, 0, 1), 17, &vec![0x5Au8; 1300]);
        g1_in_tx.send(big.clone()).await.unwrap();
        let r_big = tokio::time::timeout(Duration::from_secs(5), host_out_rx.recv())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(r_big, big);

        // Peer-to-peer routing Guest 1 -> Guest 2.
        let p2p = make_test_ipv4(g1_ip, g2_ip, 17, b"minecraft");
        g1_in_tx.send(p2p.clone()).await.unwrap();
        let r_p2p = tokio::time::timeout(Duration::from_secs(5), g2_out_rx.recv())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(parse_ipv4(&r_p2p).unwrap().src, g1_ip);
        assert_eq!(&r_p2p[20..], b"minecraft");

        // Live rename by Guest 1.
        g1_cmd_tx
            .send(EngineCommand::RenameSelf("LucasPro".to_string()))
            .unwrap();
        tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                let renamed = host_snap
                    .read()
                    .await
                    .peers
                    .iter()
                    .any(|p| p.virtual_ip == g1_ip && p.name == "LucasPro");
                if renamed {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(40)).await;
            }
        })
        .await
        .expect("live rename reflected on host");

        // Host kicks Guest 2.
        host_cmd_tx
            .send(EngineCommand::KickPeer { ip: g2_ip, ban: false })
            .unwrap();
        tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                if !host_snap
                    .read()
                    .await
                    .peers
                    .iter()
                    .any(|p| p.virtual_ip == g2_ip)
                {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(40)).await;
            }
        })
        .await
        .expect("kicked peer removed");

        // Security blocked counter incremented from wrong password.
        assert!(host_snap.read().await.security.blocked_attempts >= 1);

        cancel.cancel();
        let _ = tokio::time::timeout(Duration::from_secs(3), g1_task).await;
        let _ = tokio::time::timeout(Duration::from_secs(3), g2_task).await;
        let _ = tokio::time::timeout(Duration::from_secs(3), running_host.task).await;
    }

    #[tokio::test]
    async fn e2e_refined_chat_and_file_sharing() {
        let cancel = CancellationToken::new();
        let test_root = std::env::temp_dir().join(format!(
            "flame_e2e_chat_files_{}",
            rand::random::<u64>()
        ));
        let host_dl = test_root.join("host_dl");
        let g1_dl = test_root.join("g1_dl");
        let g2_dl = test_root.join("g2_dl");
        tokio::fs::create_dir_all(&test_root).await.unwrap();

        let (host_tun, _, _) = MemoryTun::pair();
        let host_snap = Arc::new(RwLock::new(RoomSnapshot::new(
            Role::Host,
            "Flame Chat+Files".to_string(),
            "HostUser".to_string(),
            String::new(),
        )));
        let (host_cmd_tx, host_cmd_rx) = mpsc::unbounded_channel();

        let running_host = start_host_with_backend(
            HostConfig {
                peer_name: "HostUser".to_string(),
                room_name: "Flame Chat+Files".to_string(),
                password: None,
                custom_relay: None,
                mtu: DEFAULT_MTU,
                subnet_base: DEFAULT_SUBNET_BASE,
                prefix_len: DEFAULT_PREFIX_LEN,
                enable_mc_lan_bridge: false,
                ..HostConfig::default()
            },
            host_tun,
            RelayOption::Disabled,
            HostRegistry::in_memory(),
            Some(host_dl.clone()),
            host_snap.clone(),
            host_cmd_rx,
            cancel.clone(),
        )
        .await
        .expect("host start");
        let invite = running_host.invite_code.clone();

        // Guest 1
        let (g1_tun, _, _) = MemoryTun::pair();
        let g1_snap = Arc::new(RwLock::new(RoomSnapshot::new(
            Role::Guest,
            String::new(),
            "Alice".to_string(),
            invite.clone(),
        )));
        let (g1_cmd_tx, g1_cmd_rx) = mpsc::unbounded_channel();
        let g1_task = tokio::spawn({
            let invite = invite.clone();
            let snap = g1_snap.clone();
            let c = cancel.child_token();
            let dl = g1_dl.clone();
            async move {
                run_guest_with_backend(
                    GuestConfig {
                        peer_name: "Alice".to_string(),
                        invite_code: invite,
                        password: None,
                        mtu_override: None,
                        enable_mc_lan_bridge: false,
                        ..GuestConfig::default()
                    },
                    g1_tun,
                    RelayOption::Disabled,
                    Some(dl),
                    snap,
                    g1_cmd_rx,
                    c,
                )
                .await
            }
        });
        let _g1_ip = wait_online(&g1_snap).await;

        // Guest 2
        let (g2_tun, _, _) = MemoryTun::pair();
        let g2_snap = Arc::new(RwLock::new(RoomSnapshot::new(
            Role::Guest,
            String::new(),
            "Bob".to_string(),
            invite.clone(),
        )));
        let (g2_cmd_tx, g2_cmd_rx) = mpsc::unbounded_channel();
        let g2_task = tokio::spawn({
            let invite = invite.clone();
            let snap = g2_snap.clone();
            let c = cancel.child_token();
            let dl = g2_dl.clone();
            async move {
                run_guest_with_backend(
                    GuestConfig {
                        peer_name: "Bob".to_string(),
                        invite_code: invite,
                        password: None,
                        mtu_override: None,
                        enable_mc_lan_bridge: false,
                        ..GuestConfig::default()
                    },
                    g2_tun,
                    RelayOption::Disabled,
                    Some(dl),
                    snap,
                    g2_cmd_rx,
                    c,
                )
                .await
            }
        });
        let _g2_ip = wait_online(&g2_snap).await;

        // 1. Typing indicator: Alice starts typing -> Host & Bob see "Alice".
        g1_cmd_tx.send(EngineCommand::SetTyping(true)).unwrap();
        tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                let h_has = host_snap.read().await.typing_peers.iter().any(|n| n == "Alice");
                let b_has = g2_snap.read().await.typing_peers.iter().any(|n| n == "Alice");
                if h_has && b_has {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(30)).await;
            }
        })
        .await
        .expect("typing indicator propagated");

        // 2. Chat message from Alice clears typing and gets canonical msg_id on all peers.
        g1_cmd_tx
            .send(EngineCommand::SendChat {
                text: "Bora jogar!".to_string(),
                reply_to: None,
            })
            .unwrap();
        let first_msg_id = tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                let id_opt = g2_snap
                    .read()
                    .await
                    .chat
                    .iter()
                    .find(|c| c.sender == "Alice" && c.text == "Bora jogar!")
                    .map(|c| c.id);
                if let Some(id) = id_opt {
                    if id > 0 && !g2_snap.read().await.typing_peers.iter().any(|n| n == "Alice") {
                        return id;
                    }
                }
                tokio::time::sleep(Duration::from_millis(30)).await;
            }
        })
        .await
        .expect("alice message delivered with canonical id");

        // 3. Bob replies to Alice's message, and Host reacts to Alice's message.
        g2_cmd_tx
            .send(EngineCommand::SendChat {
                text: "Partiu!".to_string(),
                reply_to: Some(first_msg_id),
            })
            .unwrap();
        host_cmd_tx
            .send(EngineCommand::ReactChat {
                msg_id: first_msg_id,
                reaction: "GG".to_string(),
            })
            .unwrap();

        tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                let snap = g1_snap.read().await;
                let has_reply = snap.chat.iter().any(|c| {
                    c.sender == "Bob"
                        && c.text == "Partiu!"
                        && c.reply_to
                            .as_ref()
                            .is_some_and(|r| r.id == first_msg_id && r.sender == "Alice")
                });
                let has_react = snap.chat.iter().any(|c| {
                    c.id == first_msg_id
                        && c.reactions
                            .iter()
                            .any(|(tag, users)| tag == "GG" && users.iter().any(|u| u == "HostUser"))
                });
                if has_reply && has_react {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(30)).await;
            }
        })
        .await
        .expect("reply and reaction synced across room");

        // 4. File sharing Host -> Guest 1 (multi-chunk 180 KiB file + BLAKE3 verify).
        let host_src_path = test_root.join("mapa_host.dat");
        let host_file_bytes: Vec<u8> = (0..(180 * 1024)).map(|i| ((i * 31) % 256) as u8).collect();
        tokio::fs::write(&host_src_path, &host_file_bytes).await.unwrap();

        host_cmd_tx
            .send(EngineCommand::ShareFile(host_src_path.clone()))
            .unwrap();

        let host_file_id = tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                let s = g1_snap.read().await;
                if let Some(f) = s.shared_files.iter().find(|f| f.file_name == "mapa_host.dat") {
                    if s.chat.iter().any(|c| c.attachment_id == Some(f.file_id)) {
                        return f.file_id;
                    }
                }
                tokio::time::sleep(Duration::from_millis(30)).await;
            }
        })
        .await
        .expect("guest 1 saw host file offer + chat attachment");

        g1_cmd_tx
            .send(EngineCommand::DownloadFile {
                file_id: host_file_id,
            })
            .unwrap();

        let g1_saved = tokio::time::timeout(Duration::from_secs(10), async {
            loop {
                if let Some(f) = g1_snap
                    .read()
                    .await
                    .shared_files
                    .iter()
                    .find(|f| f.file_id == host_file_id)
                {
                    if let FileTransferStatus::Completed { saved_path } = &f.status {
                        return saved_path.clone();
                    }
                }
                tokio::time::sleep(Duration::from_millis(40)).await;
            }
        })
        .await
        .expect("guest 1 downloaded host file");
        let downloaded_host_bytes = tokio::fs::read(&g1_saved).await.unwrap();
        assert_eq!(downloaded_host_bytes, host_file_bytes);

        // 5. File sharing Guest 1 -> Guest 2 (peer-to-peer streamed via Host!) AND Guest 1 -> Host.
        let g1_src_path = test_root.join("mods_alice.zip");
        let g1_file_bytes: Vec<u8> = (0..(150 * 1024)).map(|i| ((i * 17 + 5) % 256) as u8).collect();
        tokio::fs::write(&g1_src_path, &g1_file_bytes).await.unwrap();

        g1_cmd_tx
            .send(EngineCommand::ShareFile(g1_src_path.clone()))
            .unwrap();

        let g1_file_id = tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                let s = g2_snap.read().await;
                if let Some(f) = s.shared_files.iter().find(|f| f.file_name == "mods_alice.zip") {
                    return f.file_id;
                }
                tokio::time::sleep(Duration::from_millis(30)).await;
            }
        })
        .await
        .expect("guest 2 saw guest 1 file offer");

        // Both Guest 2 and Host download Alice's file on demand.
        g2_cmd_tx
            .send(EngineCommand::DownloadFile { file_id: g1_file_id })
            .unwrap();
        host_cmd_tx
            .send(EngineCommand::DownloadFile { file_id: g1_file_id })
            .unwrap();

        let (g2_saved, host_saved) = tokio::time::timeout(Duration::from_secs(10), async {
            loop {
                let g2_done = g2_snap
                    .read()
                    .await
                    .shared_files
                    .iter()
                    .find(|f| f.file_id == g1_file_id)
                    .and_then(|f| match &f.status {
                        FileTransferStatus::Completed { saved_path } => Some(saved_path.clone()),
                        _ => None,
                    });
                let host_done = host_snap
                    .read()
                    .await
                    .shared_files
                    .iter()
                    .find(|f| f.file_id == g1_file_id)
                    .and_then(|f| match &f.status {
                        FileTransferStatus::Completed { saved_path } => Some(saved_path.clone()),
                        _ => None,
                    });
                if let (Some(p2), Some(ph)) = (g2_done, host_done) {
                    return (p2, ph);
                }
                tokio::time::sleep(Duration::from_millis(40)).await;
            }
        })
        .await
        .expect("guest 2 and host downloaded guest 1 file");

        assert_eq!(tokio::fs::read(&g2_saved).await.unwrap(), g1_file_bytes);
        assert_eq!(tokio::fs::read(&host_saved).await.unwrap(), g1_file_bytes);

        cancel.cancel();
        let _ = tokio::time::timeout(Duration::from_secs(3), g1_task).await;
        let _ = tokio::time::timeout(Duration::from_secs(3), g2_task).await;
        let _ = tokio::time::timeout(Duration::from_secs(3), running_host.task).await;
        let _ = tokio::fs::remove_dir_all(&test_root).await;
    }
}
