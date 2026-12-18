//! Persistent user settings (`settings.json`), written atomically.

use crate::paths::normalize_path;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AppSettings {
    /// Override for the Tray folder (usually Documents/Electronic Arts/The Sims 4/Tray).
    pub tray_dir: Option<PathBuf>,
    /// Override for the game install directory.
    pub game_dir: Option<PathBuf>,
    /// Override for the Mods folder (usually Documents/Electronic Arts/The Sims 4/Mods).
    pub mods_dir: Option<PathBuf>,
    /// Manual game version override (wins over auto-detection).
    pub game_version_manual: Option<String>,
    pub locale: String,
    /// Send deleted tray files to the recycle bin instead of deleting them.
    pub delete_to_trash: bool,
    /// Unix seconds of the last successful update check.
    pub last_update_check: Option<i64>,
    /// Version the user chose to skip ("don't notify again for this version").
    pub skipped_update_version: Option<String>,
}

impl Default for AppSettings {
    fn default() -> Self {
        AppSettings {
            tray_dir: None,
            game_dir: None,
            mods_dir: None,
            game_version_manual: None,
            locale: "de".into(),
            delete_to_trash: true,
            last_update_check: None,
            skipped_update_version: None,
        }
    }
}

impl AppSettings {
    pub fn load(path: &Path) -> Self {
        let mut s: AppSettings = std::fs::read_to_string(path)
            .ok()
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or_default();
        s.tray_dir = s.tray_dir.map(normalize_path);
        s.game_dir = s.game_dir.map(normalize_path);
        s.mods_dir = s.mods_dir.map(normalize_path);
        s
    }

    pub fn load_or_default(path: &Path) -> Self {
        Self::load(path)
    }

    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let mut normalized = self.clone();
        normalized.tray_dir = normalized.tray_dir.map(normalize_path);
        normalized.game_dir = normalized.game_dir.map(normalize_path);
        normalized.mods_dir = normalized.mods_dir.map(normalize_path);
        let json = serde_json::to_string_pretty(&normalized).unwrap_or_else(|_| "{}".into());
        let tmp = path.with_extension(format!("json.tmp-{}", std::process::id()));
        std::fs::write(&tmp, json)?;
        match std::fs::rename(&tmp, path) {
            Ok(()) => Ok(()),
            Err(e) => {
                // Windows: rename over existing may fail on some setups.
                let _ = std::fs::remove_file(path);
                match std::fs::rename(&tmp, path) {
                    Ok(()) => Ok(()),
                    Err(e2) => {
                        let _ = std::fs::remove_file(&tmp);
                        Err(e2)
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn save_load_roundtrip() {
        let dir = std::env::temp_dir().join(format!("sims4cm-settings-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let file = dir.join("settings.json");
        let mut s = AppSettings::default();
        s.tray_dir = Some(normalize_path(PathBuf::from("Z:/Tray")));
        s.delete_to_trash = false;
        s.save(&file).unwrap();
        let loaded = AppSettings::load(&file);
        assert_eq!(loaded.tray_dir, s.tray_dir);
        assert!(!loaded.delete_to_trash);
        assert_eq!(loaded.locale, "de");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn corrupt_settings_fall_back_to_default() {
        let dir = std::env::temp_dir().join(format!("sims4cm-settings2-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("settings.json");
        std::fs::write(&file, "{broken").unwrap();
        let s = AppSettings::load(&file);
        assert_eq!(s.locale, "de");
        assert!(s.delete_to_trash);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
