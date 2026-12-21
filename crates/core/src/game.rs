//! Detection of the installed The Sims 4 game: install path, pack folders and
//! installed game version. All probes are best-effort; callers must handle
//! "unknown" gracefully.

use crate::paths::normalize_path;
use crate::pe::pe_file_version;
use crate::process::hide_console_window;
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
    /// Override for the German/English documents folder fallback in tests.
    pub german_locale: Option<bool>,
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
    info.docs_dir = find_docs_dir(&env);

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
            for exe in ["TS4_x64.exe", "TS4.exe"] {
                let p = dir.join("Game").join("Bin").join(exe);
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
                                Some(format!("Dateiversion von {}", normalize_path(p).display()));
                            break;
                        }
                    }
                }
            }
        }
    }

    // 4. Installed packs (current EA App layout: Delta/<CODE>; legacy layouts
    // keep them directly under the game folder or Game/Bin/Packs).
    if let Some(dir) = &info.install_dir {
        info.packs = scan_packs(dir);
    }
    info
}

fn looks_like_game_dir(p: &Path) -> bool {
    p.join("Game").join("Bin").join("TS4_x64.exe").is_file()
        || p.join("Game").join("Bin").join("TS4.exe").is_file()
        || p.join("Game").join("Bin").join("Packs").is_dir()
}

pub fn scan_packs(game_dir: &Path) -> Vec<String> {
    let mut out = Vec::new();
    let roots = [
        game_dir.join("Delta"),
        normalize_path(game_dir.to_path_buf()),
        game_dir.join("Game").join("Bin").join("Packs"),
    ];
    for packs_dir in roots {
        let Ok(rd) = std::fs::read_dir(&packs_dir) else {
            continue;
        };
        for entry in rd.flatten() {
            if !entry.path().is_dir() {
                continue;
            }
            let name = entry.file_name().to_string_lossy().to_uppercase();
            if is_pack_code(&name) {
                // Ignore stub folders without payload (some installations leave empty dirs).
                let has_payload = std::fs::read_dir(entry.path())
                    .map(|mut it| it.next().is_some())
                    .unwrap_or(false);
                if has_payload {
                    out.push(name);
                }
            }
        }
    }
    out.sort();
    out.dedup();
    out
}

pub fn is_pack_code(s: &str) -> bool {
    // Unicode-sicher: nicht über Bytes slicen (Ordnernamen können mit
    // mehrbytigen Zeichen beginnen, z. B. bei lokalisierten Installationen).
    let mut chars = s.chars();
    let (Some(a), Some(b)) = (chars.next(), chars.next()) else {
        return false;
    };
    let prefix_ok = matches!(
        (a.to_ascii_uppercase(), b.to_ascii_uppercase()),
        ('E', 'P') | ('G', 'P') | ('S', 'P') | ('F', 'P')
    );
    let rest: Vec<char> = chars.collect();
    prefix_ok && !rest.is_empty() && rest.iter().all(|c| c.is_ascii_digit())
}

fn install_candidates(opts: &GameProbeOptions, env: &GameEnv) -> Vec<(PathBuf, String)> {
    let mut c: Vec<(PathBuf, String)> = Vec::new();
    if let Some(p) = &opts.install_dir {
        c.push((normalize_path(p.clone()), "Einstellungen (manuell)".into()));
    }
    if let Some(p) = &env.sims4_game_dir {
        c.push((
            normalize_path(p.clone()),
            "Umgebungsvariable SIMS4_GAME_DIR".into(),
        ));
    }
    if env.is_windows {
        for (key, value) in [
            (r"HKLM\SOFTWARE\WOW6432Node\Maxis\The Sims 4", "Install Dir"),
            (r"HKLM\SOFTWARE\WOW6432Node\Maxis\Die Sims 4", "Install Dir"),
            (r"HKLM\SOFTWARE\Maxis\The Sims 4", "Install Dir"),
            (r"HKLM\SOFTWARE\Maxis\Die Sims 4", "Install Dir"),
            (r"HKLM\SOFTWARE\WOW6432Node\EA Games\The Sims 4", "Install Dir"),
            (r"HKLM\SOFTWARE\WOW6432Node\EA Games\Die Sims 4", "Install Dir"),
            (r"HKLM\SOFTWARE\EA Games\The Sims 4", "Install Dir"),
            (r"HKLM\SOFTWARE\EA Games\Die Sims 4", "Install Dir"),
            (r"HKCU\Software\Maxis\The Sims 4", "Install Dir"),
            (r"HKCU\Software\Maxis\Die Sims 4", "Install Dir"),
            (r"HKCU\Software\EA Games\The Sims 4", "Install Dir"),
            (r"HKCU\Software\EA Games\Die Sims 4", "Install Dir"),
        ] {
            if let Some(v) = reg_query(env, key, value) {
                c.push((
                    normalize_path(PathBuf::from(v)),
                    format!("Registry {key}"),
                ));
            }
        }
        // Steam library folders.
        if let Some(steam) = reg_query(env, r"HKCU\Software\Valve\Steam", "SteamPath") {
            let steam = normalize_path(PathBuf::from(steam.replace('/', "\\")));
            for lib in steam_libraries(&steam) {
                if let Some(vdf) = read_acf(&lib, 1222670) {
                    if let Some(dir) = vdf
                        .lines()
                        .find_map(|l| l.split('"').nth(3).map(|s| s.to_string()))
                    {
                        let p = normalize_path(
                            lib.join("steamapps").join("common").join(dir),
                        );
                        c.push((p, "Steam-Bibliothek".into()));
                    }
                }
            }
        }
        let names = ["Die Sims 4", "The Sims 4"];
        for root in &env.known_roots {
            let root = normalize_path(root.clone());
            let bases = [
                root.join("Program Files (x86)").join("Origin Games"),
                root.join("Program Files (x86)").join("EA Games"),
                root.join("Program Files").join("Origin Games"),
                root.join("Program Files").join("EA Games"),
                root.join("Program Files (x86)")
                    .join("Steam")
                    .join("steamapps")
                    .join("common"),
                root.join("Program Files")
                    .join("Steam")
                    .join("steamapps")
                    .join("common"),
                root.join("Games"),
                root.join("Origin Games"),
                root.join("EA Games"),
            ];
            for base in &bases {
                for name in names {
                    c.push((normalize_path(base.join(name)), "Standardpfad".into()));
                }
            }
        }
    }
    c
}

#[cfg(windows)]
fn system_is_german() -> bool {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetUserDefaultUILanguage() -> u16;
    }
    let lang = unsafe { GetUserDefaultUILanguage() };
    (lang & 0x03ff) == 0x07
}

#[cfg(not(windows))]
fn system_is_german() -> bool {
    false
}

fn find_docs_dir(env: &GameEnv) -> Option<PathBuf> {
    if let Some(d) = &env.sims4_documents {
        return Some(normalize_path(d.clone()));
    }
    if !env.is_windows {
        return None;
    }
    let german = env.german_locale.unwrap_or_else(system_is_german);
    let names: [&str; 2] = if german {
        ["Die Sims 4", "The Sims 4"]
    } else {
        ["The Sims 4", "Die Sims 4"]
    };
    let preferred = names[0];
    let personal = reg_query(
        env,
        r"HKCU\Software\Microsoft\Windows\CurrentVersion\Explorer\User Shell Folders",
        "Personal",
    );
    if let Some(p) = personal {
        let p = normalize_path(PathBuf::from(p));
        for name in names {
            let sims = p.join("Electronic Arts").join(name);
            if sims.is_dir() {
                return Some(sims);
            }
        }
        if p.is_dir() {
            return Some(p.join("Electronic Arts").join(preferred));
        }
    }
    if let Some(profile) = &env.userprofile {
        let profile = normalize_path(profile.clone());
        let roots = [
            profile.join("Documents"),
            profile.join("OneDrive").join("Documents"),
            profile.join("OneDrive").join("Dokumente"),
        ];
        for root in &roots {
            for name in names {
                let p = root.join("Electronic Arts").join(name);
                if p.is_dir() {
                    return Some(p);
                }
            }
        }
        // Standard location even when not yet created.
        return Some(profile.join("Documents").join("Electronic Arts").join(preferred));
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
        let mut cmd = Command::new("reg");
        cmd.args(["query", key, "/v", value]);
        hide_console_window(&mut cmd);
        let out = cmd.output().ok()?;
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
                        if envk == "SystemDrive" {
                            let mut s = v.to_string_lossy().to_string();
                            while s.ends_with(['\\', '/']) {
                                s.pop();
                            }
                            s.push('\\');
                            roots.push(normalize_path(PathBuf::from(s)));
                        } else {
                            roots.push(normalize_path(PathBuf::from(v)));
                        }
                    }
                }
                roots
            },
            is_windows: cfg!(windows),
            german_locale: None,
        }
    }
}

/// All known packs for a given game version table are described in
/// `compat::PackTable`.
pub fn pack_dir(game_dir: &Path, code: &str) -> PathBuf {
    // Aktuelles EA-App-Layout: <Spiel>/Delta/<CODE>. Alte Installationen
    // konnten die Pack-Ordner direkt unter <Spiel>/<CODE> ablegen.
    let delta = game_dir.join("Delta").join(code);
    let legacy = game_dir.join(code);
    if legacy.exists() && !delta.exists() {
        normalize_path(legacy)
    } else {
        normalize_path(delta)
    }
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
        assert!(!GameVersion::parse("1.108.349.1020")
            .unwrap()
            .is_older_than(&GameVersion::parse("1.108.349.1020").unwrap()));
        assert!(GameVersion::parse("1.107.219.1020")
            .unwrap()
            .is_older_than(&GameVersion::parse("1.108.349.1020").unwrap()));
    }

    #[test]
    fn detect_from_docs_and_packs() {
        let tmp = std::env::temp_dir().join(format!("sims4cm-game-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        let game = tmp.join("game");
        let docs = tmp.join("docs");
        std::fs::create_dir_all(game.join("Game/Bin/TS4_x64.exe").parent().unwrap()).unwrap();
        std::fs::write(game.join("Game/Bin/TS4_x64.exe"), b"MZ").unwrap();
        // Real Sims 4 layout: packs live directly in the game folder.
        std::fs::create_dir_all(game.join("Delta/EP01")).unwrap();
        std::fs::write(game.join("Delta/EP01/ResourceClient.cfg"), b"x").unwrap();
        std::fs::create_dir_all(game.join("Delta/GP10")).unwrap();
        std::fs::write(game.join("Delta/GP10/x.package"), b"x").unwrap();
        std::fs::create_dir_all(game.join("Delta/EP99")).unwrap(); // empty stub
        std::fs::create_dir_all(game.join("GP11/Delta")).unwrap(); // legacy root layout
        // Legacy installation layout remains supported.
        std::fs::create_dir_all(game.join("Game/Bin/Packs/SP01/Delta")).unwrap();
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
        assert_eq!(
            info.packs,
            vec![
                "EP01".to_string(),
                "GP10".to_string(),
                "GP11".to_string(),
                "SP01".to_string()
            ]
        );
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
        assert!(!is_pack_code("Дополнения"));
        assert!(!is_pack_code("€"));
        assert!(!is_pack_code("EP™"));
    }

    #[test]
    fn scan_packs_survives_non_ascii_dirs() {
        let root = std::env::temp_dir().join("sims4cm-scanpacks-unicode");
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("EP01")).unwrap();
        std::fs::write(root.join("EP01").join("payload.package"), b"x").unwrap();
        std::fs::create_dir_all(root.join("Дополнения")).unwrap();
        std::fs::create_dir_all(root.join("€Extra")).unwrap();
        std::fs::create_dir_all(root.join("Game").join("Bin").join("Packs").join("GP02")).unwrap();
        std::fs::write(
            root.join("Game").join("Bin").join("Packs").join("GP02").join("x.package"),
            b"x",
        )
        .unwrap();
        let packs = scan_packs(&root);
        assert_eq!(packs, vec!["EP01".to_string(), "GP02".to_string()]);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn pack_dir_uses_delta_layout() {
        let root = std::env::temp_dir().join(format!("sims4cm-packdir-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        assert_eq!(pack_dir(&root, "EP05"), root.join("Delta").join("EP05"));
        std::fs::create_dir_all(root.join("EP06")).unwrap();
        assert_eq!(pack_dir(&root, "EP06"), root.join("EP06"));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn detect_german_docs_folder() {
        let tmp = std::env::temp_dir().join(format!("sims4cm-docs-de-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        let profile = tmp.join("profile");
        let german_docs = profile
            .join("Documents")
            .join("Electronic Arts")
            .join("Die Sims 4");
        std::fs::create_dir_all(&german_docs).unwrap();
        std::fs::write(german_docs.join("GameVersion.txt"), "1.108.349.1020\n").unwrap();
        let env = GameEnv {
            userprofile: Some(profile),
            is_windows: true,
            german_locale: Some(true),
            // Prevent live registry queries in tests.
            registry: vec![("dummy".into(), "x".into(), "y".into())],
            ..Default::default()
        };
        let info = detect_game(&GameProbeOptions {
            env: Some(env),
            ..Default::default()
        });
        assert_eq!(info.docs_dir.as_deref(), Some(german_docs.as_path()));
        assert_eq!(info.version.unwrap().raw, "1.108.349.1020");
        let _ = std::fs::remove_dir_all(&tmp);
    }
}
