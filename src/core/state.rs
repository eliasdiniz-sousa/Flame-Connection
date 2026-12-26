use std::net::Ipv4Addr;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

use chrono::Local;
use serde::{Deserialize, Serialize};
use tokio::sync::RwLock;

use crate::core::storage::HostPeerRecord;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    Host,
    Guest,
}

impl Role {
    pub fn label(self) -> &'static str {
        match self {
            Role::Host => "HOST",
            Role::Guest => "CONVIDADO",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ConnectionPath {
    Direct,
    Relay,
    Unknown,
}

impl ConnectionPath {
    pub fn label(self) -> &'static str {
        match self {
            ConnectionPath::Direct => "P2P Direto",
            ConnectionPath::Relay => "Relay",
            ConnectionPath::Unknown => "Conectando",
        }
    }
}

#[derive(Debug, Clone)]
pub struct PeerInfo {
    pub endpoint_id: String,
    pub endpoint_id_short: String,
    pub name: String,
    pub virtual_ip: Ipv4Addr,
    pub is_host: bool,
    pub is_self: bool,
    pub rtt_ms: Option<u32>,
    pub path: ConnectionPath,
    pub tx_bytes: u64,
    pub rx_bytes: u64,
}

#[derive(Debug, Clone)]
pub struct LanWorld {
    pub owner_name: String,
    pub owner_ip: Ipv4Addr,
    pub motd: String,
    pub remote_port: u16,
    pub local_proxy_port: Option<u16>,
    pub last_seen: Instant,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChatReplyPreview {
    pub id: u64,
    pub sender: String,
    pub snippet: String,
}

#[derive(Debug, Clone)]
pub struct ChatEntry {
    pub id: u64,
    pub timestamp: String,
    pub sender: String,
    pub sender_ip: Ipv4Addr,
    pub text: String,
    pub is_system: bool,
    pub reply_to: Option<ChatReplyPreview>,
    pub reactions: Vec<(String, Vec<String>)>,
    pub attachment_id: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FileTransferStatus {
    Available,
    Downloading { received_bytes: u64 },
    Completed { saved_path: PathBuf },
    Failed(String),
}

#[derive(Debug, Clone)]
pub struct SharedFileInfo {
    pub file_id: u64,
    pub owner_name: String,
    pub owner_ip: Ipv4Addr,
    pub file_name: String,
    pub size_bytes: u64,
    pub blake3_short: String,
    pub status: FileTransferStatus,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RoomStatus {
    Idle,
    Starting,
    Connecting,
    Online,
    Error(String),
    Stopped,
}

impl RoomStatus {
    pub fn label(&self) -> &str {
        match self {
            RoomStatus::Idle => "Desconectado",
            RoomStatus::Starting => "Iniciando...",
            RoomStatus::Connecting => "Conectando...",
            RoomStatus::Online => "Online",
            RoomStatus::Error(_) => "Erro",
            RoomStatus::Stopped => "Desconectado",
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct SecuritySummary {
    pub blocked_attempts: u64,
    pub banned_count: usize,
    pub ufw_warning: Option<String>,
}

#[derive(Debug, Clone)]
pub struct RoomSnapshot {
    pub role: Role,
    pub status: RoomStatus,
    pub room_name: String,
    pub peer_name: String,
    pub virtual_ip: Option<Ipv4Addr>,
    pub host_ip: Ipv4Addr,
    pub prefix_len: u8,
    pub invite_code: String,
    pub peers: Vec<PeerInfo>,
    pub host_registry: Vec<HostPeerRecord>,
    pub lan_worlds: Vec<LanWorld>,
    pub chat: Vec<ChatEntry>,
    pub typing_peers: Vec<String>,
    pub shared_files: Vec<SharedFileInfo>,
    pub logs: Vec<String>,
    pub security: SecuritySummary,
    pub mc_bridge_note: Option<String>,
}

impl RoomSnapshot {
    pub fn new(role: Role, room_name: String, peer_name: String, invite_code: String) -> Self {
        Self {
            role,
            status: match role {
                Role::Host => RoomStatus::Starting,
                Role::Guest => RoomStatus::Connecting,
            },
            room_name,
            peer_name,
            virtual_ip: None,
            host_ip: Ipv4Addr::new(10, 77, 0, 1),
            prefix_len: 24,
            invite_code,
            peers: Vec::new(),
            host_registry: Vec::new(),
            lan_worlds: Vec::new(),
            chat: Vec::new(),
            typing_peers: Vec::new(),
            shared_files: Vec::new(),
            logs: Vec::new(),
            security: SecuritySummary::default(),
            mc_bridge_note: None,
        }
    }

    pub fn push_log(&mut self, msg: impl Into<String>) {
        let ts = Local::now().format("%H:%M:%S");
        self.logs.push(format!("[{ts}] {}", msg.into()));
        if self.logs.len() > 200 {
            let drain = self.logs.len() - 200;
            self.logs.drain(0..drain);
        }
    }

    pub fn push_system_chat(&mut self, text: impl Into<String>) {
        let ts = Local::now().format("%H:%M").to_string();
        self.chat.push(ChatEntry {
            id: 0,
            timestamp: ts,
            sender: "Sistema".to_string(),
            sender_ip: Ipv4Addr::UNSPECIFIED,
            text: text.into(),
            is_system: true,
            reply_to: None,
            reactions: Vec::new(),
            attachment_id: None,
        });
        self.trim_chat();
    }

    pub fn push_chat_message(
        &mut self,
        id: u64,
        sender: impl Into<String>,
        sender_ip: Ipv4Addr,
        text: impl Into<String>,
        reply_to_id: Option<u64>,
        attachment_id: Option<u64>,
    ) {
        let reply_to = reply_to_id.and_then(|target_id| {
            self.chat.iter().find(|e| e.id == target_id && target_id != 0).map(|orig| {
                ChatReplyPreview {
                    id: orig.id,
                    sender: orig.sender.clone(),
                    snippet: truncate_snippet(&orig.text, 72),
                }
            })
        });
        let ts = Local::now().format("%H:%M").to_string();
        self.chat.push(ChatEntry {
            id,
            timestamp: ts,
            sender: sender.into(),
            sender_ip,
            text: text.into(),
            is_system: false,
            reply_to,
            reactions: Vec::new(),
            attachment_id,
        });
        self.trim_chat();
    }

    pub fn toggle_reaction(&mut self, msg_id: u64, sender: &str, reaction: &str) {
        if msg_id == 0 {
            return;
        }
        let tag: String = reaction.trim().chars().take(16).collect();
        if tag.is_empty() {
            return;
        }
        let Some(entry) = self.chat.iter_mut().find(|e| e.id == msg_id) else {
            return;
        };
        if let Some(pos) = entry.reactions.iter().position(|(r, _)| r == &tag) {
            let users = &mut entry.reactions[pos].1;
            if let Some(u_pos) = users.iter().position(|u| u == sender) {
                users.remove(u_pos);
                if users.is_empty() {
                    entry.reactions.remove(pos);
                }
            } else {
                users.push(sender.to_string());
            }
        } else {
            entry.reactions.push((tag, vec![sender.to_string()]));
        }
    }

    pub fn upsert_shared_file(&mut self, file: SharedFileInfo) {
        if let Some(existing) = self
            .shared_files
            .iter_mut()
            .find(|f| f.file_id == file.file_id)
        {
            // Preserve local completed/downloading status if we already have it.
            existing.owner_name = file.owner_name;
            existing.file_name = file.file_name;
        } else {
            self.shared_files.push(file);
            if self.shared_files.len() > 100 {
                let drain = self.shared_files.len() - 100;
                self.shared_files.drain(0..drain);
            }
        }
    }

    pub fn set_file_status(&mut self, file_id: u64, status: FileTransferStatus) {
        if let Some(f) = self.shared_files.iter_mut().find(|f| f.file_id == file_id) {
            f.status = status;
        }
    }

    fn trim_chat(&mut self) {
        if self.chat.len() > 200 {
            let drain = self.chat.len() - 200;
            self.chat.drain(0..drain);
        }
    }
}

fn truncate_snippet(text: &str, max_chars: usize) -> String {
    let single_line: String = text
        .chars()
        .map(|c| if c == '\n' || c == '\r' { ' ' } else { c })
        .collect();
    let count = single_line.chars().count();
    if count <= max_chars {
        single_line
    } else {
        let mut out: String = single_line.chars().take(max_chars.saturating_sub(1)).collect();
        out.push('…');
        out
    }
}

pub type SharedSnapshot = Arc<RwLock<RoomSnapshot>>;

/// Frontend-agnostic commands sent by any UI (GUI, future CLI, or future TUI) to the engine.
#[derive(Debug, Clone)]
pub enum EngineCommand {
    SendChat {
        text: String,
        reply_to: Option<u64>,
    },
    ReactChat {
        msg_id: u64,
        reaction: String,
    },
    SetTyping(bool),
    ShareFile(PathBuf),
    DownloadFile {
        file_id: u64,
    },
    RenameSelf(String),
    KickPeer {
        ip: Ipv4Addr,
        ban: bool,
    },
    Disconnect,
}

pub fn format_bytes(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = KB * 1024.0;
    const GB: f64 = MB * 1024.0;
    let b = bytes as f64;
    if b >= GB {
        format!("{:.2} GB", b / GB)
    } else if b >= MB {
        format!("{:.1} MB", b / MB)
    } else if b >= KB {
        format!("{:.1} KB", b / KB)
    } else {
        format!("{bytes} B")
    }
}
