//! Detection of the installed The Sims 4 game: install path, pack folders and
//! installed game version. All probes are best-effort; callers must handle
//! "unknown" gracefully.

use crate::pe::pe_file_version;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::process::Command;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GameVersion {
    pub raw: String,
    pub parts: [u32; 4],
}

impl GameVersion {
    pub fn parse(s: &str) -> Option<Self> {
        let t = s.trim().trim_start_matches('v');
        let cutoff = t
            .find(|c: char| !(c.is_ascii_digit() || c == '.'))
            .unwrap_or(t.len());
        let candidate = t[..cutoff].trim_end_matches('.');
        let nums: Vec<&str> = candidate.split('.').collect();
        if nums.is_empty() || nums.iter().any(|n| n.is_empty()) {
            return None;
        }
        let mut parts = [0u32; 4];
        for (i, n) in nums.iter().take(4).enumerate() {
            parts[i] = n.parse().ok()?;
        }
        // Reject nonsense like "1.2" being treated as a patch level? Accept,
        // callers compare three-part core versions.
        Some(GameVersion {
            raw: parts
                .iter()
                .map(|p| p.to_string())
                .collect::<Vec<_>>()
                .join("."),
            parts,
        })
    }

    /// Compare on the first three components (x.y.z); the 4th differs between
    /// platforms/builds and is not meaningful for compatibility.
    pub fn core_ord(&self) -> (u32, u32, u32) {
        (self.parts[0], self.parts[1], self.parts[2])
    }

    pub fn is_older_than(&self, other: &GameVersion) -> bool {
        self.core_ord() < other.core_ord()
    }

    pub fn display(&self) -> String {
        self.raw.clone()
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct GameInfo {
    pub install_dir: Option<PathBuf>,
    pub install_source: Option<String>,
    pub version: Option<GameVersion>,
    pub version_source: Option<String>,
    pub packs: Vec<String>,
    pub docs_dir: Option<PathBuf>,
}

#[derive(Debug, Clone, Default)]
pub struct GameProbeOptions {
    /// Manual override from settings: game install dir.
    pub install_dir: Option<PathBuf>,
    /// Manual override from settings: version string.
    pub version: Option<String>,
    /// Override for tests / non-standard setups.
    pub env: Option<GameEnv>,
}

/// Injectable environment for tests.
#[derive(Debug, Clone, Default)]
pub struct GameEnv {
    pub sims4_game_dir: Option<PathBuf>,
    pub sims4_documents: Option<PathBuf>,
    pub userprofile: Option<PathBuf>,
    /// Registry values: (key, value) -> data.
    pub registry: Vec<(String, String, String)>,
    pub known_roots: Vec<PathBuf>,
    pub is_windows: bool,
}

pub fn detect_game(opts: &GameProbeOptions) -> GameInfo {
    let mut info = GameInfo::default();
    let env = opts.env.clone().unwrap_or_else(GameEnv::from_system);

    // 1. Install directory.
    let candidates = install_candidates(opts, &env);
    for (path, source) in candidates {
        if looks_like_game_dir(&path) {
            info.install_dir = Some(path);
            info.install_source = Some(source);
            break;
        }
    }

    // 2. User documents folder (GameVersion.txt lives there).
    if let Some(docs) = find_docs_dir(&env) {
        let version_file = docs.join("GameVersion.txt");
        if version_file.is_file() {
            info.docs_dir = Some(docs.clone());
        }
    }

    // 3. Version: manual override > GameVersion.txt > exe file version.
    if let Some(v) = &opts.version {
        if let Some(parsed) = GameVersion::parse(v) {
            info.version = Some(parsed);
            info.version_source = Some("Einstellungen (manuell)".into());
        }
    }
    if info.version.is_none() {
        if let Some(docs) = &info.docs_dir {
            if let Ok(text) = std::fs::read_to_string(docs.join("GameVersion.txt")) {
                if let Some(parsed) = text.lines().find_map(GameVersion::parse) {
                    info.version = Some(parsed);
                    info.version_source = Some("GameVersion.txt (Dokumente-Ordner)".into());
                }
            }
        }
    }
    if info.version.is_none() {
        if let Some(dir) = &info.install_dir {
            for exe in ["Game/Bin/TS4_x64.exe", "Game/Bin/TS4.exe"] {
                let p = dir.join(exe);
                if let Ok(bytes) = std::fs::read(&p) {
                    if let Some(v) = pe_file_version(&bytes) {
                        let raw = v
                            .iter()
                            .map(|n| n.to_string())
                            .collect::<Vec<_>>()
                            .join(".");
                        if let Some(parsed) = GameVersion::parse(&raw) {
                            info.version = Some(parsed);
                            info.version_source =
                                Some(format!("Dateiversion von {}", p.display()));
                            break;
                        }
                    }
                }
            }
        }
    }

    // 4. Installed packs (folders under Game/Bin/Packs).
    if let Some(dir) = &info.install_dir {
        info.packs = scan_packs(dir);
    }
    info
}

fn looks_like_game_dir(p: &Path) -> bool {
    p.join("Game/Bin/TS4_x64.exe").is_file()
        || p.join("Game/Bin/TS4.exe").is_file()
        || p.join("Game/Bin/Packs").is_dir()
}

pub fn scan_packs(game_dir: &Path) -> Vec<String> {
    let mut out = Vec::new();
    let packs_dir = game_dir.join("Game/Bin/Packs");
    let Ok(rd) = std::fs::read_dir(&packs_dir) else {
        return out;
    };
    for entry in rd.flatten() {
        if !entry.path().is_dir() {
            continue;
        }
        let name = entry.file_name().to_string_lossy().to_uppercase();
        if is_pack_code(&name) {
            // Ignore stub folders without payload (some Installationen leave empty dirs).
            let has_payload = std::fs::read_dir(entry.path())
                .map(|mut it| it.next().is_some())
                .unwrap_or(false);
            if has_payload {
                out.push(name);
            }
        }
    }
    out.sort();
    out.dedup();
    out
}

pub fn is_pack_code(s: &str) -> bool {
    let b = s.as_bytes();
    if b.len() < 3 {
        return false;
    }
    let prefix = &s[..2];
    matches!(prefix, "EP" | "GP" | "SP" | "FP")
        && b[2..].iter().all(|c| c.is_ascii_digit())
        && b.len() >= 3
}

fn install_candidates(opts: &GameProbeOptions, env: &GameEnv) -> Vec<(PathBuf, String)> {
    let mut c: Vec<(PathBuf, String)> = Vec::new();
    if let Some(p) = &opts.install_dir {
        c.push((p.clone(), "Einstellungen (manuell)".into()));
    }
    if let Some(p) = &env.sims4_game_dir {
        c.push((p.clone(), "Umgebungsvariable SIMS4_GAME_DIR".into()));
    }
    if env.is_windows {
        for (key, value) in [
            (r"HKLM\SOFTWARE\WOW6432Node\Maxis\The Sims 4", "Install Dir"),
            (r"HKLM\SOFTWARE\Maxis\The Sims 4", "Install Dir"),
            (r"HKLM\SOFTWARE\WOW6432Node\EA Games\The Sims 4", "Install Dir"),
            (r"HKLM\SOFTWARE\EA Games\The Sims 4", "Install Dir"),
            (r"HKCU\Software\Maxis\The Sims 4", "Install Dir"),
        ] {
            if let Some(v) = reg_query(env, key, value) {
                c.push((PathBuf::from(v), format!("Registry {key}")));
            }
        }
        // Steam library folders.
        if let Some(steam) = reg_query(env, r"HKCU\Software\Valve\Steam", "SteamPath") {
            let steam = PathBuf::from(steam.replace('/', "\\"));
            for lib in steam_libraries(&steam) {
                if let Some(vdf) = read_acf(&lib, 1222670) {
                    if let Some(dir) = vdf
                        .lines()
                        .find_map(|l| l.split('"').nth(3).map(|s| s.to_string()))
                    {
                        let p = lib.join("steamapps/common").join(dir);
                        c.push((p, "Steam-Bibliothek".into()));
                    }
                }
            }
        }
        for root in &env.known_roots {
            for rel in [
                "Program Files (x86)/Origin Games/The Sims 4",
                "Program Files (x86)/EA Games/The Sims 4",
                "Program Files/EA Games/The Sims 4",
                "Program Files (x86)/Steam/steamapps/common/The Sims 4",
                "Program Files/Steam/steamapps/common/The Sims 4",
                "Games/The Sims 4",
                "Origin Games/The Sims 4",
                "EA Games/The Sims 4",
            ] {
                c.push((root.join(rel), "Standardpfad".into()));
            }
        }
    }
    c
}

fn find_docs_dir(env: &GameEnv) -> Option<PathBuf> {
    if let Some(d) = &env.sims4_documents {
        return Some(d.clone());
    }
    if !env.is_windows {
        return None;
    }
    let personal = reg_query(
        env,
        r"HKCU\Software\Microsoft\Windows\CurrentVersion\Explorer\User Shell Folders",
        "Personal",
    );
    if let Some(p) = personal {
        let p = PathBuf::from(p);
        let sims = p.join("Electronic Arts/The Sims 4");
        if sims.is_dir() || p.is_dir() {
            return Some(sims);
        }
    }
    if let Some(profile) = &env.userprofile {
        for rel in [
            "Documents/Electronic Arts/The Sims 4",
            "OneDrive/Documents/Electronic Arts/The Sims 4",
            "OneDrive/Dokumente/Electronic Arts/The Sims 4",
        ] {
            let p = profile.join(rel);
            if p.is_dir() {
                return Some(p);
            }
        }
        // Standard location even when not yet created.
        return Some(profile.join("Documents/Electronic Arts/The Sims 4"));
    }
    None
}

fn steam_libraries(steam: &Path) -> Vec<PathBuf> {
    let mut out = vec![steam.to_path_buf()];
    for vdf in [
        steam.join("steamapps/libraryfolders.vdf"),
        steam.join("config/libraryfolders.vdf"),
    ] {
        if let Ok(text) = std::fs::read_to_string(&vdf) {
            for line in text.lines() {
                let t = line.trim();
                if let Some(cap) = t.strip_prefix("\"path\"") {
                    if let Some(v) = cap.split('"').nth(1) {
                        out.push(PathBuf::from(v.replace("\\\\", "\\")));
                    }
                }
            }
        }
    }
    out.sort();
    out.dedup();
    out
}

fn read_acf(lib: &Path, app_id: u32) -> Option<String> {
    std::fs::read_to_string(
        lib.join("steamapps")
            .join(format!("appmanifest_{app_id}.acf")),
    )
    .ok()
}

fn reg_query(env: &GameEnv, key: &str, value: &str) -> Option<String> {
    if let Some((_, _, data)) = env
        .registry
        .iter()
        .find(|(k, v, _)| k.eq_ignore_ascii_case(key) && v.eq_ignore_ascii_case(value))
    {
        return Some(data.clone());
    }
    if !env.is_windows || env.registry.is_empty() {
        // Live registry read.
        let out = Command::new("reg")
            .args(["query", key, "/v", value])
            .output()
            .ok()?;
        if !out.status.success() {
            return None;
        }
        let text = String::from_utf8_lossy(&out.stdout);
        for line in text.lines() {
            let trimmed = line.trim();
            if trimmed.to_lowercase().starts_with(&value.to_lowercase()) {
                let mut it = trimmed.split_whitespace();
                let _name = it.next()?;
                let _ty = it.next()?;
                let data = it.collect::<Vec<_>>().join(" ");
                if !data.is_empty() {
                    return Some(data);
                }
            }
        }
    }
    None
}

impl GameEnv {
    pub fn from_system() -> Self {
        GameEnv {
            sims4_game_dir: std::env::var_os("SIMS4_GAME_DIR").map(PathBuf::from),
            sims4_documents: std::env::var_os("SIMS4_DOCUMENTS").map(PathBuf::from),
            userprofile: std::env::var_os("USERPROFILE")
                .or_else(|| std::env::var_os("HOME"))
                .map(PathBuf::from),
            registry: Vec::new(),
            known_roots: {
                let mut roots = Vec::new();
                for envk in ["ProgramFiles", "ProgramFiles(x86)", "SystemDrive"] {
                    if let Some(v) = std::env::var_os(envk) {
                        let p = PathBuf::from(v);
                        if envk == "SystemDrive" {
                            roots.push(p.join("/"));
                        } else {
                            roots.push(p);
                        }
                    }
                }
                roots
            },
            is_windows: cfg!(windows),
        }
    }
}

/// All known packs for a given game version table are described in
/// `compat::PackTable`.
pub fn pack_dir(game_dir: &Path, code: &str) -> PathBuf {
    game_dir.join("Game/Bin/Packs").join(code)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_versions() {
        let v = GameVersion::parse("1.108.349.1020").unwrap();
        assert_eq!(v.parts, [1, 108, 349, 1020]);
        assert!(GameVersion::parse("1.112.519.1020").unwrap().core_ord() > v.core_ord());
        assert!(GameVersion::parse("  v1.103.271.1020\r").is_some());
        assert!(GameVersion::parse("").is_none());
        assert!(GameVersion::parse("abc").is_none());
        assert!(
            !GameVersion::parse("1.108.349.1020")
                .unwrap()
                .is_older_than(&GameVersion::parse("1.108.349.1020").unwrap())
        );
        assert!(
            GameVersion::parse("1.107.219.1020")
                .unwrap()
                .is_older_than(&GameVersion::parse("1.108.349.1020").unwrap())
        );
    }

    #[test]
    fn detect_from_docs_and_packs() {
        let tmp = std::env::temp_dir().join(format!(
            "sims4cm-game-test-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&tmp);
        let game = tmp.join("game");
        let docs = tmp.join("docs");
        std::fs::create_dir_all(game.join("Game/Bin/TS4_x64.exe").parent().unwrap()).unwrap();
        std::fs::write(game.join("Game/Bin/TS4_x64.exe"), b"MZ").unwrap();
        std::fs::create_dir_all(game.join("Game/Bin/Packs/EP01/Delta")).unwrap();
        std::fs::create_dir_all(game.join("Game/Bin/Packs/GP10/Delta")).unwrap();
        std::fs::create_dir_all(game.join("Game/Bin/Packs/EP99")).unwrap(); // empty stub
        std::fs::create_dir_all(&docs).unwrap();
        std::fs::write(docs.join("GameVersion.txt"), "1.108.349.1020\n").unwrap();

        let env = GameEnv {
            sims4_game_dir: Some(game.clone()),
            sims4_documents: Some(docs.clone()),
            is_windows: true,
            ..Default::default()
        };
        let info = detect_game(&GameProbeOptions {
            env: Some(env),
            ..Default::default()
        });
        assert_eq!(info.install_dir.as_deref(), Some(game.as_path()));
        assert_eq!(info.packs, vec!["EP01".to_string(), "GP10".to_string()]);
        assert_eq!(info.version.as_ref().unwrap().raw, "1.108.349.1020");
        assert!(info.version_source.unwrap().contains("GameVersion.txt"));

        // Manual override wins.
        let env = GameEnv {
            sims4_documents: Some(docs),
            ..Default::default()
        };
        let info = detect_game(&GameProbeOptions {
            version: Some("1.112.519.1020".into()),
            env: Some(env),
            ..Default::default()
        });
        assert_eq!(info.version.unwrap().raw, "1.112.519.1020");
        assert!(info.version_source.unwrap().contains("manuell"));
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn pack_codes() {
        assert!(is_pack_code("EP01"));
        assert!(is_pack_code("SP44"));
        assert!(!is_pack_code("E"));
        assert!(!is_pack_code("EP"));
        assert!(!is_pack_code("EPX1"));
    }
}
