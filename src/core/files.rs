use std::net::Ipv4Addr;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use anyhow::{anyhow, bail, Context, Result};
use iroh::endpoint::{RecvStream, SendStream};
use serde::{Deserialize, Serialize};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

use crate::core::state::{FileTransferStatus, SharedSnapshot};

/// Default maximum size for a single shared document/file (100 MiB).
pub const MAX_FILE_SIZE_BYTES: u64 = 100 * 1024 * 1024;

/// Absolute protocol hard cap for configurable max file size (500 MiB).
pub const ABSOLUTE_MAX_FILE_SIZE_BYTES: u64 = 500 * 1024 * 1024;

/// Streaming chunk size for disk & QUIC I/O (64 KiB — keeps RAM tiny while gaming).
pub const FILE_CHUNK_BYTES: usize = 64 * 1024;

const MAX_STREAM_HEADER_BYTES: usize = 16 * 1024;

#[derive(Debug, Clone)]
pub struct PreparedFile {
    pub path: PathBuf,
    pub file_name: String,
    pub size_bytes: u64,
    pub blake3_hex: String,
}

/// Framed header sent at the beginning of a dedicated QUIC bidirectional file stream.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FileStreamHeader {
    pub file_id: u64,
    pub requester_ip: Ipv4Addr,
    pub file_name: String,
    pub size_bytes: u64,
    pub blake3_hex: String,
}

/// Computes the sleep duration required to pace `chunk_bytes` at `limit_mbps` (MiB/s).
/// Returns `None` when `limit_mbps == 0` (unlimited) or if `elapsed` already meets the target.
pub fn compute_chunk_pacing_delay(
    chunk_bytes: usize,
    limit_mbps: u32,
    elapsed: Duration,
) -> Option<Duration> {
    if limit_mbps == 0 || chunk_bytes == 0 {
        return None;
    }
    let bytes_per_sec = u128::from(limit_mbps) * 1024 * 1024;
    let target_nanos = (chunk_bytes as u128 * 1_000_000_000u128) / bytes_per_sec;
    let target = Duration::from_nanos(target_nanos.min(u128::from(u64::MAX)) as u64);
    target.checked_sub(elapsed).filter(|d| !d.is_zero())
}

/// Lightweight async chunk pacing helper so file transfers never saturate gaming bandwidth.
pub async fn pace_chunk(chunk_bytes: usize, limit_mbps: u32, chunk_started: Instant) {
    if let Some(delay) =
        compute_chunk_pacing_delay(chunk_bytes, limit_mbps, chunk_started.elapsed())
    {
        tokio::time::sleep(delay).await;
    }
}

/// Sanitizes any untrusted filename to prevent path traversal and invalid filesystem chars.
pub fn sanitize_filename(raw: &str) -> String {
    // Take only the last segment across both Unix '/' and Windows '\' separators.
    let base = raw
        .rsplit(['/', '\\'])
        .find(|seg| !seg.is_empty())
        .unwrap_or("");

    let mut clean: String = base
        .chars()
        .filter(|c| !c.is_control() && *c != '\0')
        .map(|c| match c {
            '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*' => '_',
            other => other,
        })
        .collect();

    // Strip leading dots/spaces (blocks ".", "..", hidden dotfiles) and trailing dots/spaces.
    clean = clean
        .trim_start_matches(|c: char| c == '.' || c.is_whitespace())
        .trim_end_matches(|c: char| c == '.' || c.is_whitespace())
        .to_string();

    if clean.is_empty() {
        return "arquivo.bin".to_string();
    }

    // Clamp to 128 chars while trying to preserve the file extension.
    if clean.chars().count() > 128 {
        if let Some((stem, ext)) = clean.rsplit_once('.') {
            let ext_clean: String = ext.chars().take(16).collect();
            let max_stem = 128usize.saturating_sub(ext_clean.chars().count() + 1);
            let stem_clean: String = stem.chars().take(max_stem).collect();
            if !stem_clean.is_empty() && !ext_clean.is_empty() {
                return format!("{stem_clean}.{ext_clean}");
            }
        }
        clean = clean.chars().take(128).collect();
    }

    clean
}

/// Short 12-char BLAKE3 digest preview for UI badges.
pub fn short_blake3(hex: &str) -> String {
    hex.chars().take(12).collect()
}

/// Default destination directory for downloaded Flame Connect files.
pub fn downloads_dir() -> PathBuf {
    #[cfg(target_os = "windows")]
    {
        if let Ok(profile) = std::env::var("USERPROFILE") {
            return PathBuf::from(profile)
                .join("Downloads")
                .join("FlameConnect");
        }
        PathBuf::from("FlameConnect")
    }
    #[cfg(not(target_os = "windows"))]
    {
        if let Ok(home) = std::env::var("HOME") {
            return PathBuf::from(home).join("Downloads").join("FlameConnect");
        }
        PathBuf::from("FlameConnect")
    }
}

/// Produces a collision-safe file path inside `dir`, e.g. `name (1).ext` if `name.ext` exists.
pub fn collision_safe_path(dir: &Path, raw_file_name: &str) -> PathBuf {
    let safe_name = sanitize_filename(raw_file_name);
    let candidate = dir.join(&safe_name);
    if !candidate.exists() {
        return candidate;
    }

    let (stem, ext) = match safe_name.rsplit_once('.') {
        Some((s, e)) if !s.is_empty() && !e.is_empty() => (s, Some(e)),
        _ => (safe_name.as_str(), None),
    };

    for idx in 1..=9999u32 {
        let name = match ext {
            Some(e) => format!("{stem} ({idx}).{e}"),
            None => format!("{stem} ({idx})"),
        };
        let path = dir.join(name);
        if !path.exists() {
            return path;
        }
    }

    let fallback = format!("{stem}_{}", chrono::Local::now().timestamp_millis());
    match ext {
        Some(e) => dir.join(format!("{fallback}.{e}")),
        None => dir.join(fallback),
    }
}

/// Computes a streaming BLAKE3 hash using the default 100 MiB cap.
pub async fn hash_file_streaming(path: &Path) -> Result<(u64, String)> {
    hash_file_streaming_with_limit(path, MAX_FILE_SIZE_BYTES).await
}

/// Computes a streaming BLAKE3 hash of a file using a fixed 64 KiB buffer (never loads full file into RAM).
pub async fn hash_file_streaming_with_limit(path: &Path, max_bytes: u64) -> Result<(u64, String)> {
    let cap = max_bytes.min(ABSOLUTE_MAX_FILE_SIZE_BYTES);
    let mut file = tokio::fs::File::open(path)
        .await
        .with_context(|| format!("não foi possível abrir '{}'", path.display()))?;
    let mut hasher = blake3::Hasher::new();
    let mut buf = vec![0u8; FILE_CHUNK_BYTES];
    let mut total: u64 = 0;

    loop {
        let n = file.read(&mut buf).await.context("falha ao ler arquivo")?;
        if n == 0 {
            break;
        }
        total = total.saturating_add(n as u64);
        if total > cap {
            bail!("arquivo excede o limite de {} MB", cap / (1024 * 1024));
        }
        hasher.update(&buf[..n]);
    }

    Ok((total, hasher.finalize().to_hex().to_string()))
}

/// Validates a local file using the default 100 MiB cap.
pub async fn prepare_local_file(path: &Path) -> Result<PreparedFile> {
    prepare_local_file_with_limit(path, MAX_FILE_SIZE_BYTES).await
}

/// Validates a local file against `max_bytes`, sanitizes its name, and computes its streaming BLAKE3 hash.
pub async fn prepare_local_file_with_limit(path: &Path, max_bytes: u64) -> Result<PreparedFile> {
    let cap = max_bytes.min(ABSOLUTE_MAX_FILE_SIZE_BYTES);
    let meta = tokio::fs::metadata(path)
        .await
        .with_context(|| format!("arquivo não encontrado: '{}'", path.display()))?;
    if !meta.is_file() {
        bail!("apenas arquivos regulares podem ser compartilhados");
    }
    if meta.len() > cap {
        bail!(
            "arquivo muito grande ({:.1} MB). Limite: {} MB",
            meta.len() as f64 / (1024.0 * 1024.0),
            cap / (1024 * 1024)
        );
    }

    let raw_name = path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("arquivo.bin");
    let file_name = sanitize_filename(raw_name);
    let (size_bytes, blake3_hex) = hash_file_streaming_with_limit(path, cap).await?;

    Ok(PreparedFile {
        path: path.to_path_buf(),
        file_name,
        size_bytes,
        blake3_hex,
    })
}

pub async fn write_file_stream_header(
    send: &mut SendStream,
    header: &FileStreamHeader,
) -> Result<()> {
    let payload = postcard::to_allocvec(header).context("falha ao serializar cabeçalho de arquivo")?;
    if payload.len() > MAX_STREAM_HEADER_BYTES {
        bail!("cabeçalho de arquivo excede limite");
    }
    let len = (payload.len() as u32).to_be_bytes();
    send.write_all(&len).await?;
    send.write_all(&payload).await?;
    Ok(())
}

pub async fn read_file_stream_header(recv: &mut RecvStream) -> Result<FileStreamHeader> {
    let mut len_buf = [0u8; 4];
    recv.read_exact(&mut len_buf)
        .await
        .map_err(|e| anyhow!("falha ao ler tamanho do cabeçalho de arquivo: {e}"))?;
    let len = u32::from_be_bytes(len_buf) as usize;
    if len == 0 || len > MAX_STREAM_HEADER_BYTES {
        bail!("tamanho de cabeçalho de arquivo inválido: {len}");
    }
    let mut payload = vec![0u8; len];
    recv.read_exact(&mut payload)
        .await
        .context("falha ao ler cabeçalho de arquivo")?;
    let header: FileStreamHeader =
        postcard::from_bytes(&payload).context("cabeçalho de arquivo inválido")?;
    if header.size_bytes > ABSOLUTE_MAX_FILE_SIZE_BYTES {
        bail!("tamanho de arquivo excede limite permitido");
    }
    Ok(header)
}

/// Streams a local file from disk in 64 KiB chunks over a dedicated QUIC stream,
/// optionally paced to `limit_mbps` (0 = unlimited).
pub async fn stream_file_to_quic(
    path: &Path,
    header: &FileStreamHeader,
    send: &mut SendStream,
    limit_mbps: u32,
) -> Result<()> {
    let mut file = tokio::fs::File::open(path)
        .await
        .with_context(|| format!("não foi possível abrir '{}'", path.display()))?;
    write_file_stream_header(send, header).await?;

    let mut buf = vec![0u8; FILE_CHUNK_BYTES];
    let mut sent: u64 = 0;
    let cap = header.size_bytes.min(ABSOLUTE_MAX_FILE_SIZE_BYTES);
    loop {
        let chunk_started = Instant::now();
        let n = file.read(&mut buf).await.context("falha ao ler disco")?;
        if n == 0 {
            break;
        }
        sent = sent.saturating_add(n as u64);
        if sent > cap {
            bail!("arquivo excedeu o tamanho máximo durante o envio");
        }
        send.write_all(&buf[..n])
            .await
            .context("falha ao enviar bloco de arquivo")?;
        pace_chunk(n, limit_mbps, chunk_started).await;
    }
    send.finish().context("falha ao finalizar stream de arquivo")?;
    let _ = tokio::time::timeout(Duration::from_secs(10), send.stopped()).await;
    Ok(())
}

/// Pipes a file stream from one peer to another through the Host in 64 KiB chunks (zero full-file RAM),
/// optionally paced to `limit_mbps` (0 = unlimited).
pub async fn relay_file_stream(
    header: &FileStreamHeader,
    recv: &mut RecvStream,
    send: &mut SendStream,
    limit_mbps: u32,
) -> Result<()> {
    write_file_stream_header(send, header).await?;
    let mut buf = vec![0u8; FILE_CHUNK_BYTES];
    let mut relayed: u64 = 0;
    let limit = header.size_bytes.min(ABSOLUTE_MAX_FILE_SIZE_BYTES);

    loop {
        let chunk_started = Instant::now();
        match recv.read(&mut buf).await? {
            None => break,
            Some(n) => {
                relayed = relayed.saturating_add(n as u64);
                if relayed > limit {
                    bail!("stream de arquivo excedeu tamanho declarado");
                }
                send.write_all(&buf[..n]).await?;
                pace_chunk(n, limit_mbps, chunk_started).await;
            }
        }
    }
    send.finish()?;
    let _ = tokio::time::timeout(Duration::from_secs(10), send.stopped()).await;
    Ok(())
}

/// Receives a file stream directly to disk in 64 KiB chunks, verifies its BLAKE3 digest,
/// and updates live progress in `RoomSnapshot.shared_files`.
pub async fn receive_file_from_quic(
    header: &FileStreamHeader,
    recv: &mut RecvStream,
    dest_dir: &Path,
    max_file_size_bytes: u64,
    snapshot: &SharedSnapshot,
) -> Result<PathBuf> {
    let cap = max_file_size_bytes.min(ABSOLUTE_MAX_FILE_SIZE_BYTES);
    if header.size_bytes > cap {
        let msg = format!(
            "arquivo excede limite configurado de {} MB",
            cap / (1024 * 1024)
        );
        snapshot
            .write()
            .await
            .set_file_status(header.file_id, FileTransferStatus::Failed(msg.clone()));
        bail!("{msg}");
    }
    tokio::fs::create_dir_all(dest_dir)
        .await
        .with_context(|| format!("falha ao criar pasta '{}'", dest_dir.display()))?;

    let final_path = collision_safe_path(dest_dir, &header.file_name);
    let mut part_os = final_path.as_os_str().to_os_string();
    part_os.push(".flamepart");
    let part_path = PathBuf::from(part_os);

    {
        let mut snap = snapshot.write().await;
        snap.set_file_status(
            header.file_id,
            FileTransferStatus::Downloading { received_bytes: 0 },
        );
    }

    let result = receive_to_part_file(header, recv, &part_path, cap, snapshot).await;
    match result {
        Ok(()) => {
            tokio::fs::rename(&part_path, &final_path)
                .await
                .context("falha ao finalizar arquivo baixado")?;
            let mut snap = snapshot.write().await;
            snap.set_file_status(
                header.file_id,
                FileTransferStatus::Completed {
                    saved_path: final_path.clone(),
                },
            );
            snap.push_log(format!(
                "Arquivo '{}' salvo em {}",
                sanitize_filename(&header.file_name),
                final_path.display()
            ));
            Ok(final_path)
        }
        Err(err) => {
            let _ = tokio::fs::remove_file(&part_path).await;
            let mut snap = snapshot.write().await;
            snap.set_file_status(
                header.file_id,
                FileTransferStatus::Failed(err.to_string()),
            );
            snap.push_log(format!(
                "Falha ao baixar '{}': {err}",
                sanitize_filename(&header.file_name)
            ));
            Err(err)
        }
    }
}

async fn receive_to_part_file(
    header: &FileStreamHeader,
    recv: &mut RecvStream,
    part_path: &Path,
    cap: u64,
    snapshot: &SharedSnapshot,
) -> Result<()> {
    let mut file = tokio::fs::File::create(part_path)
        .await
        .with_context(|| format!("falha ao criar '{}'", part_path.display()))?;

    let mut hasher = blake3::Hasher::new();
    let mut buf = vec![0u8; FILE_CHUNK_BYTES];
    let mut received: u64 = 0;
    let mut last_ui_update = Instant::now();

    loop {
        match recv
            .read(&mut buf)
            .await
            .context("falha ao receber bloco de arquivo")?
        {
            None => break,
            Some(n) => {
                received = received.saturating_add(n as u64);
                if received > header.size_bytes || received > cap {
                    bail!("arquivo recebido excede o tamanho esperado");
                }
                file.write_all(&buf[..n])
                    .await
                    .context("falha ao gravar arquivo no disco")?;
                hasher.update(&buf[..n]);

                if last_ui_update.elapsed() >= Duration::from_millis(50)
                    || received == header.size_bytes
                {
                    last_ui_update = Instant::now();
                    let mut snap = snapshot.write().await;
                    snap.set_file_status(
                        header.file_id,
                        FileTransferStatus::Downloading {
                            received_bytes: received,
                        },
                    );
                }
            }
        }
    }

    file.flush().await.context("falha ao sincronizar arquivo")?;
    drop(file);

    if received != header.size_bytes {
        bail!(
            "download incompleto ({received} de {} bytes)",
            header.size_bytes
        );
    }

    let actual_hex = hasher.finalize().to_hex().to_string();
    if actual_hex != header.blake3_hex {
        bail!("verificação BLAKE3 falhou (arquivo corrompido)");
    }

    Ok(())
}

/// Opens a native OS file picker without extra crate dependencies.
/// Call from a background thread when used inside a GUI event loop.
pub fn pick_file_to_share() -> Option<PathBuf> {
    #[cfg(target_os = "linux")]
    {
        let candidates: &[(&str, &[&str])] = &[
            ("zenity", &["--file-selection", "--title=Selecionar documento"]),
            ("kdialog", &["--getopenfilename"]),
            ("yad", &["--file", "--title=Selecionar documento"]),
        ];
        for (bin, args) in candidates {
            if let Ok(output) = Command::new(bin)
                .args(*args)
                .stderr(Stdio::null())
                .output()
            {
                if output.status.success() {
                    let s = String::from_utf8_lossy(&output.stdout).trim().to_string();
                    if !s.is_empty() {
                        return Some(PathBuf::from(s));
                    }
                }
            }
        }
        None
    }
    #[cfg(target_os = "windows")]
    {
        let script = "Add-Type -AssemblyName System.Windows.Forms; $f = New-Object System.Windows.Forms.OpenFileDialog; if ($f.ShowDialog() -eq 'OK') { Write-Output $f.FileName }";
        let output = Command::new("powershell")
            .args(["-NoProfile", "-Command", script])
            .stderr(Stdio::null())
            .output()
            .ok()?;
        if output.status.success() {
            let s = String::from_utf8_lossy(&output.stdout).trim().to_string();
            if !s.is_empty() {
                return Some(PathBuf::from(s));
            }
        }
        None
    }
    #[cfg(not(any(target_os = "linux", target_os = "windows")))]
    {
        let output = Command::new("osascript")
            .args(["-e", "POSIX path of (choose file)"])
            .stderr(Stdio::null())
            .output()
            .ok()?;
        if output.status.success() {
            let s = String::from_utf8_lossy(&output.stdout).trim().to_string();
            if !s.is_empty() {
                return Some(PathBuf::from(s));
            }
        }
        None
    }
}

/// Opens a native OS folder picker without extra crate dependencies.
/// Call from a background thread when used inside a GUI event loop.
pub fn pick_folder() -> Option<PathBuf> {
    #[cfg(target_os = "linux")]
    {
        let candidates: &[(&str, &[&str])] = &[
            (
                "zenity",
                &[
                    "--file-selection",
                    "--directory",
                    "--title=Selecionar pasta de downloads",
                ],
            ),
            ("kdialog", &["--getexistingdirectory"]),
            (
                "yad",
                &[
                    "--file",
                    "--directory",
                    "--title=Selecionar pasta de downloads",
                ],
            ),
        ];
        for (bin, args) in candidates {
            if let Ok(output) = Command::new(bin)
                .args(*args)
                .stderr(Stdio::null())
                .output()
            {
                if output.status.success() {
                    let s = String::from_utf8_lossy(&output.stdout).trim().to_string();
                    if !s.is_empty() {
                        return Some(PathBuf::from(s));
                    }
                }
            }
        }
        None
    }
    #[cfg(target_os = "windows")]
    {
        let script = "Add-Type -AssemblyName System.Windows.Forms; $f = New-Object System.Windows.Forms.FolderBrowserDialog; if ($f.ShowDialog() -eq 'OK') { Write-Output $f.SelectedPath }";
        let output = Command::new("powershell")
            .args(["-NoProfile", "-Command", script])
            .stderr(Stdio::null())
            .output()
            .ok()?;
        if output.status.success() {
            let s = String::from_utf8_lossy(&output.stdout).trim().to_string();
            if !s.is_empty() {
                return Some(PathBuf::from(s));
            }
        }
        None
    }
    #[cfg(not(any(target_os = "linux", target_os = "windows")))]
    {
        let output = Command::new("osascript")
            .args(["-e", "POSIX path of (choose folder)"])
            .stderr(Stdio::null())
            .output()
            .ok()?;
        if output.status.success() {
            let s = String::from_utf8_lossy(&output.stdout).trim().to_string();
            if !s.is_empty() {
                return Some(PathBuf::from(s));
            }
        }
        None
    }
}

/// Opens a folder (or the parent folder if `path` points to a file) in the OS file manager.
pub fn open_folder(path: &Path) -> bool {
    let target = if path.is_file() {
        path.parent().unwrap_or(path)
    } else {
        path
    };

    #[cfg(target_os = "windows")]
    let cmd = ("explorer", target.as_os_str());
    #[cfg(target_os = "linux")]
    let cmd = ("xdg-open", target.as_os_str());
    #[cfg(not(any(target_os = "linux", target_os = "windows")))]
    let cmd = ("open", target.as_os_str());

    Command::new(cmd.0)
        .arg(cmd.1)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitize_filename_blocks_traversal_and_special_chars() {
        assert_eq!(sanitize_filename("../../etc/passwd"), "passwd");
        assert_eq!(sanitize_filename(r"C:\Users\elias\..\..\evil.exe"), "evil.exe");
        assert_eq!(sanitize_filename(".."), "arquivo.bin");
        assert_eq!(sanitize_filename("...hidden.txt"), "hidden.txt");
        assert_eq!(sanitize_filename("relatorio:final?.pdf"), "relatorio_final_.pdf");
        assert_eq!(sanitize_filename("   \0\n  "), "arquivo.bin");
        assert_eq!(sanitize_filename("mapa_survival.zip"), "mapa_survival.zip");
    }

    #[test]
    fn bandwidth_pacing_calculation() {
        // Unlimited returns None.
        assert_eq!(
            compute_chunk_pacing_delay(FILE_CHUNK_BYTES, 0, Duration::ZERO),
            None
        );
        // 64 KiB at 1 MiB/s = 1/16 s = 62.5 ms.
        let delay = compute_chunk_pacing_delay(FILE_CHUNK_BYTES, 1, Duration::ZERO).unwrap();
        assert_eq!(delay, Duration::from_micros(62_500));

        // Already elapsed 20 ms -> remaining 42.5 ms.
        let partial =
            compute_chunk_pacing_delay(FILE_CHUNK_BYTES, 1, Duration::from_millis(20)).unwrap();
        assert_eq!(partial, Duration::from_micros(42_500));

        // Already exceeded target -> None.
        assert_eq!(
            compute_chunk_pacing_delay(FILE_CHUNK_BYTES, 1, Duration::from_millis(100)),
            None
        );

        // 64 KiB at 10 MiB/s = 6.25 ms.
        let fast = compute_chunk_pacing_delay(FILE_CHUNK_BYTES, 10, Duration::ZERO).unwrap();
        assert_eq!(fast, Duration::from_micros(6_250));
    }

    #[tokio::test]
    async fn hash_file_streaming_matches_blake3_across_multiple_chunks() {
        let dir = std::env::temp_dir().join(format!(
            "flame_files_test_hash_{}",
            rand::random::<u64>()
        ));
        tokio::fs::create_dir_all(&dir).await.unwrap();
        let file_path = dir.join("multi_chunk.bin");

        // 200 KiB (> 3x 64 KiB chunks)
        let data: Vec<u8> = (0..(200 * 1024)).map(|i| (i % 251) as u8).collect();
        tokio::fs::write(&file_path, &data).await.unwrap();

        let expected = blake3::hash(&data).to_hex().to_string();
        let (size, actual) = hash_file_streaming(&file_path).await.unwrap();
        assert_eq!(size, data.len() as u64);
        assert_eq!(actual, expected);

        let prepared = prepare_local_file(&file_path).await.unwrap();
        assert_eq!(prepared.file_name, "multi_chunk.bin");
        assert_eq!(prepared.size_bytes, data.len() as u64);
        assert_eq!(prepared.blake3_hex, expected);

        let _ = tokio::fs::remove_dir_all(&dir).await;
    }

    #[test]
    fn collision_safe_path_increments_suffix() {
        let dir = std::env::temp_dir().join(format!(
            "flame_files_test_collision_{}",
            rand::random::<u64>()
        ));
        std::fs::create_dir_all(&dir).unwrap();

        let p0 = collision_safe_path(&dir, "doc.pdf");
        assert_eq!(p0, dir.join("doc.pdf"));
        std::fs::write(&p0, b"first").unwrap();

        let p1 = collision_safe_path(&dir, "doc.pdf");
        assert_eq!(p1, dir.join("doc (1).pdf"));
        std::fs::write(&p1, b"second").unwrap();

        let p2 = collision_safe_path(&dir, "../evil/doc.pdf");
        assert_eq!(p2, dir.join("doc (2).pdf"));

        let _ = std::fs::remove_dir_all(&dir);
    }
}
