use std::str::FromStr;
use std::time::Duration;

use anyhow::{Context, Result};
use bytes::Bytes;
use iroh::endpoint::{presets, Connection};
use iroh::{Endpoint, RelayMode, RelayUrl};
use tokio::sync::mpsc;

use crate::core::protocol::ALPN;
use crate::core::state::ConnectionPath;

#[derive(Debug, Clone)]
pub enum RelayOption {
    Default,
    Custom(String),
    #[allow(dead_code)]
    Disabled,
}

impl RelayOption {
    pub fn from_optional_url(url: Option<String>) -> Self {
        match url {
            Some(u) if !u.trim().is_empty() => RelayOption::Custom(u.trim().to_string()),
            _ => RelayOption::Default,
        }
    }
}

pub async fn build_endpoint(relay: RelayOption) -> Result<Endpoint> {
    let wait_online = !matches!(relay, RelayOption::Disabled);
    let builder = match relay {
        RelayOption::Default => Endpoint::builder(presets::N0)
            .alpns(vec![ALPN.to_vec()])
            .relay_mode(RelayMode::Default),
        RelayOption::Custom(url_str) => {
            let url = RelayUrl::from_str(&url_str)
                .with_context(|| format!("URL de relay inválida: '{url_str}'"))?;
            Endpoint::builder(presets::N0)
                .alpns(vec![ALPN.to_vec()])
                .relay_mode(RelayMode::custom([url]))
        }
        RelayOption::Disabled => Endpoint::builder(presets::Minimal)
            .alpns(vec![ALPN.to_vec()])
            .relay_mode(RelayMode::Disabled)
            .bind_addr((std::net::Ipv4Addr::LOCALHOST, 0))
            .context("endereço de loopback inválido")?,
    };

    let endpoint = builder
        .bind()
        .await
        .context("falha ao iniciar endpoint P2P (iroh)")?;

    if wait_online {
        let _ = tokio::time::timeout(Duration::from_secs(5), endpoint.online()).await;
    }

    Ok(endpoint)
}

/// Sends a raw IPv4 packet over an Iroh QUIC connection.
/// Hot path uses unreliable QUIC datagrams (lowest latency for gaming).
/// Falls back to a framed unidirectional stream if the packet exceeds `max_datagram_size()`.
#[inline]
pub async fn send_ip_packet(conn: &Connection, pkt: &[u8]) -> Result<()> {
    if pkt.len() > u16::MAX as usize {
        return Ok(());
    }

    let can_datagram = conn
        .max_datagram_size()
        .is_some_and(|max| pkt.len() <= max);

    if can_datagram {
        match conn.send_datagram(Bytes::copy_from_slice(pkt)) {
            Ok(()) => return Ok(()),
            Err(iroh::endpoint::SendDatagramError::TooLarge) => {}
            Err(e) => return Err(anyhow::anyhow!("erro ao enviar datagrama: {e}")),
        }
    }

    let mut send = conn
        .open_uni()
        .await
        .context("falha ao abrir stream fallback para pacote IP")?;
    let len = (pkt.len() as u16).to_be_bytes();
    send.write_all(&len).await?;
    send.write_all(pkt).await?;
    send.finish()?;
    Ok(())
}

/// Spawns receiver tasks for both QUIC datagrams and fallback unidirectional streams.
pub fn spawn_packet_receiver(conn: Connection, tx_packets: mpsc::Sender<Vec<u8>>) {
    let conn_dg = conn.clone();
    let tx_dg = tx_packets.clone();
    tokio::spawn(async move {
        while let Ok(dg) = conn_dg.read_datagram().await {
            if tx_dg.send(dg.to_vec()).await.is_err() {
                break;
            }
        }
    });

    tokio::spawn(async move {
        loop {
            let mut recv = match conn.accept_uni().await {
                Ok(r) => r,
                Err(_) => break,
            };
            let tx_uni = tx_packets.clone();
            tokio::spawn(async move {
                let mut len_buf = [0u8; 2];
                if recv.read_exact(&mut len_buf).await.is_err() {
                    return;
                }
                let len = u16::from_be_bytes(len_buf) as usize;
                if len == 0 {
                    return;
                }
                let mut pkt = vec![0u8; len];
                if recv.read_exact(&mut pkt).await.is_err() {
                    return;
                }
                let _ = tx_uni.send(pkt).await;
            });
        }
    });
}

/// Inspects the selected QUIC path to report RTT (ms) and Direct vs Relay.
pub fn inspect_connection_metrics(conn: &Connection) -> (Option<u32>, ConnectionPath) {
    let paths = conn.paths();
    let mut best: Option<(Option<u32>, ConnectionPath)> = None;

    for path in paths.iter() {
        let kind = if path.is_ip() {
            ConnectionPath::Direct
        } else if path.is_relay() {
            ConnectionPath::Relay
        } else {
            ConnectionPath::Unknown
        };
        let rtt_ms = Some(path.rtt().as_millis() as u32);
        if path.is_selected() {
            return (rtt_ms, kind);
        }
        if best.is_none() {
            best = Some((rtt_ms, kind));
        }
    }

    best.unwrap_or((None, ConnectionPath::Unknown))
}
