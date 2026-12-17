//! Portable application paths: `data/` next to the executable when writable,
//! otherwise the per-user app-data directory.

use crate::game::{detect_game, GameProbeOptions};
use crate::settings::AppSettings;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone)]
pub struct AppPaths {
    pub root: PathBuf,
    pub data_dir: PathBuf,
    pub cache_dir: PathBuf,
    pub thumbs_dir: PathBuf,
    pub library_db: PathBuf,
    pub settings_file: PathBuf,
    pub logs_dir: PathBuf,
}

impl AppPaths {
    pub fn at(root: impl Into<PathBuf>) -> Self {
        let root = root.into();
        let data_dir = root.join("data");
        let cache_dir = root.join("cache");
        let thumbs_dir = cache_dir.join("thumbs");
        let library_db = data_dir.join("library.db");
        let settings_file = root.join("settings.json");
        let logs_dir = root.join("logs");
        AppPaths {
            root,
            data_dir,
            cache_dir,
            thumbs_dir,
            library_db,
            settings_file,
            logs_dir,
        }
    }

    /// Resolve default locations. `SIMS4CM_HOME` overrides the root.
    pub fn resolve() -> Self {
        if let Some(home) = std::env::var_os("SIMS4CM_HOME") {
            return Self::at(PathBuf::from(home));
        }
        if let Ok(exe) = std::env::current_exe() {
            if let Some(dir) = exe.parent() {
                let root = dir.to_path_buf();
                if is_writable_dir(&root) {
                    let portable = root.join("data");
                    if portable.is_dir() || std::fs::create_dir_all(&portable).is_ok() {
                        return Self::at(root);
                    }
                }
            }
        }
        let base = if cfg!(windows) {
            std::env::var_os("APPDATA")
                .map(PathBuf::from)
                .unwrap_or_else(|| PathBuf::from("."))
                .join("Sims4ContentManager")
        } else {
            std::env::var_os("XDG_DATA_HOME")
                .map(PathBuf::from)
                .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/share")))
                .unwrap_or_else(|| PathBuf::from("."))
                .join("sims4-content-manager")
        };
        Self::at(base)
    }

    pub fn ensure_dirs(&self) -> std::io::Result<()> {
        std::fs::create_dir_all(&self.data_dir)?;
        std::fs::create_dir_all(&self.thumbs_dir)?;
        std::fs::create_dir_all(&self.logs_dir)?;
        Ok(())
    }

    pub fn endpoints(&self) -> crate::endpoints::Endpoints {
        crate::endpoints::Endpoints::load(&self.data_dir)
    }
}

fn is_writable_dir(p: &Path) -> bool {
    let probe = p.join(format!(".sims4cm-probe-{}", std::process::id()));
    match std::fs::write(&probe, b"x") {
        Ok(_) => {
            let _ = std::fs::remove_file(&probe);
            true
        }
        Err(_) => false,
    }
}

/// Determine the Mods folder: settings override > `SIMS4_MODS_DIR` >
/// `<docs folder>/Mods` (derived from the Tray folder or Windows profile).
pub fn detect_mods_dir(settings: &AppSettings, tray: Option<&Path>) -> Option<PathBuf> {
    if let Some(p) = &settings.mods_dir {
        return Some(p.clone());
    }
    if let Some(p) = std::env::var_os("SIMS4_MODS_DIR") {
        return Some(PathBuf::from(p));
    }
    if let Some(t) = tray {
        if let Some(parent) = t.parent() {
            return Some(parent.join("Mods"));
        }
    }
    detect_tray_dir(settings).and_then(|t| t.parent().map(|p| p.join("Mods")))
}

/// Determine the game docs folder (`.../The Sims 4`) from the Tray path.
pub fn docs_dir_from_tray(tray: Option<&Path>) -> Option<PathBuf> {
    tray.and_then(|t| t.parent().map(|p| p.to_path_buf()))
}

/// Determine the Tray folder: settings override > `SIMS4_TRAY_DIR` > game docs.
pub fn detect_tray_dir(settings: &AppSettings) -> Option<PathBuf> {
    if let Some(p) = &settings.tray_dir {
        return Some(p.clone());
    }
    if let Some(p) = std::env::var_os("SIMS4_TRAY_DIR") {
        return Some(PathBuf::from(p));
    }
    let game = detect_game(&GameProbeOptions {
        install_dir: settings.game_dir.clone(),
        version: settings.game_version_manual.clone(),
        env: None,
    });
    if let Some(docs) = game.docs_dir {
        return Some(docs.join("Tray"));
    }
    // Derive from the docs parent when docs_dir was not set because the folder
    // does not exist yet.
    if cfg!(windows) {
        if let Some(profile) = std::env::var_os("USERPROFILE") {
            return Some(PathBuf::from(profile).join("Documents/Electronic Arts/The Sims 4/Tray"));
        }
    }
    None
}
