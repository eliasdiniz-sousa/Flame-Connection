use std::collections::{HashMap, HashSet};
use std::fs;
use std::net::Ipv4Addr;
use std::path::{Path, PathBuf};

use chrono::Local;
use serde::{Deserialize, Serialize};

use crate::core::files::downloads_dir;
use crate::core::protocol::DEFAULT_MTU;

pub const MIN_MTU: u16 = 576;
pub const MAX_MTU: u16 = 1420;
pub const MIN_FILE_SIZE_MIB: u32 = 5;
pub const MAX_FILE_SIZE_MIB: u32 = 500;
pub const DEFAULT_FILE_SIZE_MIB: u32 = 100;

/// Returns the platform-appropriate config directory for Flame Connect.
pub fn config_dir() -> PathBuf {
    #[cfg(target_os = "windows")]
    {
        if let Some(appdata) = std::env::var_os("APPDATA") {
            return PathBuf::from(appdata).join("FlameConnect");
        }
        PathBuf::from(".").join("flame-connect-data")
    }
    #[cfg(not(target_os = "windows"))]
    {
        if let Some(xdg) = std::env::var_os("XDG_CONFIG_HOME") {
            return PathBuf::from(xdg).join("flame-connect");
        }
        if let Some(home) = std::env::var_os("HOME") {
            return PathBuf::from(home).join(".config").join("flame-connect");
        }
        PathBuf::from(".").join(".flame-connect")
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum ThemeMode {
    #[default]
    Dark,
    Light,
    Custom,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ThemeSettings {
    pub mode: ThemeMode,
    pub custom_base_dark: bool,
    pub accent_rgb: [u8; 3],
    pub bg_rgb: [u8; 3],
    pub surface_rgb: [u8; 3],
    pub custom_icon_color: bool,
    pub icon_rgb: [u8; 3],
    pub sidebar_always_expanded: bool,
}

impl Default for ThemeSettings {
    fn default() -> Self {
        Self {
            mode: ThemeMode::Dark,
            custom_base_dark: true,
            accent_rgb: [0xff, 0x42, 0x00],
            bg_rgb: [0x0c, 0x0c, 0x0f],
            surface_rgb: [0x17, 0x18, 0x1e],
            custom_icon_color: false,
            icon_rgb: [0xff, 0x42, 0x00],
            sidebar_always_expanded: false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct NetworkSettings {
    pub mtu: u16,
    pub enable_mc_lan_bridge: bool,
    /// Caps file transfer speed in MB/s (`0` = unlimited) so file transfers never lag games.
    pub file_bandwidth_limit_mbps: u32,
    pub max_file_size_mib: u32,
    pub custom_download_dir: Option<String>,
}

impl Default for NetworkSettings {
    fn default() -> Self {
        Self {
            mtu: DEFAULT_MTU,
            enable_mc_lan_bridge: true,
            file_bandwidth_limit_mbps: 0,
            max_file_size_mib: DEFAULT_FILE_SIZE_MIB,
            custom_download_dir: None,
        }
    }
}

impl NetworkSettings {
    pub fn clamped_mtu(&self) -> u16 {
        self.mtu.clamp(MIN_MTU, MAX_MTU)
    }

    pub fn clamped_max_file_size_mib(&self) -> u32 {
        self.max_file_size_mib
            .clamp(MIN_FILE_SIZE_MIB, MAX_FILE_SIZE_MIB)
    }

    pub fn max_file_size_bytes(&self) -> u64 {
        u64::from(self.clamped_max_file_size_mib()) * 1024 * 1024
    }

    pub fn custom_download_path(&self) -> Option<PathBuf> {
        self.custom_download_dir
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(PathBuf::from)
    }

    pub fn resolved_download_dir(&self) -> PathBuf {
        self.custom_download_path().unwrap_or_else(downloads_dir)
    }

    pub fn sanitize(&mut self) {
        self.mtu = self.clamped_mtu();
        self.max_file_size_mib = self.clamped_max_file_size_mib();
        if self
            .custom_download_dir
            .as_deref()
            .is_some_and(|s| s.trim().is_empty())
        {
            self.custom_download_dir = None;
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct UserProfile {
    pub display_name: String,
    pub last_room_name: String,
    pub last_custom_relay: String,
    pub theme: ThemeSettings,
    pub network: NetworkSettings,
}

impl Default for UserProfile {
    fn default() -> Self {
        let raw = whoami::username();
        let fallback = if raw.trim().is_empty() {
            "Jogador".to_string()
        } else {
            raw.trim().chars().take(20).collect()
        };
        Self {
            display_name: fallback,
            last_room_name: "Sala Flame".to_string(),
            last_custom_relay: String::new(),
            theme: ThemeSettings::default(),
            network: NetworkSettings::default(),
        }
    }
}

impl UserProfile {
    fn path() -> PathBuf {
        config_dir().join("profile.json")
    }

    pub fn load() -> Self {
        Self::load_from(&Self::path())
    }

    pub fn save(&self) {
        let _ = self.save_to(&Self::path());
    }

    pub fn load_from(path: &Path) -> Self {
        let mut prof: Self = fs::read_to_string(path)
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default();
        prof.network.sanitize();
        prof
    }

    pub fn save_to(&self, path: &Path) -> std::io::Result<()> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let json = serde_json::to_string_pretty(self).unwrap_or_default();
        fs::write(path, json)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct HostPeerRecord {
    pub endpoint_id: String,
    pub display_name: String,
    pub assigned_ip: Ipv4Addr,
    pub first_seen: String,
    pub last_seen: String,
    pub connections: u32,
}

/// Host-local registry stored strictly on the host PC (`host_registry.json`).
/// Tracks each friend's cryptographic EndpointId, custom display name,
/// and assigns sticky virtual IPs so they keep the same IP across sessions.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct HostRegistry {
    records: HashMap<String, HostPeerRecord>,
    #[serde(skip)]
    file_path: Option<PathBuf>,
}

impl HostRegistry {
    pub fn default_path() -> PathBuf {
        config_dir().join("host_registry.json")
    }

    pub fn load() -> Self {
        Self::load_from(Self::default_path())
    }

    pub fn load_from(path: PathBuf) -> Self {
        let mut reg: Self = fs::read_to_string(&path)
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default();
        reg.file_path = Some(path);
        reg
    }

    #[cfg(test)]
    pub fn in_memory() -> Self {
        Self {
            records: HashMap::new(),
            file_path: None,
        }
    }

    pub fn save(&self) {
        let Some(ref path) = self.file_path else {
            return;
        };
        if let Some(parent) = path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        if let Ok(json) = serde_json::to_string_pretty(self) {
            let _ = fs::write(path, json);
        }
    }

    /// Assigns a sticky virtual IP for `endpoint_id` (reusing its previous IP if free),
    /// updates its name/last_seen/connection counter, and persists to disk on the host.
    pub fn register_or_allocate(
        &mut self,
        endpoint_id: &str,
        display_name: &str,
        subnet_base: Ipv4Addr,
        active_ips: &HashSet<Ipv4Addr>,
    ) -> Option<Ipv4Addr> {
        let now = Local::now().format("%Y-%m-%d %H:%M:%S").to_string();
        let o = subnet_base.octets();

        let ip = if let Some(existing) = self.records.get(endpoint_id) {
            let prev = existing.assigned_ip;
            let po = prev.octets();
            if po[0] == o[0]
                && po[1] == o[1]
                && po[2] == o[2]
                && po[3] >= 2
                && po[3] <= 254
                && !active_ips.contains(&prev)
            {
                prev
            } else {
                self.find_free_ip(subnet_base, active_ips)?
            }
        } else {
            self.find_free_ip(subnet_base, active_ips)?
        };

        let entry = self
            .records
            .entry(endpoint_id.to_string())
            .or_insert_with(|| HostPeerRecord {
                endpoint_id: endpoint_id.to_string(),
                display_name: display_name.to_string(),
                assigned_ip: ip,
                first_seen: now.clone(),
                last_seen: now.clone(),
                connections: 0,
            });
        entry.display_name = display_name.to_string();
        entry.assigned_ip = ip;
        entry.last_seen = now;
        entry.connections += 1;

        self.save();
        Some(ip)
    }

    pub fn update_name(&mut self, endpoint_id: &str, new_name: &str) {
        if let Some(entry) = self.records.get_mut(endpoint_id) {
            entry.display_name = new_name.to_string();
            entry.last_seen = Local::now().format("%Y-%m-%d %H:%M:%S").to_string();
            self.save();
        }
    }

    pub fn list_records(&self) -> Vec<HostPeerRecord> {
        let mut items: Vec<HostPeerRecord> = self.records.values().cloned().collect();
        items.sort_by_key(|r| r.assigned_ip);
        items
    }

    fn find_free_ip(
        &self,
        subnet_base: Ipv4Addr,
        active_ips: &HashSet<Ipv4Addr>,
    ) -> Option<Ipv4Addr> {
        let o = subnet_base.octets();
        let reserved: HashSet<Ipv4Addr> = self.records.values().map(|r| r.assigned_ip).collect();
        // Prefer an IP not currently active AND not reserved by another known friend.
        for last in 2u8..=254u8 {
            let candidate = Ipv4Addr::new(o[0], o[1], o[2], last);
            if !active_ips.contains(&candidate) && !reserved.contains(&candidate) {
                return Some(candidate);
            }
        }
        // Fallback: reuse any non-active IP.
        for last in 2u8..=254u8 {
            let candidate = Ipv4Addr::new(o[0], o[1], o[2], last);
            if !active_ips.contains(&candidate) {
                return Some(candidate);
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sticky_ip_and_rename() {
        let mut reg = HostRegistry::in_memory();
        let base = Ipv4Addr::new(10, 77, 0, 0);
        let mut active = HashSet::new();

        let ip1 = reg
            .register_or_allocate("id-amigo-1", "Lucas", base, &active)
            .unwrap();
        assert_eq!(ip1, Ipv4Addr::new(10, 77, 0, 2));
        active.insert(ip1);

        let ip2 = reg
            .register_or_allocate("id-amigo-2", "Pedro", base, &active)
            .unwrap();
        assert_eq!(ip2, Ipv4Addr::new(10, 77, 0, 3));

        // Friend 1 disconnects and reconnects -> gets same sticky IP.
        active.remove(&ip1);
        let ip1_again = reg
            .register_or_allocate("id-amigo-1", "LucasGamer", base, &active)
            .unwrap();
        assert_eq!(ip1_again, ip1);

        let records = reg.list_records();
        assert_eq!(records.len(), 2);
        assert_eq!(records[0].display_name, "LucasGamer");
        assert_eq!(records[0].connections, 2);
    }

    #[test]
    fn profile_roundtrip() {
        let dir = std::env::temp_dir().join(format!(
            "flame-connect-profile-test-{}",
            rand::random::<u64>()
        ));
        let path = dir.join("profile.json");
        let prof = UserProfile {
            display_name: "Elias".to_string(),
            last_room_name: "Minecraft".to_string(),
            last_custom_relay: "https://relay.exemplo.com.".to_string(),
            theme: ThemeSettings {
                mode: ThemeMode::Custom,
                custom_base_dark: false,
                accent_rgb: [0x10, 0x80, 0xff],
                bg_rgb: [0xf5, 0xf5, 0xf7],
                surface_rgb: [0xff, 0xff, 0xff],
                custom_icon_color: true,
                icon_rgb: [0x10, 0x80, 0xff],
                sidebar_always_expanded: true,
            },
            network: NetworkSettings {
                mtu: 1280,
                enable_mc_lan_bridge: false,
                file_bandwidth_limit_mbps: 15,
                max_file_size_mib: 250,
                custom_download_dir: Some("/tmp/flame-dl".to_string()),
            },
        };
        prof.save_to(&path).unwrap();
        let loaded = UserProfile::load_from(&path);
        assert_eq!(loaded.display_name, "Elias");
        assert_eq!(loaded.last_room_name, "Minecraft");
        assert_eq!(loaded.theme, prof.theme);
        assert_eq!(loaded.network, prof.network);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn legacy_profile_json_loads_with_defaults_and_clamps() {
        let dir = std::env::temp_dir().join(format!(
            "flame-connect-legacy-profile-{}",
            rand::random::<u64>()
        ));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("profile.json");

        // Legacy v0.2.0 profile without `theme` or `network` fields.
        let legacy_json = r#"{
            "display_name": "Antigo",
            "last_room_name": "Survival",
            "last_custom_relay": ""
        }"#;
        fs::write(&path, legacy_json).unwrap();

        let loaded = UserProfile::load_from(&path);
        assert_eq!(loaded.display_name, "Antigo");
        assert_eq!(loaded.last_room_name, "Survival");
        assert_eq!(loaded.theme, ThemeSettings::default());
        assert_eq!(loaded.network, NetworkSettings::default());

        // Out-of-bounds values get clamped cleanly.
        let extreme_json = r#"{
            "display_name": "Extremo",
            "network": {
                "mtu": 9999,
                "max_file_size_mib": 1,
                "custom_download_dir": "   "
            }
        }"#;
        fs::write(&path, extreme_json).unwrap();
        let clamped = UserProfile::load_from(&path);
        assert_eq!(clamped.network.mtu, MAX_MTU);
        assert_eq!(clamped.network.max_file_size_mib, MIN_FILE_SIZE_MIB);
        assert_eq!(clamped.network.custom_download_dir, None);

        let _ = fs::remove_dir_all(&dir);
    }
}
