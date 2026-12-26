use std::io;
use std::net::Ipv4Addr;
use std::sync::Arc;

use anyhow::{Context, Result};
use tokio::sync::{mpsc, Mutex};
use tun_rs::{AsyncDevice, DeviceBuilder};

use crate::core::packet::prefix_mask;

mod async_shims {
    use std::future::Future;
    use std::io;
    use std::pin::Pin;

    pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

    pub trait TunBackend: Send + Sync + 'static {
        fn recv<'a>(&'a self, buf: &'a mut [u8]) -> BoxFuture<'a, io::Result<usize>>;
        fn send<'a>(&'a self, buf: &'a [u8]) -> BoxFuture<'a, io::Result<usize>>;
    }
}

pub use async_shims::TunBackend;

/// Wrapper around a real kernel `tun_rs::AsyncDevice`.
pub struct RealTun {
    dev: Arc<AsyncDevice>,
}

impl TunBackend for RealTun {
    fn recv<'a>(&'a self, buf: &'a mut [u8]) -> async_shims::BoxFuture<'a, io::Result<usize>> {
        Box::pin(self.dev.recv(buf))
    }

    fn send<'a>(&'a self, buf: &'a [u8]) -> async_shims::BoxFuture<'a, io::Result<usize>> {
        Box::pin(self.dev.send(buf))
    }
}

/// In-memory TUN backend used for automated end-to-end integration tests.
pub struct MemoryTun {
    rx: Mutex<mpsc::Receiver<Vec<u8>>>,
    tx: mpsc::Sender<Vec<u8>>,
}

pub type MemoryTunPair = (Arc<dyn TunBackend>, mpsc::Sender<Vec<u8>>, mpsc::Receiver<Vec<u8>>);

impl MemoryTun {
    pub fn pair() -> MemoryTunPair {
        let (to_tun_tx, to_tun_rx) = mpsc::channel::<Vec<u8>>(256);
        let (from_tun_tx, from_tun_rx) = mpsc::channel::<Vec<u8>>(256);
        let backend = Arc::new(Self {
            rx: Mutex::new(to_tun_rx),
            tx: from_tun_tx,
        });
        (backend, to_tun_tx, from_tun_rx)
    }
}

impl TunBackend for MemoryTun {
    fn recv<'a>(&'a self, buf: &'a mut [u8]) -> async_shims::BoxFuture<'a, io::Result<usize>> {
        Box::pin(async move {
            let mut rx = self.rx.lock().await;
            match rx.recv().await {
                Some(pkt) => {
                    let n = pkt.len().min(buf.len());
                    buf[..n].copy_from_slice(&pkt[..n]);
                    Ok(n)
                }
                None => Err(io::Error::new(io::ErrorKind::UnexpectedEof, "memory tun closed")),
            }
        })
    }

    fn send<'a>(&'a self, buf: &'a [u8]) -> async_shims::BoxFuture<'a, io::Result<usize>> {
        let pkt = buf.to_vec();
        let len = pkt.len();
        Box::pin(async move {
            self.tx
                .send(pkt)
                .await
                .map_err(|_| io::Error::new(io::ErrorKind::BrokenPipe, "memory tun closed"))?;
            Ok(len)
        })
    }
}

pub fn default_tun_name() -> &'static str {
    #[cfg(target_os = "windows")]
    {
        "Flame Connect"
    }
    #[cfg(not(target_os = "windows"))]
    {
        "flame0"
    }
}

pub fn create_tun(ip: Ipv4Addr, prefix_len: u8, mtu: u16) -> Result<Arc<dyn TunBackend>> {
    let name = default_tun_name();
    let netmask = Ipv4Addr::from(prefix_mask(prefix_len));

    let dev = DeviceBuilder::new()
        .name(name)
        .mtu(mtu)
        .ipv4(ip, netmask, None)
        .build_async()
        .map_err(|e| format_tun_error(name, e))
        .context("não foi possível criar a interface de rede virtual")?;

    Ok(Arc::new(RealTun { dev: Arc::new(dev) }))
}

fn format_tun_error(name: &str, err: io::Error) -> anyhow::Error {
    #[cfg(target_os = "linux")]
    {
        anyhow::anyhow!(
            "falha ao criar interface '{name}': {err}\n\
             No Linux/Omarchy, rode o instalar.sh ou execute:\n\
               sudo setcap cap_net_admin+eip $(which flame-connect)"
        )
    }
    #[cfg(target_os = "windows")]
    {
        anyhow::anyhow!(
            "falha ao criar interface Wintun '{name}': {err}\n\
             No Windows, abra pelo start-flame-connect.bat (Administrador) com wintun.dll na mesma pasta."
        )
    }
    #[cfg(not(any(target_os = "linux", target_os = "windows")))]
    {
        anyhow::anyhow!("falha ao criar interface '{name}': {err}")
    }
}

/// Checks if `ufw` is active on Linux without allowing traffic on `flame0`.
pub fn detect_linux_ufw_warning() -> Option<String> {
    #[cfg(target_os = "linux")]
    {
        let active = std::process::Command::new("systemctl")
            .args(["is-active", "--quiet", "ufw"])
            .status()
            .map(|s| s.success())
            .unwrap_or(false);
        if !active {
            return None;
        }
        // Check if ufw user rules already mention flame0.
        if let Ok(rules) = std::fs::read_to_string("/etc/ufw/user.rules") {
            if rules.contains("flame0") {
                return None;
            }
        }
        Some("sudo ufw allow in on flame0".to_string())
    }
    #[cfg(not(target_os = "linux"))]
    {
        None
    }
}
