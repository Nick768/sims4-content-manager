//! Analyze The Sims 4 error logs (`lastException*.txt`, `lastUIException*.txt`,
//! `lastCrash.txt`, `lastCleanException.txt`, `GameLogs/*.log`) and correlate
//! referenced files with the installed mods.

use crate::mods::{scan_mods, ModEntry};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LogFinding {
    pub log_path: PathBuf,
    pub log_name: String,
    pub modified: Option<i64>,
    pub kind: String,
    pub title: String,
    pub summary: String,
    pub details: Vec<String>,
    pub referenced_files: Vec<String>,
    pub suspected_mods: Vec<String>,
    pub not_installed: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LogAnalysis {
    pub docs_dir: PathBuf,
    pub logs: Vec<LogFinding>,
    pub scanned_logs: usize,
    pub missing_mods: Vec<String>,
}

fn modified_secs(meta: &std::fs::Metadata) -> Option<i64> {
    meta.modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_secs() as i64)
}

fn is_log_name(lower: &str) -> Option<&'static str> {
    if lower.starts_with("lastexception") {
        Some("lastException")
    } else if lower.starts_with("lastuiexception") {
        Some("lastUIException")
    } else if lower.starts_with("lastcrash") {
        Some("lastCrash")
    } else if lower.starts_with("lastcleaneexception") {
        Some("lastCleanException")
    } else {
        None
    }
}

fn collect_logs(docs: &Path) -> Vec<(PathBuf, String, Option<i64>)> {
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    let mut push = |p: PathBuf, kind: String| {
        if !seen.insert(p.clone()) {
            return;
        }
        let modified = std::fs::metadata(&p).ok().and_then(|m| modified_secs(&m));
        out.push((p, kind, modified));
    };
    if let Ok(rd) = std::fs::read_dir(docs) {
        for ent in rd.flatten() {
            let p = ent.path();
            if !p.is_file() {
                continue;
            }
            let name = ent.file_name().to_string_lossy().to_ascii_lowercase();
            if let Some(kind) = is_log_name(&name) {
                push(p, kind.to_string());
            }
        }
    }
    for sub in ["Gamelogs", "GameLogs", "Logs", "logs"] {
        let dir = docs.join(sub);
        if !dir.is_dir() {
            continue;
        }
        let mut stack = vec![dir];
        while let Some(d) = stack.pop() {
            let Ok(rd) = std::fs::read_dir(&d) else { continue };
            for ent in rd.flatten() {
                let p = ent.path();
                if p.is_dir() {
                    stack.push(p);
                    continue;
                }
                let name = ent.file_name().to_string_lossy().to_ascii_lowercase();
                if name.ends_with(".log") || name.ends_with(".txt") {
                    push(p, "gameLog".to_string());
                }
            }
        }
    }
    out.sort_by(|a, b| b.2.cmp(&a.2));
    out.truncate(80);
    out
}

fn strip_xml(line: &str) -> String {
    let mut out = String::new();
    let mut in_tag = false;
    for c in line.chars() {
        match c {
            '<' => in_tag = true,
            '>' => in_tag = false,
            _ if !in_tag => out.push(c),
            _ => {}
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn shorten(s: &str, max: usize) -> String {
    let s = s.trim();
    if s.chars().count() <= max {
        return s.to_string();
    }
    let mut out: String = s.chars().take(max.saturating_sub(1)).collect();
    out.push('…');
    out
}

fn looks_like_error(line: &str) -> bool {
    let l = line.to_ascii_lowercase();
    l.contains("exception")
        || l.contains("attributeerror")
        || l.contains("typeerror")
        || l.contains("nameerror")
        || l.contains("importerror")
        || l.contains("modulenotfounderror")
        || l.contains("stackoverflow")
        || l.contains("error:")
        || l.contains("error executing")
        || l.contains("failed")
        || l.contains("traceback")
}

fn is_trace_line(line: &str) -> bool {
    let l = line.trim().to_ascii_lowercase();
    l.starts_with("file \"")
        || l.starts_with("traceback")
        || l.starts_with("line ")
        || l.starts_with("at ")
        || l.contains("exception")
        || l.contains("modulenotfound")
        || l.contains("attributeerror")
        || l.contains("importerror")
        || l.contains("typeerror")
        || l.contains("nameerror")
        || l.contains("stackoverflow")
        || l.contains("turbodriver")
        || l.contains(".package")
        || l.contains(".ts4script")
        || l.contains(".py")
}

fn extract_tokens(text: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    let mut cur = String::new();
    let flush = |cur: &mut String, out: &mut Vec<String>| {
        if cur.is_empty() {
            return;
        }
        let mut t = cur.trim().trim_matches(|c: char| {
            matches!(c, '"' | '\'' | ':' | ',' | ';' | '(' | ')' | '[' | ']' | '{' | '}' | '`')
        });
        t = t.trim_end_matches('.').trim_end_matches(',');
        let lower = t.to_ascii_lowercase();
        let is_mod = [
            ".package", ".ts4script", ".script", ".py", ".pyc", ".pyo", ".dll",
        ]
        .iter()
        .any(|ext| lower.ends_with(ext));
        if is_mod && t.len() <= 400 {
            // Normalize separators and strip a leading Mods/ prefix.
            let mut norm = t.replace('\\', "/");
            norm = norm.replace("//", "/");
            if let Some(pos) = norm.to_ascii_lowercase().find("/mods/") {
                norm = norm[pos + "/mods/".len()..].to_string();
            } else if let Some(rest) = norm.strip_prefix("Mods/").or_else(|| norm.strip_prefix("mods/")) {
                norm = rest.to_string();
            } else if let Some(rest) = norm.strip_prefix("Mods\\") {
                norm = rest.to_string();
            }
            if !norm.is_empty() {
                out.push(norm);
            }
        }
        cur.clear();
    };
    let mut quote: Option<char> = None;
    for c in text.chars() {
        if let Some(q) = quote {
            if c == q {
                flush(&mut cur, &mut tokens);
                quote = None;
            } else if c == '\n' || c == '\r' || c == '<' || c == '>' {
                flush(&mut cur, &mut tokens);
                quote = None;
            } else {
                cur.push(c);
            }
            continue;
        }
        if c == '"' || c == '\'' {
            flush(&mut cur, &mut tokens);
            quote = Some(c);
        } else if c.is_whitespace()
            || matches!(c, '<' | '>' | ',' | ';' | '(' | ')' | '[' | ']' | '{' | '}' | '=')
        {
            flush(&mut cur, &mut tokens);
        } else {
            cur.push(c);
        }
    }
    flush(&mut cur, &mut tokens);
    tokens
}

fn build_index(entries: &[ModEntry]) -> Vec<(String, String, String)> {
    // (lowercase rel, lowercase basename, lowercase stem)
    let mut v = Vec::new();
    for e in entries {
        let lower_rel = e.rel.replace('\\', "/").to_ascii_lowercase();
        let lower_base = e.name.to_ascii_lowercase();
        let stem = lower_base
            .rsplit_once('.')
            .map(|(s, _)| s.to_string())
            .unwrap_or_else(|| lower_base.clone());
        // A disabled file still counts as installed; strip suffix for rel too.
        let rel_clean = lower_rel
            .strip_suffix(".disabled")
            .unwrap_or(&lower_rel)
            .to_string();
        v.push((rel_clean, lower_base.clone(), stem));
    }
    v
}

fn match_token(token: &str, entries: &[ModEntry], index: &[(String, String, String)]) -> Vec<usize> {
    let lower = token.to_ascii_lowercase();
    let base = lower.rsplit('/').next().unwrap_or(&lower);
    let mut hits = Vec::new();
    for (i, entry) in entries.iter().enumerate() {
        let (rel, ebase, _stem) = &index[i];
        let base_hit = base == ebase.as_str()
            || lower.ends_with(&format!("/{}", ebase.as_str()))
            || lower == ebase.as_str();
        let rel_hit = lower == rel.as_str() || lower.ends_with(&format!("/{rel}"));
        // Script traceback references e.g. "MyMod/scripts/foo.py": match the
        // top-level mod folder if it appears as a path segment.
        let folder_hit = !entry.folder.is_empty()
            && entry.kind == "script"
            && lower
                .split('/')
                .any(|seg| seg.eq_ignore_ascii_case(&entry.folder))
            && entry
                .name
                .to_ascii_lowercase()
                .split('.')
                .next()
                .map(|s| base.starts_with(s) || s.starts_with(base.split('.').next().unwrap_or(base)))
                .unwrap_or(false);
        if base_hit || rel_hit || folder_hit {
            hits.push(i);
        }
    }
    hits
}

fn analyze_one(
    path: &Path,
    kind: &str,
    modified: Option<i64>,
    entries: &[ModEntry],
    index: &[(String, String, String)],
) -> Option<LogFinding> {
    let meta = std::fs::metadata(path).ok()?;
    if meta.len() > 8 * 1024 * 1024 {
        // Avoid loading huge crash dumps whole; read first 1 MiB.
    }
    let raw = std::fs::read(path).ok()?;
    let raw = if raw.len() > 1024 * 1024 {
        &raw[..1024 * 1024]
    } else {
        &raw[..]
    };
    let text = String::from_utf8_lossy(raw);
    let lines: Vec<String> = text
        .lines()
        .map(|l| strip_xml(l))
        .filter(|l| !l.is_empty())
        .collect();
    let log_name = path
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| "log".into());

    let mut summary = String::new();
    for l in &lines {
        if looks_like_error(l) {
            summary = shorten(l, 260);
            break;
        }
    }
    if summary.is_empty() {
        summary = lines
            .first()
            .map(|l| shorten(l, 200))
            .unwrap_or_else(|| "Leeres Protokoll".into());
    }

    let mut details: Vec<String> = Vec::new();
    let mut start = 0usize;
    if let Some(pos) = lines.iter().position(|l| looks_like_error(l)) {
        start = pos.saturating_sub(2);
    }
    for l in lines.iter().skip(start) {
        if is_trace_line(l) || looks_like_error(l) {
            let s = shorten(l, 260);
            if !details.contains(&s) {
                details.push(s);
            }
            if details.len() >= 14 {
                break;
            }
        }
    }
    if details.is_empty() {
        details.extend(lines.iter().take(8).map(|l| shorten(l, 220)));
    }

    let tokens = extract_tokens(&text);
    let mut referenced: Vec<String> = Vec::new();
    let mut seen = HashSet::new();
    let mut suspected: Vec<String> = Vec::new();
    let mut not_installed: Vec<String> = Vec::new();
    for tok in tokens {
        let lower = tok.to_ascii_lowercase();
        if !seen.insert(lower.clone()) {
            continue;
        }
        if referenced.len() < 40 {
            referenced.push(tok.clone());
        }
        let hits = match_token(&tok, entries, index);
        if hits.is_empty() {
            if not_installed.len() < 20 {
                not_installed.push(tok.clone());
            }
        } else {
            for hit in hits {
                let label = entries[hit].rel.clone();
                if !suspected.contains(&label) && suspected.len() < 20 {
                    suspected.push(label);
                }
            }
        }
    }
    Some(LogFinding {
        log_path: path.to_path_buf(),
        log_name: log_name.clone(),
        modified,
        kind: kind.to_string(),
        title: format!("{log_name} · {summary}"),
        summary,
        details,
        referenced_files: referenced,
        suspected_mods: suspected,
        not_installed,
    })
}

/// Analyze logs in `docs_dir` (the `Documents/Electronic Arts/The Sims 4` folder)
/// and correlate with mods in `mods_dir` (when `Some`).
pub fn analyze_logs(docs_dir: &Path, mods_dir: Option<&Path>) -> LogAnalysis {
    let entries: Vec<ModEntry> = mods_dir
        .map(scan_mods)
        .map(|s| s.entries)
        .unwrap_or_default();
    let index = build_index(&entries);
    let logs_raw = collect_logs(docs_dir);
    let scanned_logs = logs_raw.len();
    let mut logs = Vec::new();
    let mut missing_mods: Vec<String> = Vec::new();
    for (p, kind, modified) in logs_raw {
        if let Some(f) = analyze_one(&p, &kind, modified, &entries, &index) {
            for m in &f.not_installed {
                // Ignore generic library names / game-internal files.
                let lower = m.to_ascii_lowercase();
                if lower.contains("sims 4")
                    || lower.contains("/game/")
                    || lower.starts_with("python")
                    || lower.contains("core/")
                    || lower.contains("ea/")
                    || lower.matches('/').count() == 0 && !lower.ends_with(".package")
                {
                    continue;
                }
                if !missing_mods.contains(m) && missing_mods.len() < 40 {
                    missing_mods.push(m.clone());
                }
            }
            logs.push(f);
        }
    }
    LogAnalysis {
        docs_dir: docs_dir.to_path_buf(),
        logs,
        scanned_logs,
        missing_mods,
    }
}

/// Helper for tests and callers that only have a mods scan.
pub fn correlate_labels(finding: &LogFinding) -> HashMap<String, usize> {
    let mut m = HashMap::new();
    m.insert("suspected".to_string(), finding.suspected_mods.len());
    m
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!(
            "sims4cm-diag-logs-{name}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn correlates_log_with_mods_and_finds_missing() {
        let root = tmp("corr");
        let mods = root.join("Mods");
        let docs = root.join("Docs");
        std::fs::create_dir_all(mods.join("Script Mods/MyMod")).unwrap();
        std::fs::create_dir_all(&docs).unwrap();
        std::fs::write(mods.join("broken.package"), b"NOTDBPF").unwrap();
        std::fs::write(mods.join("Script Mods/MyMod/main.ts4script"), b"PK\x03\x04x").unwrap();
        let log = r#"<?xml version="1.0" encoding="utf-8"?>
<root>
<report>
  <exception>
    <type>AttributeError</type>
    <stacktrace>
Traceback (most recent call last):
  File "C:\Users\Nico\Documents\Electronic Arts\The Sims 4\Mods\Script Mods\MyMod\main.ts4script", line 12, in _start
AttributeError: 'NoneType' object has no attribute 'sim_info'
    </stacktrace>
  </exception>
</report>
</root>"#;
        std::fs::write(docs.join("lastException.txt"), log).unwrap();
        let a = analyze_logs(&docs, Some(&mods));
        assert_eq!(a.scanned_logs, 1);
        assert_eq!(a.logs.len(), 1);
        let f = &a.logs[0];
        assert!(f.summary.to_ascii_lowercase().contains("attributeerror"));
        assert!(f.suspected_mods.iter().any(|m| m.contains("main.ts4script")));
        assert!(f.details.iter().any(|d| d.contains("AttributeError")));
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn missing_docs_folder_is_empty() {
        let a = analyze_logs(Path::new("/definitely/not/here/docs"), None);
        assert_eq!(a.scanned_logs, 0);
        assert!(a.logs.is_empty());
    }

    #[test]
    fn finds_referenced_package_that_is_not_installed() {
        let root = tmp("missing");
        let docs = root.join("Docs");
        std::fs::create_dir_all(&docs).unwrap();
        std::fs::write(
            docs.join("lastUIException.txt"),
            "Exception: failed to load Mods\\GhostMod\\missing.package",
        )
        .unwrap();
        let a = analyze_logs(&docs, Some(&root.join("Mods")));
        assert_eq!(a.logs.len(), 1);
        assert!(a.logs[0].referenced_files.iter().any(|r| r.contains("missing.package")));
        assert!(!a.logs[0].referenced_files.iter().any(|r| r.starts_with("Mods/")));
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn token_extraction_normalizes_paths() {
        let t = extract_tokens(r#"File "C:\Users\X\Mods\Folder A\script.py", line 3"#);
        assert!(t.iter().any(|x| x == "Folder A/script.py"), "{t:?}");
    }
}
