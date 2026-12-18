use crate::models::PersistedState;
use anyhow::{Context, Result};
use directories::ProjectDirs;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

/// Manages persistent app state and credentials at `$XDG_CONFIG_HOME/relay/state.json`
/// (macOS: `~/Library/Application Support/dev.relayvpn.relay/state.json`,
/// Windows: `%APPDATA%\relayvpn\relay\config\state.json`) with strict `0600` Unix permissions,
/// atomic file replacement, and automatic one-time migration from legacy `multivpn/state.json`.
pub struct StateStore {
    path: PathBuf,
}

impl StateStore {
    pub fn default_location() -> Result<Self> {
        let dirs = ProjectDirs::from("dev", "relayvpn", "relay")
            .context("Could not determine user config directory")?;
        let config_dir = dirs.config_dir();
        fs::create_dir_all(config_dir)
            .with_context(|| format!("Failed to create config dir {}", config_dir.display()))?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(config_dir, fs::Permissions::from_mode(0o700));
        }

        let target = config_dir.join("state.json");

        // Seamlessly migrate existing MultiVPN accounts & settings on first run as Relay
        if !target.exists() {
            if let Some(legacy_dirs) = ProjectDirs::from("io", "multivpn", "multivpn") {
                let legacy_state = legacy_dirs.config_dir().join("state.json");
                if legacy_state.exists() {
                    if let Ok(raw) = fs::read(&legacy_state) {
                        let _ = write_private_atomic(&target, &raw);
                    }
                }
            }
        }

        Ok(Self { path: target })
    }

    pub fn at_path(path: PathBuf) -> Self {
        Self { path }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn load(&self) -> Result<PersistedState> {
        if !self.path.exists() {
            return Ok(PersistedState::default());
        }
        let raw = fs::read_to_string(&self.path)
            .with_context(|| format!("Failed to read {}", self.path.display()))?;
        let mut state: PersistedState = serde_json::from_str(&raw)
            .with_context(|| format!("Failed to parse {}", self.path.display()))?;
        state.migrate_legacy();
        Ok(state)
    }

    /// Preserves an unreadable/corrupt state file beside `state.json` so a subsequent
    /// save with default state cannot silently wipe saved accounts.
    pub fn backup_corrupt(&self) -> Option<PathBuf> {
        let raw = fs::read(&self.path).ok()?;
        let backup = self.path.with_extension("json.corrupt");
        write_private_atomic(&backup, &raw).ok()?;
        Some(backup)
    }

    pub fn save(&self, state: &PersistedState) -> Result<()> {
        if let Some(parent) = self.path.parent() {
            fs::create_dir_all(parent)?;
        }
        let serialized = serde_json::to_string_pretty(state)?;
        write_private_atomic(&self.path, serialized.as_bytes())
    }
}

/// Writes `bytes` to a sibling temporary file created directly with `0600` Unix permissions
/// (avoiding any window where credentials exist with default umask), syncs it, and atomically
/// renames it into `target`.
fn write_private_atomic(target: &Path, bytes: &[u8]) -> Result<()> {
    static TMP_SEQ: AtomicU64 = AtomicU64::new(0);
    let pid = std::process::id();
    let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let tmp_name = format!(
        ".{}.{pid}.{seq}.tmp",
        target
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("state.json")
    );
    let tmp_path = target
        .parent()
        .map_or_else(|| PathBuf::from(&tmp_name), |p| p.join(&tmp_name));

    let mut opts = OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }

    let write_res = (|| -> Result<()> {
        let mut file = opts
            .open(&tmp_path)
            .with_context(|| format!("Failed to create {}", tmp_path.display()))?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            file.set_permissions(fs::Permissions::from_mode(0o600))?;
        }
        file.write_all(bytes)
            .with_context(|| format!("Failed to write {}", tmp_path.display()))?;
        file.sync_all()
            .with_context(|| format!("Failed to sync {}", tmp_path.display()))?;
        Ok(())
    })();

    if let Err(err) = write_res {
        let _ = fs::remove_file(&tmp_path);
        return Err(err);
    }

    fs::rename(&tmp_path, target).with_context(|| {
        let _ = fs::remove_file(&tmp_path);
        format!("Failed to commit {}", target.display())
    })?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn save_load_and_backup_corrupt_roundtrip() {
        let dir = std::env::temp_dir().join(format!("relay-store-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let path = dir.join("state.json");
        let store = StateStore::at_path(path.clone());

        let state = PersistedState {
            selected_relay_id: Some("mullvad:se-got-wg-001".to_string()),
            ..Default::default()
        };
        store.save(&state).expect("save state");

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(&path).expect("metadata").permissions().mode() & 0o777;
            assert_eq!(mode, 0o600);
        }

        let loaded = store.load().expect("load state");
        assert_eq!(loaded.selected_relay_id.as_deref(), Some("mullvad:se-got-wg-001"));

        // Corrupt the file and verify backup_corrupt preserves it
        fs::write(&path, "{not valid json").expect("write corrupt");
        assert!(store.load().is_err());
        let backup = store.backup_corrupt().expect("backup corrupt");
        assert_eq!(fs::read_to_string(&backup).expect("read backup"), "{not valid json");

        let _ = fs::remove_dir_all(&dir);
    }
}
