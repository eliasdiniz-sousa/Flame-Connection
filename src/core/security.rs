use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

const MAX_FAILED_AUTH: u32 = 5;
const LOCKOUT_DURATION: Duration = Duration::from_secs(60);
const RATE_WINDOW: Duration = Duration::from_secs(30);
const MAX_ATTEMPTS_PER_WINDOW: usize = 10;

/// Constant-time comparison for 32-byte cryptographic proofs/MACs.
#[inline]
pub fn ct_eq_32(a: &[u8; 32], b: &[u8; 32]) -> bool {
    let mut diff = 0u8;
    for i in 0..32 {
        diff |= a[i] ^ b[i];
    }
    diff == 0
}

/// Sanitizes custom player nicknames to prevent terminal/UI spoofing,
/// control characters, zero-width characters, and bidi overrides.
pub fn sanitize_nickname(raw: &str) -> String {
    let cleaned: String = raw
        .chars()
        .filter(|&c| {
            !c.is_control()
                && !matches!(
                    c,
                    '\u{200B}'..='\u{200F}'
                        | '\u{202A}'..='\u{202E}'
                        | '\u{2060}'..='\u{2069}'
                        | '\u{FEFF}'
                )
        })
        .collect();
    let trimmed = cleaned.trim();
    if trimmed.is_empty() {
        "Jogador".to_string()
    } else {
        trimmed.chars().take(24).collect()
    }
}

/// Short readable tag for an endpoint ID (e.g., first 8 chars).
pub fn short_id(endpoint_id: &str) -> String {
    endpoint_id.chars().take(8).collect()
}

/// Returns true when a handshake error is likely harmless background UDP/NAT noise
/// rather than an actionable authentication or protocol issue.
pub fn is_benign_handshake_noise(msg: &str) -> bool {
    let lower = msg.to_lowercase();
    lower.contains("falha no handshake quic")
        || lower.contains("timed out")
        || lower.contains("connection lost")
        || lower.contains("no matching alpn")
}

/// Host-side security guard: rate limiting, brute-force lockout, and session bans.
pub struct SecurityGuard {
    failed_auth: HashMap<String, (u32, Instant)>,
    attempts: HashMap<String, Vec<Instant>>,
    banned: HashSet<String>,
    pub blocked_attempts: u64,
}

impl Default for SecurityGuard {
    fn default() -> Self {
        Self::new()
    }
}

impl SecurityGuard {
    pub fn new() -> Self {
        Self {
            failed_auth: HashMap::new(),
            attempts: HashMap::new(),
            banned: HashSet::new(),
            blocked_attempts: 0,
        }
    }

    pub fn is_banned(&self, peer_id: &str) -> bool {
        self.banned.contains(peer_id)
    }

    pub fn ban_peer(&mut self, peer_id: String) {
        self.banned.insert(peer_id);
    }

    pub fn unban_peer(&mut self, peer_id: &str) {
        self.banned.remove(peer_id);
    }

    pub fn banned_count(&self) -> usize {
        self.banned.len()
    }

    /// Checks whether a peer is currently allowed to attempt authentication.
    pub fn check_allowed(&mut self, peer_id: &str) -> Result<(), String> {
        if self.banned.contains(peer_id) {
            self.blocked_attempts += 1;
            return Err("Você está banido desta rede.".to_string());
        }

        let now = Instant::now();
        if let Some((count, last)) = self.failed_auth.get(peer_id) {
            if *count >= MAX_FAILED_AUTH && now.duration_since(*last) < LOCKOUT_DURATION {
                self.blocked_attempts += 1;
                let left = LOCKOUT_DURATION
                    .saturating_sub(now.duration_since(*last))
                    .as_secs()
                    .max(1);
                return Err(format!(
                    "Muitas tentativas inválidas. Aguarde {left}s para tentar novamente."
                ));
            } else if now.duration_since(*last) >= LOCKOUT_DURATION {
                self.failed_auth.remove(peer_id);
            }
        }

        let entry = self.attempts.entry(peer_id.to_string()).or_default();
        entry.retain(|t| now.duration_since(*t) < RATE_WINDOW);
        if entry.len() >= MAX_ATTEMPTS_PER_WINDOW {
            self.blocked_attempts += 1;
            return Err("Muitas tentativas de conexão seguidas. Aguarde um pouco.".to_string());
        }
        entry.push(now);
        Ok(())
    }

    pub fn record_auth_failure(&mut self, peer_id: &str) {
        let now = Instant::now();
        let entry = self
            .failed_auth
            .entry(peer_id.to_string())
            .or_insert((0, now));
        if now.duration_since(entry.1) >= LOCKOUT_DURATION {
            *entry = (1, now);
        } else {
            entry.0 += 1;
            entry.1 = now;
        }
        self.blocked_attempts += 1;
    }

    pub fn record_auth_success(&mut self, peer_id: &str) {
        self.failed_auth.remove(peer_id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ct_eq_32_works() {
        let a = [7u8; 32];
        let b = [7u8; 32];
        let mut c = [7u8; 32];
        c[31] = 8;
        assert!(ct_eq_32(&a, &b));
        assert!(!ct_eq_32(&a, &c));
    }

    #[test]
    fn sanitize_nickname_strips_control_and_bidi() {
        assert_eq!(sanitize_nickname("  Elias\u{202E}\n\t "), "Elias");
        assert_eq!(sanitize_nickname("\u{200B}\u{FEFF}"), "Jogador");
        let long = "a".repeat(50);
        assert_eq!(sanitize_nickname(&long).chars().count(), 24);
    }

    #[test]
    fn brute_force_lockout_and_ban() {
        let mut guard = SecurityGuard::new();
        for _ in 0..MAX_FAILED_AUTH {
            assert!(guard.check_allowed("peer-a").is_ok());
            guard.record_auth_failure("peer-a");
        }
        assert!(guard.check_allowed("peer-a").is_err());

        guard.ban_peer("peer-b".to_string());
        assert!(guard.is_banned("peer-b"));
        assert!(guard.check_allowed("peer-b").is_err());
        guard.unban_peer("peer-b");
        assert!(!guard.is_banned("peer-b"));
    }

    #[test]
    fn rate_limit_blocks_spam() {
        let mut guard = SecurityGuard::new();
        for _ in 0..MAX_ATTEMPTS_PER_WINDOW {
            assert!(guard.check_allowed("spammer").is_ok());
        }
        assert!(guard.check_allowed("spammer").is_err());
    }
}
