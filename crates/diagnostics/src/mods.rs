//! Scanner and lightweight management for `<Sims 4>/Mods`.
//!
//! Everything here works offline and without any metadata source: file layout,
//! extension, header validation and content hashes.

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::fs::File;
use std::io::{BufReader, Read};
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

const MAX_DEPTH: usize = 5;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ModEntry {
    pub path: PathBuf,
    /// Path relative to the Mods folder, `/`-separated.
    pub rel: String,
    /// File name without a trailing `.disabled`.
    pub name: String,
    /// Lower-case extension of the actual mod (`package`, `ts4script`, ...).
    pub ext: String,
    pub kind: String,
    pub size: u64,
    pub modified: Option<i64>,
    /// Number of path components below Mods (1 = directly inside Mods).
    pub depth: usize,
    pub enabled: bool,
    pub folder: String,
    pub sha256: Option<String>,
    pub header: Option<String>,
    pub valid: bool,
    pub issues: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DuplicateGroup {
    pub sha256: String,
    pub size: u64,
    pub paths: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NameConflict {
    pub name: String,
    pub paths: Vec<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModSummary {
    pub total: usize,
    pub enabled: usize,
    pub disabled: usize,
    pub packages: usize,
    pub scripts: usize,
    pub invalid: usize,
    pub warnings: usize,
    pub duplicates: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModScan {
    pub mods_dir: PathBuf,
    pub exists: bool,
    pub entries: Vec<ModEntry>,
    pub duplicate_groups: Vec<DuplicateGroup>,
    pub name_conflicts: Vec<NameConflict>,
    pub summary: ModSummary,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeleteReport {
    pub deleted_files: usize,
    pub failed: Vec<String>,
    pub used_trash: bool,
}

fn is_disabled_name(lower: &str) -> bool {
    lower.ends_with(".disabled")
}

fn split_name(file_name: &str) -> (String, String, bool) {
    let lower = file_name.to_ascii_lowercase();
    let (base, disabled) = if is_disabled_name(&lower) {
        (&file_name[..file_name.len() - ".disabled".len()], true)
    } else {
        (file_name, false)
    };
    let lower_base = base.to_ascii_lowercase();
    let ext = lower_base
        .rsplit_once('.')
        .map(|(_, e)| e.to_string())
        .unwrap_or_default();
    (base.to_string(), ext, disabled)
}

fn kind_for_ext(ext: &str) -> &'static str {
    match ext {
        "package" => "package",
        "ts4script" | "script" | "py" | "pyc" | "pyo" | "dll" => "script",
        "zip" | "rar" | "7z" | "tmp" | "part" | "bak" => "other",
        _ => "other",
    }
}

fn is_relevant(lower: &str, ext: &str) -> bool {
    if lower == "resource.cfg" || lower == ".ds_store" || lower == "thumbs.db" {
        return false;
    }
    matches!(
        ext,
        "package" | "ts4script" | "script" | "py" | "pyc" | "pyo" | "dll" | "zip" | "rar" | "7z"
            | "tmp" | "part" | "bak"
    )
}

fn read_head(path: &Path, n: usize) -> std::io::Result<Vec<u8>> {
    let mut f = File::open(path)?;
    let mut buf = vec![0u8; n.min(4096)];
    let mut read = 0;
    while read < buf.len() {
        let r = f.read(&mut buf[read..])?;
        if r == 0 {
            break;
        }
        read += r;
    }
    buf.truncate(read);
    Ok(buf)
}

fn sha256_file(path: &Path) -> Option<String> {
    let f = File::open(path).ok()?;
    let mut r = BufReader::new(f);
    let mut h = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = r.read(&mut buf).ok()?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Some(hex::encode(h.finalize()))
}

fn modified_secs(meta: &std::fs::Metadata) -> Option<i64> {
    meta.modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_secs() as i64)
}

/// Validate a `.package` / `.ts4script` header and return `(header_label, valid, issue)`.
fn validate_header(ext: &str, head: &[u8]) -> (Option<String>, bool, Option<String>) {
    if head.is_empty() {
        return (None, false, Some("Datei ist leer".into()));
    }
    match ext {
        "package" => {
            if head.len() < 4 {
                return (None, false, Some("Datei zu kurz für DBPF-Header".into()));
            }
            if &head[..4] != b"DBPF" {
                return (
                    Some("kein DBPF".into()),
                    false,
                    Some("Kein DBPF-Header (keine gültige .package-Datei)".into()),
                );
            }
            let major = u32::from_le_bytes([head[4], head[5], head[6], head[7]]);
            let minor = u32::from_le_bytes([head[8], head[9], head[10], head[11]]);
            let label = format!("DBPF {major}.{minor}");
            if head.len() < 32 {
                return (
                    Some(label),
                    false,
                    Some("Unvollständiger DBPF-Header".into()),
                );
            }
            (Some(label), true, None)
        }
        "ts4script" => {
            let zip = head.len() >= 2 && &head[..2] == b"PK";
            if zip {
                (Some("TS4Script/ZIP".into()), true, None)
            } else {
                (
                    Some("kein ZIP".into()),
                    false,
                    Some("Kein ZIP-Header (keine gültige .ts4script-Datei)".into()),
                )
            }
        }
        _ => (None, true, None),
    }
}

fn walk(dir: &Path, base: &Path, out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    for ent in rd.flatten() {
        let p = ent.path();
        let Ok(ft) = ent.file_type() else { continue };
        if ft.is_dir() {
            let name = ent.file_name().to_string_lossy().to_string();
            if name == "__pycache__" {
                continue;
            }
            walk(&p, base, out);
        } else if ft.is_file() {
            out.push(p);
        }
    }
}

/// Scan the Mods folder. Missing folder yields `exists=false`, no error.
pub fn scan_mods(mods_dir: &Path) -> ModScan {
    let exists = mods_dir.is_dir();
    let mut empty = ModScan {
        mods_dir: mods_dir.to_path_buf(),
        exists,
        entries: Vec::new(),
        duplicate_groups: Vec::new(),
        name_conflicts: Vec::new(),
        summary: ModSummary::default(),
    };
    if !exists {
        return empty;
    }
    let mut files = Vec::new();
    walk(mods_dir, mods_dir, &mut files);
    files.sort();

    let mut entries: Vec<ModEntry> = Vec::new();
    for path in files {
        let Some(file_name) = path.file_name().map(|n| n.to_string_lossy().to_string()) else {
            continue;
        };
        let lower = file_name.to_ascii_lowercase();
        let (name, ext, disabled) = split_name(&file_name);
        if !is_relevant(&lower, &ext) {
            continue;
        }
        let rel = path
            .strip_prefix(mods_dir)
            .unwrap_or(&path)
            .components()
            .map(|c| c.as_os_str().to_string_lossy().to_string())
            .collect::<Vec<_>>()
            .join("/");
        let Ok(meta) = std::fs::metadata(&path) else {
            continue;
        };
        let size = meta.len();
        let modified = modified_secs(&meta);
        let depth = rel.split('/').count();
        let kind = kind_for_ext(&ext).to_string();
        let folder = rel
            .split('/')
            .next()
            .filter(|_| rel.contains('/'))
            .unwrap_or("")
            .to_string();
        let mut issues = Vec::new();
        if disabled {
            issues.push("Deaktiviert (.disabled)".into());
        }
        if kind == "other" {
            issues.push("Wird von Sims 4 nicht direkt geladen".into());
        }
        let (header, valid, header_issue) = if matches!(ext.as_str(), "package" | "ts4script") {
            match read_head(&path, 128) {
                Ok(head) => validate_header(&ext, &head),
                Err(e) => (None, false, Some(format!("Nicht lesbar: {e}"))),
            }
        } else {
            (None, true, None)
        };
        if let Some(i) = header_issue {
            issues.push(i);
        }
        if ext == "ts4script" && depth > 2 {
            issues.push("Skript-Mod zu tief (nur 1 Unterordner erlaubt)".into());
        }
        if depth > MAX_DEPTH {
            issues.push(format!("Sehr tief verschachtelt (mehr als {MAX_DEPTH} Ebenen)"));
        }
        if ext == "package" && depth > MAX_DEPTH {
            // Avoid duplicate wording created above.
            if !issues.iter().any(|i| i.starts_with("Sehr tief")) {
                issues.push(format!("Sehr tief verschachtelt (mehr als {MAX_DEPTH} Ebenen)"));
            }
        }
        let sha256 = if kind != "other" || ext == "zip" {
            sha256_file(&path)
        } else {
            None
        };
        entries.push(ModEntry {
            path,
            rel,
            name,
            ext,
            kind,
            size,
            modified,
            depth,
            enabled: !disabled,
            folder,
            sha256,
            header,
            valid,
            issues,
        });
    }

    // Duplicate groups by hash.
    let mut by_hash: HashMap<String, Vec<usize>> = HashMap::new();
    for (i, e) in entries.iter().enumerate() {
        if let Some(h) = &e.sha256 {
            by_hash.entry(h.clone()).or_default().push(i);
        }
    }
    let mut duplicate_groups: Vec<DuplicateGroup> = Vec::new();
    for (hash, idxs) in by_hash {
        if idxs.len() > 1 {
            // Identical paths impossible; same content in several places => duplicate.
            let paths: Vec<String> = idxs.iter().map(|&i| entries[i].rel.clone()).collect();
            let size = entries[idxs[0]].size;
            duplicate_groups.push(DuplicateGroup {
                sha256: hash,
                size,
                paths: paths.clone(),
            });
            for &i in &idxs {
                let own = entries[i].rel.clone();
                let other = paths
                    .iter()
                    .find(|p| **p != own)
                    .cloned()
                    .unwrap_or_default();
                entries[i].issues.push(format!("Exaktes Duplikat von {other}"));
            }
        }
    }
    duplicate_groups.sort_by(|a, b| a.paths.first().cmp(&b.paths.first()));

    // Same file name in different folders with different content.
    let mut by_name: HashMap<String, Vec<usize>> = HashMap::new();
    for (i, e) in entries.iter().enumerate() {
        by_name.entry(e.name.to_ascii_lowercase()).or_default().push(i);
    }
    let mut name_conflicts: Vec<NameConflict> = Vec::new();
    for (name, idxs) in by_name {
        if idxs.len() > 1 {
            let hashes: Vec<Option<&String>> = idxs.iter().map(|&i| entries[i].sha256.as_ref()).collect();
            let all_same = hashes.windows(2).all(|w| w[0] == w[1]);
            if !all_same {
                let paths: Vec<String> = idxs.iter().map(|&i| entries[i].rel.clone()).collect();
                for &i in &idxs {
                    entries[i].issues.push(format!(
                        "Gleicher Dateiname in mehreren Ordnern ({})",
                        idxs.len()
                    ));
                }
                name_conflicts.push(NameConflict { name, paths });
            }
        }
    }
    name_conflicts.sort_by(|a, b| a.name.cmp(&b.name));

    let mut summary = ModSummary::default();
    summary.total = entries.len();
    for e in &entries {
        if e.enabled {
            summary.enabled += 1;
        } else {
            summary.disabled += 1;
        }
        match e.kind.as_str() {
            "package" => summary.packages += 1,
            "script" => summary.scripts += 1,
            _ => {}
        }
        if !e.valid {
            summary.invalid += 1;
        }
        if !e.issues.is_empty() {
            summary.warnings += 1;
        }
    }
    summary.duplicates = duplicate_groups.len();

    empty.entries = entries;
    empty.duplicate_groups = duplicate_groups;
    empty.name_conflicts = name_conflicts;
    empty.summary = summary;
    empty
}

/// Enable/disable a mod by adding/removing the `.disabled` suffix.
pub fn toggle_mod(path: &Path) -> std::io::Result<PathBuf> {
    let file_name = path
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .ok_or_else(|| std::io::Error::new(std::io::ErrorKind::InvalidInput, "kein Dateiname"))?;
    let disabled = file_name.to_ascii_lowercase().ends_with(".disabled");
    let new_name = if disabled {
        file_name[..file_name.len() - ".disabled".len()].to_string()
    } else {
        format!("{file_name}.disabled")
    };
    let new_path = path.with_file_name(new_name);
    if new_path.exists() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::AlreadyExists,
            format!("Ziel existiert bereits: {}", new_path.display()),
        ));
    }
    std::fs::rename(path, &new_path)?;
    Ok(new_path)
}

/// Delete mod files, optionally into the OS recycle bin.
pub fn delete_mods(paths: &[PathBuf], to_trash: bool) -> DeleteReport {
    let mut deleted_files = 0usize;
    let mut failed = Vec::new();
    for p in paths {
        let res = if to_trash {
            trash::delete(p).map_err(|e| std::io::Error::new(std::io::ErrorKind::Other, e.to_string()))
        } else if p.is_dir() {
            std::fs::remove_dir_all(p)
        } else {
            std::fs::remove_file(p)
        };
        match res {
            Ok(_) => deleted_files += 1,
            Err(e) => failed.push(format!("{}: {e}", p.display())),
        }
    }
    DeleteReport {
        deleted_files,
        failed,
        used_trash: to_trash,
    }
}

/// A short human-readable label for a mod entry, used by UI and log analysis.
pub fn mod_label(e: &ModEntry) -> String {
    if e.folder.is_empty() {
        e.rel.clone()
    } else {
        format!("{} ({})", e.name, e.folder)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!(
            "sims4cm-diag-mods-{name}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn dbpf(version_major: u32) -> Vec<u8> {
        let mut v = vec![0u8; 128];
        v[..4].copy_from_slice(b"DBPF");
        v[4..8].copy_from_slice(&version_major.to_le_bytes());
        v[8..12].copy_from_slice(&1u32.to_le_bytes());
        v
    }

    #[test]
    fn scans_valid_invalid_duplicates_and_depth() {
        let root = tmp("scan");
        std::fs::create_dir_all(root.join("Sub/Deep")).unwrap();
        std::fs::write(root.join("a.package"), dbpf(2)).unwrap();
        std::fs::write(root.join("Sub/a_copy.package"), dbpf(2)).unwrap();
        std::fs::write(root.join("broken.package"), b"XXXXnotdbpf").unwrap();
        std::fs::write(root.join("Sub/a.package"), dbpf(3)).unwrap();
        std::fs::write(root.join("Sub/Deep/x.ts4script"), b"PK\x03\x04rest").unwrap();
        std::fs::write(root.join("empty.package"), b"").unwrap();
        let scan = scan_mods(&root);
        assert!(scan.exists);
        assert_eq!(scan.summary.total, 6);
        assert_eq!(scan.duplicate_groups.len(), 1);
        assert_eq!(scan.duplicate_groups[0].paths.len(), 2);
        assert_eq!(scan.summary.invalid, 2);
        assert!(scan.name_conflicts.iter().any(|c| c.name == "a.package"));
        let deep = scan
            .entries
            .iter()
            .find(|e| e.rel.ends_with("x.ts4script"))
            .unwrap();
        assert!(deep.issues.iter().any(|i| i.contains("zu tief")));
        let good = scan.entries.iter().find(|e| e.rel == "a.package").unwrap();
        assert!(good.valid);
        assert_eq!(good.header.as_deref(), Some("DBPF 2.1"));
        let bad = scan.entries.iter().find(|e| e.rel == "broken.package").unwrap();
        assert!(!bad.valid);
        assert_eq!(bad.header.as_deref(), Some("kein DBPF"));
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn missing_folder_is_reported_without_error() {
        let scan = scan_mods(Path::new("/definitely/not/here/mods"));
        assert!(!scan.exists);
        assert!(scan.entries.is_empty());
        assert_eq!(scan.summary.total, 0);
    }

    #[test]
    fn toggle_and_delete_actions() {
        let root = tmp("actions");
        let p = root.join("mod.package");
        std::fs::write(&p, dbpf(2)).unwrap();
        let off = toggle_mod(&p).unwrap();
        assert!(off.to_string_lossy().ends_with(".disabled"));
        let scan = scan_mods(&root);
        assert_eq!(scan.entries.len(), 1);
        assert!(!scan.entries[0].enabled);
        assert_eq!(scan.entries[0].ext, "package");
        let on = toggle_mod(&off).unwrap();
        assert_eq!(on, p);
        let report = delete_mods(&[on.clone()], false);
        assert_eq!(report.deleted_files, 1);
        assert!(!p.exists());
        std::fs::remove_dir_all(&root).unwrap();
    }
}
