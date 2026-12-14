use crate::models::PersistedState;
use anyhow::{Context, Result};
use directories::ProjectDirs;
use std::fs;
use std::path::{Path, PathBuf};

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
                        let _ = fs::write(&target, raw);
                        #[cfg(unix)]
                        {
                            use std::os::unix::fs::PermissionsExt;
                            let _ = fs::set_permissions(&target, fs::Permissions::from_mode(0o600));
                        }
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

    pub fn save(&self, state: &PersistedState) -> Result<()> {
        if let Some(parent) = self.path.parent() {
            fs::create_dir_all(parent)?;
        }
        let serialized = serde_json::to_string_pretty(state)?;
        let tmp_path = self.path.with_extension("json.tmp");
        fs::write(&tmp_path, serialized)
            .with_context(|| format!("Failed to write {}", tmp_path.display()))?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&tmp_path, fs::Permissions::from_mode(0o600))?;
        }
        fs::rename(&tmp_path, &self.path)
            .with_context(|| format!("Failed to commit {}", self.path.display()))?;
        Ok(())
    }
}
