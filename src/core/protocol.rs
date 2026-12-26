use std::net::Ipv4Addr;

use anyhow::{anyhow, bail, Context, Result};
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use iroh::endpoint::{RecvStream, SendStream};
use iroh::EndpointAddr;
use serde::{Deserialize, Serialize};

use crate::core::state::ConnectionPath;

pub const ALPN: &[u8] = b"flame-connect/vpn/1";
pub const INVITE_PREFIX: &str = "flame://";
pub const PROTOCOL_VERSION: u8 = 2;
pub const DEFAULT_SUBNET_BASE: Ipv4Addr = Ipv4Addr::new(10, 77, 0, 0);
pub const DEFAULT_HOST_IP: Ipv4Addr = Ipv4Addr::new(10, 77, 0, 1);
pub const DEFAULT_PREFIX_LEN: u8 = 24;
pub const DEFAULT_MTU: u16 = 1140;
pub const MAX_CONTROL_FRAME_BYTES: usize = 64 * 1024;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InvitePayload {
    pub version: u8,
    pub room_name: String,
    pub endpoint_addr: EndpointAddr,
    pub requires_password: bool,
    pub custom_relay: Option<String>,
}

pub struct InviteCode;

impl InviteCode {
    pub fn encode(payload: &InvitePayload) -> Result<String> {
        let bytes = postcard::to_allocvec(payload).context("falha ao serializar convite")?;
        let encoded = URL_SAFE_NO_PAD.encode(bytes);
        Ok(format!("{INVITE_PREFIX}{encoded}"))
    }

    pub fn decode(raw: &str) -> Result<InvitePayload> {
        let trimmed = raw.trim();
        let b64 = trimmed
            .strip_prefix(INVITE_PREFIX)
            .ok_or_else(|| anyhow!("código de convite inválido (deve começar com flame://)"))?;
        let bytes = URL_SAFE_NO_PAD
            .decode(b64)
            .context("código de convite corrompido (base64 inválido)")?;
        let payload: InvitePayload = postcard::from_bytes(&bytes)
            .context("código de convite corrompido (formato inválido)")?;
        if payload.version != PROTOCOL_VERSION {
            bail!(
                "versão de convite incompatível: v{} (esperado v{})",
                payload.version,
                PROTOCOL_VERSION
            );
        }
        Ok(payload)
    }
}

/// Computes a BLAKE3 proof tying the room password to a fresh random challenge nonce.
pub fn compute_password_proof(nonce: &[u8; 32], password: &str) -> [u8; 32] {
    let mut hasher = blake3::Hasher::new();
    hasher.update(b"flame-connect-auth-v2");
    hasher.update(nonce);
    hasher.update(password.as_bytes());
    *hasher.finalize().as_bytes()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PeerSummary {
    pub endpoint_id_short: String,
    pub name: String,
    pub virtual_ip: Ipv4Addr,
    pub is_host: bool,
    pub rtt_ms: Option<u32>,
    pub path: ConnectionPath,
    pub tx_bytes: u64,
    pub rx_bytes: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum ControlMessage {
    ClientHello,
    HelloChallenge {
        nonce: [u8; 32],
        room_name: String,
        requires_password: bool,
    },
    JoinRequest {
        peer_name: String,
        password_proof: Option<[u8; 32]>,
    },
    JoinAccepted {
        assigned_ip: Ipv4Addr,
        host_ip: Ipv4Addr,
        prefix_len: u8,
        mtu: u16,
        room_name: String,
        host_name: String,
    },
    JoinRejected {
        reason: String,
    },
    PeerListUpdate {
        peers: Vec<PeerSummary>,
    },
    RenamePeer {
        new_name: String,
    },
    Kick {
        reason: String,
    },
    ChatMessage {
        id: u64,
        sender: String,
        sender_ip: Ipv4Addr,
        text: String,
        reply_to: Option<u64>,
        attachment_id: Option<u64>,
    },
    ChatReact {
        msg_id: u64,
        sender: String,
        reaction: String,
    },
    Typing {
        sender: String,
        is_typing: bool,
    },
    FileOffered {
        file_id: u64,
        owner_name: String,
        owner_ip: Ipv4Addr,
        file_name: String,
        size_bytes: u64,
        blake3_hex: String,
    },
    FileRequest {
        file_id: u64,
        requester_ip: Ipv4Addr,
    },
    LanAnnounce {
        owner_name: String,
        owner_ip: Ipv4Addr,
        motd: String,
        port: u16,
    },
    Ping {
        seq: u64,
    },
    Pong {
        seq: u64,
    },
    Leaving,
}

pub async fn write_control_msg(send: &mut SendStream, msg: &ControlMessage) -> Result<()> {
    let payload = postcard::to_allocvec(msg).context("falha ao serializar mensagem de controle")?;
    if payload.len() > MAX_CONTROL_FRAME_BYTES {
        bail!("mensagem de controle excede limite ({} bytes)", payload.len());
    }
    let len = (payload.len() as u32).to_be_bytes();
    send.write_all(&len)
        .await
        .context("falha ao enviar tamanho da mensagem")?;
    send.write_all(&payload)
        .await
        .context("falha ao enviar mensagem de controle")?;
    Ok(())
}

pub async fn read_control_msg(recv: &mut RecvStream) -> Result<Option<ControlMessage>> {
    let mut len_buf = [0u8; 4];
    match recv.read_exact(&mut len_buf).await {
        Ok(()) => {}
        Err(iroh::endpoint::ReadExactError::FinishedEarly(0)) => return Ok(None),
        Err(e) => return Err(anyhow!("falha ao ler tamanho da mensagem: {e}")),
    }
    let len = u32::from_be_bytes(len_buf) as usize;
    if len == 0 || len > MAX_CONTROL_FRAME_BYTES {
        bail!("tamanho de frame de controle inválido: {len}");
    }
    let mut payload = vec![0u8; len];
    recv.read_exact(&mut payload)
        .await
        .context("falha ao ler corpo da mensagem de controle")?;
    let msg: ControlMessage =
        postcard::from_bytes(&payload).context("falha ao decodificar mensagem de controle")?;
    Ok(Some(msg))
}

#[cfg(test)]
mod tests {
    use super::*;
    use iroh::SecretKey;

    #[test]
    fn invite_code_roundtrip() {
        let key = SecretKey::from_bytes(&[7u8; 32]);
        let addr = EndpointAddr::new(key.public());
        let payload = InvitePayload {
            version: PROTOCOL_VERSION,
            room_name: "Flame Survival".to_string(),
            endpoint_addr: addr.clone(),
            requires_password: true,
            custom_relay: Some("https://relay.example.com.".to_string()),
        };

        let code = InviteCode::encode(&payload).expect("encode ok");
        assert!(code.starts_with(INVITE_PREFIX));

        let decoded = InviteCode::decode(&format!("  {code}\n")).expect("decode ok");
        assert_eq!(decoded.room_name, "Flame Survival");
        assert_eq!(decoded.endpoint_addr.id, addr.id);
        assert!(decoded.requires_password);
    }

    #[test]
    fn invite_rejects_bad_prefix() {
        assert!(InviteCode::decode("radtop://old").is_err());
        assert!(InviteCode::decode("flame://!!!").is_err());
    }

    #[test]
    fn password_proof_differs() {
        let nonce = [11u8; 32];
        assert_eq!(
            compute_password_proof(&nonce, "1234"),
            compute_password_proof(&nonce, "1234")
        );
        assert_ne!(
            compute_password_proof(&nonce, "1234"),
            compute_password_proof(&nonce, "5678")
        );
    }
}
