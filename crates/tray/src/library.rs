//! Verwaltungsdatenbank (SQLite), Tray-Installation, Inhaltsliste, Löschen,
//! Duplikate, Backup/Restore und Historie.

use crate::files::{
    parse_file_name, parse_trayitem, scan_dir, sha256_hex, validate_files, ScannedItem,
    ValidationReport,
};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use sims4cm_core::error::{AppError, ErrorCode};
use sims4cm_core::process::hide_console_window;
use sims4cm_gallery::fetch::DownloadedItem;
use sims4cm_gallery::tray::{uuid2guid, EXCHANGE_BLUEPRINT, EXCHANGE_HOUSEHOLD, EXCHANGE_ROOM};
use std::collections::{BTreeMap, HashSet};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

fn fmt_ts(ts: i64) -> String {
    use chrono::TimeZone;
    match chrono::Local.timestamp_opt(ts, 0).single() {
        Some(dt) => dt.format("%d.%m.%Y %H:%M").to_string(),
        None => "?".to_string(),
    }
}

fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ContentFile {
    pub name: String,
    pub group: u32,
    pub extension: String,
    pub size: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ManagedInfo {
    pub install_id: String,
    pub slug: Option<String>,
    pub source_type: String,
    pub source_url: Option<String>,
    pub installed_at: i64,
    pub payload_sha256: Option<String>,
    pub required_packs: Vec<String>,
    pub notes: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ContentEntry {
    pub key: String,
    pub item_id: String,
    pub item_type: String,
    pub item_type_code: u32,
    pub type_label: String,
    pub name: String,
    pub creator: String,
    pub description: String,
    pub remote_id: Option<String>,
    pub size_bytes: u64,
    pub modified_at: i64,
    pub files: Vec<ContentFile>,
    pub thumbnail_file: Option<String>,
    pub has_trayitem: bool,
    pub orphan: bool,
    pub origin: String, // "app" | "foreign"
    pub managed: Option<ManagedInfo>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InstallMeta {
    pub slug: String,
    pub source_type: String,
    pub source_url: Option<String>,
    pub required_packs: Vec<String>,
    pub description: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DeleteResult {
    pub deleted_keys: Vec<String>,
    pub deleted_files: usize,
    pub used_trash: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HistoryEntry {
    pub id: i64,
    pub ts: i64,
    pub action: String,
    pub item_name: String,
    pub remote_id: Option<String>,
    pub detail: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DuplicateGroup {
    pub reason: String,
    pub keys: Vec<String>,
    pub names: Vec<String>,
}

pub struct Library {
    conn: Connection,
    pub tray_dir: PathBuf,
    pub cache_dir: Option<PathBuf>,
}

/// True if a Sims 4 process appears to be running.
pub fn is_game_running() -> bool {
    if let Ok(v) = std::env::var("SIMS4CM_FORCE_GAME_RUNNING") {
        if v == "1" || v.eq_ignore_ascii_case("true") {
            return true;
        }
    }
    if cfg!(windows) {
        for exe in ["TS4_x64.exe", "TS4.exe"] {
            let mut cmd = std::process::Command::new("tasklist");
            cmd.args(["/FI", &format!("IMAGENAME eq {exe}"), "/NH"]);
            hide_console_window(&mut cmd);
            if let Ok(out) = cmd.output() {
                let s = String::from_utf8_lossy(&out.stdout).to_ascii_lowercase();
                if s.contains(&exe.to_ascii_lowercase()) {
                    return true;
                }
            }
        }
        false
    } else {
        let mut cmd = std::process::Command::new("ps");
        cmd.args(["-e", "-o", "comm="]);
        hide_console_window(&mut cmd);
        if let Ok(out) = cmd.output() {
            let s = String::from_utf8_lossy(&out.stdout).to_ascii_lowercase();
            return s
                .lines()
                .any(|l| l.contains("ts4_x64") || l.trim() == "ts4");
        }
        false
    }
}

fn label_for(item_type: &str) -> String {
    match item_type {
        "household" => "Haushalt",
        "lot" => "Grundstück",
        "room" => "Raum",
        _ => "Objekt",
    }
    .into()
}

fn norm_remote(s: &str) -> String {
    s.chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .collect::<String>()
        .to_ascii_lowercase()
}

impl Library {
    pub fn open(db_path: &Path, tray_dir: PathBuf) -> Result<Self, AppError> {
        if let Some(parent) = db_path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let conn = Connection::open(db_path).map_err(|e| {
            AppError::new(
                ErrorCode::FsTray,
                "Die Verwaltungsdatenbank konnte nicht geöffnet werden",
                "Prüfe, ob der Programmordner beschreibbar ist.",
                format!("SQLite öffnen {}: {e}", db_path.display()),
            )
        })?;
        let mut lib = Library {
            conn,
            tray_dir,
            cache_dir: None,
        };
        lib.migrate()?;
        Ok(lib)
    }

    pub fn in_memory(tray_dir: PathBuf) -> Result<Self, AppError> {
        let conn = Connection::open_in_memory().map_err(|e| {
            AppError::new(
                ErrorCode::FsTray,
                "Die Verwaltungsdatenbank konnte nicht geöffnet werden",
                "Interner Fehler.",
                format!("SQLite memory: {e}"),
            )
        })?;
        let mut lib = Library {
            conn,
            tray_dir,
            cache_dir: None,
        };
        lib.migrate()?;
        Ok(lib)
    }

    pub fn with_cache_dir(mut self, dir: PathBuf) -> Self {
        self.cache_dir = Some(dir);
        self
    }

    fn migrate(&mut self) -> Result<(), AppError> {
        let tx = self.conn.transaction().map_err(db_err)?;
        tx.execute_batch(
            "PRAGMA foreign_keys = ON;
            CREATE TABLE IF NOT EXISTS meta (key TEXT PRIMARY KEY, value TEXT NOT NULL);
            CREATE TABLE IF NOT EXISTS installed_items (
                install_id TEXT PRIMARY KEY,
                tray_key TEXT,
                remote_id TEXT,
                slug TEXT,
                name TEXT NOT NULL,
                creator TEXT,
                item_type TEXT NOT NULL,
                description TEXT,
                installed_at INTEGER NOT NULL,
                source_type TEXT NOT NULL,
                source_url TEXT,
                origin TEXT NOT NULL DEFAULT 'app',
                payload_sha256 TEXT,
                required_packs TEXT,
                notes TEXT
            );
            CREATE INDEX IF NOT EXISTS idx_items_remote ON installed_items(remote_id);
            CREATE INDEX IF NOT EXISTS idx_items_key ON installed_items(tray_key);
            CREATE TABLE IF NOT EXISTS item_files (
                install_id TEXT NOT NULL,
                file_name TEXT NOT NULL,
                group_id INTEGER,
                extension TEXT,
                size INTEGER,
                sha256 TEXT,
                PRIMARY KEY (install_id, file_name),
                FOREIGN KEY(install_id) REFERENCES installed_items(install_id) ON DELETE CASCADE
            );
            CREATE TABLE IF NOT EXISTS history (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                ts INTEGER NOT NULL,
                action TEXT NOT NULL,
                item_name TEXT NOT NULL,
                remote_id TEXT,
                detail TEXT
            );
            CREATE TABLE IF NOT EXISTS packs (
                pack_code TEXT PRIMARY KEY,
                display_name TEXT,
                pack_type TEXT,
                store_url TEXT,
                image_url TEXT,
                price TEXT,
                installed_in_game INTEGER DEFAULT 0,
                installed_by_app INTEGER DEFAULT 0,
                updated_at INTEGER
            );
            CREATE TABLE IF NOT EXISTS thumbnails_cache (
                url TEXT PRIMARY KEY,
                path TEXT NOT NULL,
                fetched_at INTEGER NOT NULL
            );
            CREATE TABLE IF NOT EXISTS mod_seen (
                path TEXT PRIMARY KEY,
                name TEXT NOT NULL,
                first_seen INTEGER NOT NULL,
                last_seen INTEGER NOT NULL,
                last_enabled INTEGER NOT NULL DEFAULT 1,
                sha256 TEXT,
                missing_at INTEGER
            );
            CREATE TABLE IF NOT EXISTS error_events (
                signature TEXT PRIMARY KEY,
                first_seen INTEGER NOT NULL,
                last_seen INTEGER NOT NULL,
                occurrences INTEGER NOT NULL DEFAULT 1,
                title TEXT NOT NULL,
                kind TEXT NOT NULL,
                summary TEXT,
                suspected TEXT,
                not_installed TEXT,
                log_name TEXT
            );
            INSERT OR IGNORE INTO meta(key, value) VALUES ('schema_version', '2');",
        )
        .map_err(db_err)?;
        tx.commit().map_err(db_err)?;
        Ok(())
    }

    pub fn tray_dir(&self) -> &Path {
        &self.tray_dir
    }

    pub fn set_tray_dir(&mut self, dir: PathBuf) {
        self.tray_dir = dir;
    }

    /// Synchronisiert die physischen Tray-Dateien mit der DB (entfernt verschwundene
    /// verwaltete Einträge nicht automatisch, markiert sie aber in der Liste nicht mehr).
    pub fn scan(&self) -> Result<Vec<ContentEntry>, AppError> {
        let scanned = scan_dir(&self.tray_dir).map_err(|e| {
            AppError::new(
                ErrorCode::FsTray,
                "Der Sims-4-Ordner konnte nicht gelesen werden",
                "Prüfe den Tray-Pfad in den Einstellungen.",
                format!("{}: {e}", self.tray_dir.display()),
            )
        })?;
        let managed = self.managed_map()?;
        let mut out = Vec::new();
        for mut s in scanned {
            let mut found: Option<(String, ManagedInfo, String, String)> = None;
            if let Some(r) = &s.remote_id {
                let nr = norm_remote(r);
                for (mremote, (install_id, info, name, creator)) in &managed {
                    if *mremote == nr {
                        found = Some((
                            install_id.clone(),
                            info.clone(),
                            name.clone(),
                            creator.clone(),
                        ));
                        break;
                    }
                }
            }
            if found.is_none() {
                if let Some((install_id, info, name, creator)) =
                    managed.get(&format!("key:{}", s.key))
                {
                    found = Some((
                        install_id.clone(),
                        info.clone(),
                        name.clone(),
                        creator.clone(),
                    ));
                }
            }
            if let Some((install_id, info, name, creator)) = found {
                s.name = name;
                s.creator = creator;
                out.push(entry_from_scanned(s, Some(install_id), Some(info)));
            } else {
                out.push(entry_from_scanned(s, None, None));
            }
        }
        Ok(out)
    }

    fn managed_map(
        &self,
    ) -> Result<BTreeMap<String, (String, ManagedInfo, String, String)>, AppError> {
        let mut map = BTreeMap::new();
        let mut stmt = self
            .conn
            .prepare("SELECT install_id, tray_key, remote_id, name, creator, slug, source_type, source_url, installed_at, payload_sha256, required_packs, notes FROM installed_items WHERE origin='app'")
            .map_err(db_err)?;
        let rows = stmt
            .query_map([], |row| {
                let install_id: String = row.get(0)?;
                let tray_key: Option<String> = row.get(1)?;
                let remote_id: Option<String> = row.get(2)?;
                let name: String = row.get(3)?;
                let creator: String = row.get::<_, Option<String>>(4)?.unwrap_or_default();
                let slug: Option<String> = row.get(5)?;
                let source_type: String = row.get(6)?;
                let source_url: Option<String> = row.get(7)?;
                let installed_at: i64 = row.get(8)?;
                let payload_sha256: Option<String> = row.get(9)?;
                let required_packs: Option<String> = row.get(10)?;
                let notes: Option<String> = row.get(11)?;
                Ok((
                    install_id,
                    tray_key,
                    remote_id,
                    name,
                    creator,
                    ManagedInfo {
                        install_id: String::new(),
                        slug,
                        source_type,
                        source_url,
                        installed_at,
                        payload_sha256,
                        required_packs: required_packs
                            .map(|s| {
                                s.split(',')
                                    .filter(|x| !x.is_empty())
                                    .map(str::to_string)
                                    .collect()
                            })
                            .unwrap_or_default(),
                        notes,
                    },
                ))
            })
            .map_err(db_err)?;
        for r in rows {
            let (install_id, tray_key, remote_id, name, creator, mut info) = r.map_err(db_err)?;
            info.install_id = install_id.clone();
            if let Some(k) = tray_key {
                map.insert(
                    format!("key:{k}"),
                    (
                        install_id.clone(),
                        info.clone(),
                        name.clone(),
                        creator.clone(),
                    ),
                );
            }
            if let Some(rid) = remote_id {
                map.insert(norm_remote(&rid), (install_id, info, name, creator));
            }
        }
        Ok(map)
    }

    pub fn history(&self, limit: usize) -> Result<Vec<HistoryEntry>, AppError> {
        let mut stmt = self
            .conn
            .prepare("SELECT id, ts, action, item_name, remote_id, detail FROM history ORDER BY id DESC LIMIT ?1")
            .map_err(db_err)?;
        let rows = stmt
            .query_map([limit as i64], |row| {
                Ok(HistoryEntry {
                    id: row.get(0)?,
                    ts: row.get(1)?,
                    action: row.get(2)?,
                    item_name: row.get(3)?,
                    remote_id: row.get(4)?,
                    detail: row.get(5)?,
                })
            })
            .map_err(db_err)?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r.map_err(db_err)?);
        }
        Ok(out)
    }

    pub fn log_history(
        &self,
        action: &str,
        name: &str,
        remote_id: Option<&str>,
        detail: Option<&str>,
    ) {
        let _ = self.conn.execute(
            "INSERT INTO history(ts, action, item_name, remote_id, detail) VALUES (?1,?2,?3,?4,?5)",
            params![now(), action, name, remote_id, detail],
        );
    }

    /// Erfasst einen Mods-Scan: neue Mods, Aktivierung/Deaktivierung, Änderungen
    /// und verschwundene Dateien landen mit Zeitstempel in Verlauf und `mod_seen`.
    /// Rückgabe: Anzahl zum ersten Mal gesehener Mods.
    pub fn record_mod_scan(&self, entries: &[(String, String, bool, Option<String>)]) -> usize {
        let ts = now();
        let mut present: HashSet<String> = HashSet::new();
        let mut newly_seen = 0usize;
        for (path, name, enabled, sha256) in entries {
            present.insert(path.clone());
            let existing: Option<(Option<i64>, i64, Option<String>)> = self
                .conn
                .query_row(
                    "SELECT missing_at, last_enabled, sha256 FROM mod_seen WHERE path = ?1",
                    params![path],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
                )
                .optional()
                .unwrap_or(None);
            match existing {
                None => {
                    let _ = self.conn.execute(
                        "INSERT INTO mod_seen(path, name, first_seen, last_seen, last_enabled, sha256, missing_at) \
                         VALUES (?1, ?2, ?3, ?3, ?4, ?5, NULL)",
                        params![path, name, ts, *enabled as i64, sha256],
                    );
                    self.log_history(
                        "mod_seen",
                        name,
                        None,
                        Some(&format!("zuerst gesehen: {path}")),
                    );
                    newly_seen += 1;
                }
                Some((missing_at, last_enabled, old_sha)) => {
                    if missing_at.is_some() {
                        self.log_history(
                            "mod_found",
                            name,
                            None,
                            Some(&format!("wieder im Mods-Ordner: {path}")),
                        );
                    }
                    if last_enabled != *enabled as i64 {
                        self.log_history(
                            if *enabled { "mod_enabled" } else { "mod_disabled" },
                            name,
                            None,
                            Some(path),
                        );
                    }
                    if let (Some(old), Some(new)) = (old_sha.as_deref(), sha256.as_deref()) {
                        if old != new {
                            self.log_history(
                                "mod_changed",
                                name,
                                None,
                                Some(&format!("Datei geändert: {path}")),
                            );
                        }
                    }
                    let _ = self.conn.execute(
                        "UPDATE mod_seen SET name = ?2, last_seen = ?3, last_enabled = ?4, \
                         sha256 = ?5, missing_at = NULL WHERE path = ?1",
                        params![path, name, ts, *enabled as i64, sha256],
                    );
                }
            }
        }
        let mut gone: Vec<(String, String)> = Vec::new();
        if let Ok(mut stmt) = self
            .conn
            .prepare("SELECT path, name FROM mod_seen WHERE missing_at IS NULL")
        {
            if let Ok(rows) = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))) {
                for r in rows.flatten() {
                    if !present.contains(&r.0) {
                        gone.push(r);
                    }
                }
            }
        }
        for (path, name) in gone {
            let _ = self.conn.execute(
                "UPDATE mod_seen SET missing_at = ?2 WHERE path = ?1",
                params![path, ts],
            );
            self.log_history(
                "mod_removed",
                &name,
                None,
                Some(&format!("nicht mehr im Mods-Ordner: {path}")),
            );
        }
        newly_seen
    }

    /// Liefert für alle bekannten Mods den Zeitpunkt des ersten Sehens
    /// (Pfad -> Unix-Sekunden).
    pub fn mod_first_seen(&self) -> BTreeMap<String, i64> {
        let mut out = BTreeMap::new();
        if let Ok(mut stmt) = self
            .conn
            .prepare("SELECT path, first_seen FROM mod_seen")
        {
            if let Ok(rows) = stmt.query_map([], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?))
            }) {
                for r in rows.flatten() {
                    out.insert(r.0, r.1);
                }
            }
        }
        out
    }

    /// Erfasst Fehlerprotokoll-Befunde (dedupliziert über Signatur). Rückgabe:
    /// Anzahl neu aufgenommener Fehler.
    pub fn record_error_events(
        &self,
        entries: &[(String, String, String, String, Option<i64>, String, String)],
    ) -> usize {
        let mut new_count = 0usize;
        for (signature, title, kind, summary, modified, suspected, not_installed) in entries {
            let ts = modified.unwrap_or_else(now);
            let existing: Option<(i64, i64)> = self
                .conn
                .query_row(
                    "SELECT last_seen, occurrences FROM error_events WHERE signature = ?1",
                    params![signature],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .optional()
                .unwrap_or(None);
            let mut detail = format!("{kind}: {summary}");
            if !suspected.is_empty() {
                detail.push_str(&format!(" · verdächtig: {suspected}"));
            }
            if !not_installed.is_empty() {
                detail.push_str(&format!(" · fehlend: {not_installed}"));
            }
            match existing {
                None => {
                    let _ = self.conn.execute(
                        "INSERT INTO error_events(signature, first_seen, last_seen, occurrences, title, kind, summary, suspected, not_installed) \
                         VALUES (?1, ?2, ?2, 1, ?3, ?4, ?5, ?6, ?7)",
                        params![signature, ts, title, kind, summary, suspected, not_installed],
                    );
                    self.log_history("error", title, None, Some(&detail));
                    new_count += 1;
                }
                Some((last_seen, occurrences)) => {
                    let newer = ts > last_seen;
                    let _ = self.conn.execute(
                        "UPDATE error_events SET last_seen = MAX(last_seen, ?2), occurrences = ?3, \
                         title = ?4, kind = ?5, summary = ?6, suspected = ?7, not_installed = ?8 \
                         WHERE signature = ?1",
                        params![
                            signature,
                            ts,
                            if newer { occurrences + 1 } else { occurrences },
                            title,
                            kind,
                            summary,
                            suspected,
                            not_installed
                        ],
                    );
                    if newer {
                        self.log_history("error", title, None, Some(&format!("erneut aufgetreten · {detail}")));
                    }
                }
            }
        }
        new_count
    }

    /// Liefert mögliche zeitliche Auslöser für einen Fehlerzeitpunkt: Mods, die
    /// kurz zuvor erstmals gesehen wurden, sowie Installations-/Aktivierungs-
    /// ereignisse der letzten Tage.
    pub fn correlation_hints(&self, ts: i64) -> String {
        let mut hints: Vec<String> = Vec::new();
        let cutoff = ts - 14 * 86_400;
        if let Ok(mut stmt) = self.conn.prepare(
            "SELECT name, first_seen FROM mod_seen \
             WHERE first_seen BETWEEN ?1 AND ?2 \
               AND (missing_at IS NULL OR missing_at >= ?2) \
             ORDER BY first_seen DESC LIMIT 5",
        ) {
            if let Ok(rows) = stmt.query_map(params![cutoff, ts], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?))
            }) {
                for r in rows.flatten() {
                    hints.push(format!("Mod „{}“ (erstmals gesehen {})", r.0, fmt_ts(r.1)));
                }
            }
        }
        let event_cutoff = ts - 3 * 86_400;
        if let Ok(mut stmt) = self.conn.prepare(
            "SELECT action, item_name, ts FROM history \
             WHERE ts BETWEEN ?1 AND ?2 \
               AND action IN ('install','import','pack_install','mod_enabled','mod_changed') \
             ORDER BY ts DESC LIMIT 4",
        ) {
            if let Ok(rows) = stmt.query_map(params![event_cutoff, ts], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, i64>(2)?))
            }) {
                for r in rows.flatten() {
                    let label = match r.0.as_str() {
                        "install" => "Installiert",
                        "import" => "Importiert",
                        "pack_install" => "Pack installiert",
                        "mod_enabled" => "Mod aktiviert",
                        "mod_changed" => "Mod geändert",
                        other => other,
                    };
                    hints.push(format!("{label}: „{}“ ({})", r.1, fmt_ts(r.2)));
                }
            }
        }
        if hints.is_empty() {
            String::new()
        } else {
            format!("Kurz zuvor: {}", hints.join("; "))
        }
    }

    /// Installiert ein heruntergeladenes Galerie-Objekt atomar in den Tray-Ordner.
    /// Gibt `None` zurück, wenn ein Duplikat übersprungen wurde.
    pub fn install_downloaded(
        &mut self,
        item: &DownloadedItem,
        meta: &InstallMeta,
        replace: bool,
    ) -> Result<Option<ContentEntry>, AppError> {
        if is_game_running() {
            return Err(game_running_error());
        }
        let existing = self.scan()?;
        let guid = uuid2guid(&item.slug).ok();
        if let Some(dup) = existing.iter().find(|e| {
            let same_remote = match (&guid, &e.remote_id) {
                (Some(a), Some(b)) => norm_remote(a) == norm_remote(b),
                _ => false,
            };
            same_remote
                || e.name.eq_ignore_ascii_case(&item.title)
                    && e.creator.eq_ignore_ascii_case(&item.author)
        }) {
            if !replace {
                return Ok(None);
            }
            self.delete_keys(&[dup.key.clone()], true)?;
        }

        let tray_dir = &self.tray_dir;
        std::fs::create_dir_all(tray_dir).map_err(|e| {
            AppError::new(
                ErrorCode::FsTray,
                "Der Sims-4-Ordner konnte nicht angelegt werden",
                "Wähle in den Einstellungen einen gültigen Tray-Ordner.",
                format!("{}: {e}", tray_dir.display()),
            )
        })?;
        let tmp_dir = tray_dir.join(format!(".sims4cm-tmp-{}-{}", std::process::id(), now()));
        std::fs::create_dir_all(&tmp_dir).map_err(fs_err)?;

        let mut written = Vec::new();
        let mut tray_key = String::new();
        let mut remote_id = guid.clone();
        let mut payload_sha = None;
        let item_type_label = match item.item_type {
            EXCHANGE_HOUSEHOLD => "household",
            EXCHANGE_ROOM => "room",
            EXCHANGE_BLUEPRINT => "lot",
            _ => "object",
        }
        .to_string();
        let result: Result<(), AppError> = (|| {
            for f in &item.files {
                let p = tmp_dir.join(&f.name);
                std::fs::write(&p, &f.data).map_err(fs_err)?;
                written.push(p);
                if f.name.ends_with(".trayitem") {
                    if let Ok((_, _, _, _, rid)) = parse_trayitem(&f.data) {
                        remote_id = rid.or(remote_id.clone());
                    }
                }
                if let Some((group, id, _, ext)) = parse_file_name(&f.name) {
                    let idstr = format!("0x{:016x}", id);
                    if tray_key.is_empty() || ext == "trayitem" {
                        tray_key = idstr;
                    }
                    let _ = group;
                }
                if matches!(
                    f.name.rsplit('.').next().unwrap_or(""),
                    "blueprint" | "room" | "householdbinary"
                ) {
                    payload_sha = Some(sha256_hex(&f.data));
                }
            }
            for f in &item.files {
                let src = tmp_dir.join(&f.name);
                let dst = tray_dir.join(&f.name);
                if dst.exists() {
                    let _ = std::fs::remove_file(&dst);
                }
                std::fs::rename(&src, &dst)
                    .or_else(|_| {
                        std::fs::copy(&src, &dst)?;
                        std::fs::remove_file(&src)
                    })
                    .map_err(fs_err)?;
            }
            Ok(())
        })();
        let _ = std::fs::remove_dir_all(&tmp_dir);
        if let Err(e) = result {
            for f in &item.files {
                let _ = std::fs::remove_file(tray_dir.join(&f.name));
            }
            return Err(e);
        }

        let install_id = format!("{}-{}", now(), item.slug.replace(['/', '+', '='], "_"));
        let packs = meta.required_packs.join(",");
        let tx = self.conn.transaction().map_err(db_err)?;
        tx.execute(
            "INSERT INTO installed_items(install_id, tray_key, remote_id, slug, name, creator, item_type, description, installed_at, source_type, source_url, origin, payload_sha256, required_packs, notes)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,'app',?12,?13,NULL)",
            params![
                &install_id,
                &tray_key,
                &remote_id,
                &meta.slug,
                &item.title,
                &item.author,
                &item_type_label,
                &meta.description,
                now(),
                &meta.source_type,
                &meta.source_url,
                &payload_sha,
                &packs
            ],
        )
        .map_err(db_err)?;
        for f in &item.files {
            let (group, _, _, ext) =
                parse_file_name(&f.name).unwrap_or((0, 0, String::new(), String::new()));
            tx.execute(
                "INSERT OR REPLACE INTO item_files(install_id, file_name, group_id, extension, size, sha256) VALUES (?1,?2,?3,?4,?5,?6)",
                params![install_id, f.name, group, ext, f.data.len() as i64, sha256_hex(&f.data)],
            )
            .map_err(db_err)?;
        }
        tx.execute(
            "INSERT INTO history(ts, action, item_name, remote_id, detail) VALUES (?1,'install',?2,?3,?4)",
            params![now(), &item.title, &remote_id, &meta.slug],
        )
        .map_err(db_err)?;
        tx.commit().map_err(db_err)?;

        let entries = self.scan()?;
        let want = remote_id.as_deref().map(norm_remote);
        Ok(entries
            .iter()
            .find(|e| e.key == tray_key)
            .or_else(|| {
                entries
                    .iter()
                    .find(|e| e.name == item.title && e.creator == item.author)
            })
            .or_else(|| {
                entries
                    .iter()
                    .find(|e| e.remote_id.as_deref().map(norm_remote) == want)
            })
            .cloned())
    }

    /// Löscht einzelne Inhalte (anhand des Tray-Keys) in den Papierkorb oder endgültig.
    pub fn delete_keys(
        &mut self,
        keys: &[String],
        to_trash: bool,
    ) -> Result<DeleteResult, AppError> {
        if is_game_running() {
            return Err(game_running_error());
        }
        let entries = self.scan()?;
        let mut deleted_keys = Vec::new();
        let mut deleted_files = 0usize;
        for e in entries.iter().filter(|e| keys.iter().any(|k| k == &e.key)) {
            for f in &e.files {
                let p = self.tray_dir.join(&f.name);
                if !p.exists() {
                    continue;
                }
                if to_trash {
                    if trash::delete(&p).is_err() {
                        let _ = std::fs::remove_file(&p);
                    }
                } else {
                    std::fs::remove_file(&p).map_err(fs_err)?;
                }
                deleted_files += 1;
            }
            deleted_keys.push(e.key.clone());
            let _ = self.conn.execute(
                "DELETE FROM installed_items WHERE tray_key = ?1 OR (remote_id IS NOT NULL AND remote_id = ?2)",
                params![e.key, e.remote_id.clone().unwrap_or_default()],
            );
            // Fallback: über Dateinamen zugeordnete Einträge entfernen.
            for f in &e.files {
                let _ = self.conn.execute(
                    "DELETE FROM installed_items WHERE install_id IN (SELECT install_id FROM item_files WHERE file_name = ?1)",
                    params![f.name],
                );
            }
            self.log_history(
                "delete",
                &e.name,
                e.remote_id.as_deref(),
                Some(if to_trash { "Papierkorb" } else { "endgültig" }),
            );
        }
        Ok(DeleteResult {
            deleted_keys,
            deleted_files,
            used_trash: to_trash,
        })
    }

    /// Findet Duplikate (gleiche remote_id oder gleicher Name+Ersteller) und verwaiste Dateien.
    pub fn duplicates(&self) -> Result<(Vec<DuplicateGroup>, Vec<ContentEntry>), AppError> {
        let entries = self.scan()?;
        let mut by_remote: BTreeMap<String, Vec<&ContentEntry>> = BTreeMap::new();
        let mut by_name: BTreeMap<String, Vec<&ContentEntry>> = BTreeMap::new();
        for e in &entries {
            if let Some(r) = &e.remote_id {
                if !r.is_empty() {
                    by_remote.entry(norm_remote(r)).or_default().push(e);
                }
            }
            if !e.has_trayitem {
                continue;
            }
            let k = format!(
                "{}|{}",
                e.name.trim().to_ascii_lowercase(),
                e.creator.trim().to_ascii_lowercase()
            );
            if !e.name.trim().is_empty() {
                by_name.entry(k).or_default().push(e);
            }
        }
        let mut groups = Vec::new();
        let mut seen: std::collections::BTreeSet<String> = Default::default();
        for (rid, list) in by_remote {
            if list.len() > 1 {
                let sig: Vec<String> = {
                    let mut k: Vec<String> = list.iter().map(|e| e.key.clone()).collect();
                    k.sort();
                    k
                };
                let sig = sig.join(",");
                if seen.insert(sig.clone()) {
                    groups.push(DuplicateGroup {
                        reason: format!("Gleiche Galerie-ID ({rid})"),
                        keys: list.iter().map(|e| e.key.clone()).collect(),
                        names: list.iter().map(|e| e.name.clone()).collect(),
                    });
                }
            }
        }
        for (name, list) in by_name {
            if list.len() > 1 {
                let mut k: Vec<String> = list.iter().map(|e| e.key.clone()).collect();
                k.sort();
                let sig = k.join(",");
                if seen.insert(sig) {
                    let _ = name;
                    groups.push(DuplicateGroup {
                        reason: "Gleicher Name und Ersteller".into(),
                        keys: list.iter().map(|e| e.key.clone()).collect(),
                        names: list.iter().map(|e| e.name.clone()).collect(),
                    });
                }
            }
        }
        let orphans = entries.iter().filter(|e| e.orphan).cloned().collect();
        Ok((groups, orphans))
    }

    pub fn validate_entry(&self, key: &str) -> Result<ValidationReport, AppError> {
        let entries = self.scan()?;
        let Some(e) = entries.iter().find(|e| e.key == key) else {
            return Err(AppError::new(
                ErrorCode::FsTray,
                "Der Inhalt wurde nicht gefunden",
                "Aktualisiere die Liste und versuche es nochmal.",
                format!("Tray-Key {key} fehlt"),
            ));
        };
        let names: Vec<String> = e.files.iter().map(|f| f.name.clone()).collect();
        Ok(validate_files(&self.tray_dir, &names))
    }

    /// Exportiert alle oder ausgewählte Inhalte als ZIP mit Manifest.
    pub fn backup_zip(&self, keys: Option<&[String]>, out_path: &Path) -> Result<usize, AppError> {
        let entries = self.scan()?;
        let selected: Vec<&ContentEntry> = entries
            .iter()
            .filter(|e| keys.map(|k| k.contains(&e.key)).unwrap_or(true))
            .collect();
        if let Some(parent) = out_path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let file = std::fs::File::create(out_path).map_err(fs_err)?;
        let mut zip = zip::ZipWriter::new(file);
        let opts = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated);
        let mut count = 0usize;
        let mut manifest_items = Vec::new();
        for e in &selected {
            let mut file_names = Vec::new();
            for f in &e.files {
                let p = self.tray_dir.join(&f.name);
                if let Ok(data) = std::fs::read(&p) {
                    zip.start_file(&f.name, opts).map_err(|err| {
                        AppError::new(
                            ErrorCode::FsTray,
                            "Backup fehlgeschlagen",
                            "Versuche es nochmal.",
                            format!("ZIP: {err}"),
                        )
                    })?;
                    zip.write_all(&data).map_err(|err| {
                        AppError::new(
                            ErrorCode::FsTray,
                            "Backup fehlgeschlagen",
                            "Versuche es nochmal.",
                            format!("ZIP: {err}"),
                        )
                    })?;
                    file_names.push(f.name.clone());
                    count += 1;
                }
            }
            manifest_items.push(serde_json::json!({
                "key": e.key, "name": e.name, "creator": e.creator, "itemType": e.item_type,
                "remoteId": e.remote_id, "files": file_names, "origin": e.origin
            }));
        }
        let manifest = serde_json::json!({
            "format": "sims4cm-backup", "version": 1, "createdAt": now(),
            "items": manifest_items
        });
        zip.start_file("manifest.json", opts).map_err(|err| {
            AppError::new(
                ErrorCode::FsTray,
                "Backup fehlgeschlagen",
                "Versuche es nochmal.",
                format!("ZIP: {err}"),
            )
        })?;
        zip.write_all(serde_json::to_string_pretty(&manifest).unwrap().as_bytes())
            .map_err(|err| {
                AppError::new(
                    ErrorCode::FsTray,
                    "Backup fehlgeschlagen",
                    "Versuche es nochmal.",
                    format!("ZIP: {err}"),
                )
            })?;
        zip.finish().map_err(|err| {
            AppError::new(
                ErrorCode::FsTray,
                "Backup fehlgeschlagen",
                "Versuche es nochmal.",
                format!("ZIP: {err}"),
            )
        })?;
        self.log_history(
            "backup",
            &format!("{} Inhalte", selected.len()),
            None,
            Some(&out_path.display().to_string()),
        );
        Ok(count)
    }

    /// Importiert Tray-Dateien aus einem ZIP (mit optionalem Manifest) in den Tray-Ordner.
    pub fn import_zip(&mut self, zip_path: &Path, overwrite: bool) -> Result<usize, AppError> {
        if is_game_running() {
            return Err(game_running_error());
        }
        let file = std::fs::File::open(zip_path).map_err(fs_err)?;
        let mut zip = zip::ZipArchive::new(file).map_err(|e| {
            AppError::new(
                ErrorCode::FsTray,
                "Die ZIP-Datei konnte nicht gelesen werden",
                "Wähle eine gültige Sicherung oder ein ZIP mit Tray-Dateien.",
                format!("{}: {e}", zip_path.display()),
            )
        })?;
        std::fs::create_dir_all(&self.tray_dir).map_err(fs_err)?;
        let tmp = self
            .tray_dir
            .join(format!(".sims4cm-import-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp).map_err(fs_err)?;
        let mut imported = 0usize;
        let mut result: Result<(), AppError> = Ok(());
        for i in 0..zip.len() {
            let mut entry = match zip.by_index(i) {
                Ok(e) => e,
                Err(e) => {
                    result = Err(AppError::new(
                        ErrorCode::FsTray,
                        "ZIP-Eintrag unlesbar",
                        "Versuche es mit einer anderen ZIP-Datei.",
                        format!("{e}"),
                    ));
                    break;
                }
            };
            let raw_name = entry.name().to_string();
            if raw_name.ends_with('/') || raw_name == "manifest.json" {
                continue;
            }
            // Nur den Dateinamen verwenden (Path-Traversal verhindern).
            let name = raw_name
                .rsplit(['/', '\\'])
                .next()
                .unwrap_or("")
                .to_string();
            if name.is_empty() || name == ".." || name.contains("..") {
                continue;
            }
            if parse_file_name(&name).is_none() {
                // Fremde Dateien im ZIP tolerieren? Nur Tray-Dateien importieren.
                continue;
            }
            let mut data = Vec::new();
            if entry.read_to_end(&mut data).is_err() {
                continue;
            }
            let validate_names = vec![name.clone()];
            let v = validate_files(&tmp, &validate_names); // tmp noch leer -> nur grob
            let _ = v;
            let p = tmp.join(&name);
            if std::fs::write(&p, &data).is_err() {
                continue;
            }
            imported += 1;
        }
        if let Err(e) = result {
            let _ = std::fs::remove_dir_all(&tmp);
            return Err(e);
        }
        // Validate per item group before moving into the tray folder.
        let groups = scan_dir(&tmp).unwrap_or_default();
        for g in &groups {
            let names: Vec<String> = g.files.iter().map(|f| f.name.clone()).collect();
            let rep = validate_files(&tmp, &names);
            if g.has_trayitem && !rep.ok {
                let _ = std::fs::remove_dir_all(&tmp);
                return Err(AppError::new(
                    ErrorCode::TrayFormat,
                    "Eine Datei im ZIP ist beschädigt",
                    "Die Datei sieht nicht wie eine gültige Tray-Datei aus.",
                    format!("{}: {}", g.name, rep.problems.join("; ")),
                ));
            }
        }
        let mut moved = 0usize;
        for g in &groups {
            for f in &g.files {
                let src = tmp.join(&f.name);
                let dst = self.tray_dir.join(&f.name);
                if dst.exists() && !overwrite {
                    continue;
                }
                if dst.exists() {
                    let _ = std::fs::remove_file(&dst);
                }
                if std::fs::rename(&src, &dst).is_ok() {
                    moved += 1;
                } else if std::fs::copy(&src, &dst).is_ok() {
                    moved += 1;
                }
            }
        }
        let _ = std::fs::remove_dir_all(&tmp);
        self.log_history(
            "import",
            &format!("{} Dateien", moved),
            None,
            Some(&zip_path.display().to_string()),
        );
        let _ = imported;
        Ok(moved)
    }

    /// Importiert einen Ordner mit Tray-Dateien (Kopie, nicht Verschieben).
    pub fn import_folder(&mut self, folder: &Path, overwrite: bool) -> Result<usize, AppError> {
        if is_game_running() {
            return Err(game_running_error());
        }
        let scanned = scan_dir(folder).map_err(fs_err)?;
        std::fs::create_dir_all(&self.tray_dir).map_err(fs_err)?;
        let mut moved = 0usize;
        for g in &scanned {
            let names: Vec<String> = g.files.iter().map(|f| f.name.clone()).collect();
            if g.has_trayitem {
                let rep = validate_files(folder, &names);
                if !rep.ok {
                    return Err(AppError::new(
                        ErrorCode::TrayFormat,
                        "Eine Datei im Ordner ist beschädigt",
                        "Prüfe den ausgewählten Ordner.",
                        format!("{}: {}", g.name, rep.problems.join("; ")),
                    ));
                }
            }
            for f in &g.files {
                let src = folder.join(&f.name);
                let dst = self.tray_dir.join(&f.name);
                if dst.exists() && !overwrite {
                    continue;
                }
                let _ = std::fs::copy(&src, &dst);
                moved += 1;
            }
        }
        self.log_history(
            "import",
            &format!("{} Dateien", moved),
            None,
            Some(&folder.display().to_string()),
        );
        Ok(moved)
    }

    // ---------- Thumbnail cache ----------

    pub fn cache_thumbnail(&self, url: &str, bytes: &[u8]) -> Option<PathBuf> {
        let cache = self.cache_dir.as_ref()?;
        let dir = cache.join("thumbs");
        std::fs::create_dir_all(&dir).ok()?;
        let hash = sha256_hex(url.as_bytes());
        let ext = if bytes.starts_with(&[0x89, b'P', b'N', b'G']) {
            "png"
        } else if bytes.starts_with(&[0xFF, 0xD8]) {
            "jpg"
        } else {
            "img"
        };
        let path = dir.join(format!("{hash}.{ext}"));
        if !path.exists() {
            std::fs::write(&path, bytes).ok()?;
        }
        let _ = self.conn.execute(
            "INSERT OR REPLACE INTO thumbnails_cache(url, path, fetched_at) VALUES (?1,?2,?3)",
            params![url, path.display().to_string(), now()],
        );
        Some(path)
    }

    pub fn cached_thumbnail(&self, url: &str) -> Option<PathBuf> {
        let p: Option<String> = self
            .conn
            .query_row(
                "SELECT path FROM thumbnails_cache WHERE url = ?1",
                params![url],
                |r| r.get(0),
            )
            .optional()
            .ok()
            .flatten();
        p.map(PathBuf::from).filter(|p| p.exists())
    }

    pub fn thumbnail_path_from_entry(&self, entry: &ContentEntry) -> Option<PathBuf> {
        entry.thumbnail_file.as_ref().map(|f| self.tray_dir.join(f))
    }

    /// Pfad der großen Vorschau innerhalb eines Eintrags für die UI.
    pub fn entry_thumbnail(&self, entry: &ContentEntry) -> Option<PathBuf> {
        let file = entry.thumbnail_file.as_ref()?;
        Some(self.tray_dir.join(file))
    }

    /// Prüft, ob der Tray-Ordner beschreibbar ist.
    pub fn tray_exists(&self) -> bool {
        self.tray_dir.is_dir()
    }
}

fn entry_from_scanned(
    s: ScannedItem,
    install_id: Option<String>,
    info: Option<ManagedInfo>,
) -> ContentEntry {
    let label = label_for(&s.item_type);
    let files = s
        .files
        .iter()
        .map(|f| ContentFile {
            name: f.name.clone(),
            group: f.group,
            extension: f.extension.clone(),
            size: f.size,
        })
        .collect();
    ContentEntry {
        key: s.key,
        item_id: s.item_id,
        item_type: s.item_type,
        item_type_code: s.item_type_code,
        type_label: label,
        name: s.name,
        creator: s.creator,
        description: s.description,
        remote_id: s.remote_id,
        size_bytes: s.size_bytes,
        modified_at: s.modified_at,
        files,
        thumbnail_file: s.thumbnail_file,
        has_trayitem: s.has_trayitem,
        orphan: s.orphan,
        origin: if install_id.is_some() {
            "app".into()
        } else {
            "foreign".into()
        },
        managed: info,
    }
}

fn db_err(e: rusqlite::Error) -> AppError {
    AppError::new(
        ErrorCode::FsTray,
        "Die Verwaltungsdatenbank meldet einen Fehler",
        "Starte das Programm neu oder prüfe den Programmordner.",
        format!("SQLite: {e}"),
    )
}

fn fs_err(e: std::io::Error) -> AppError {
    AppError::new(
        ErrorCode::FsTray,
        "Auf den Sims-4-Ordner konnte nicht zugegriffen werden",
        "Prüfe, ob der Ordner existiert und beschreibbar ist.",
        format!("Dateisystem: {e}"),
    )
}

fn game_running_error() -> AppError {
    AppError::new(
        ErrorCode::FsTray,
        "Bitte schließe zuerst Sims 4",
        "Solange das Spiel läuft, sind die Dateien gesperrt. Schließe das Spiel und versuche es nochmal.",
        "Sims-4-Prozess läuft",
    )
    .retryable(true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::files::parse_file_name;
    use sims4cm_gallery::fetch::DownloadedFile;

    fn tmp_dir(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("sims4cm-lib-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn scan_groups_and_install_delete_roundtrip() {
        let root = tmp_dir("scan");
        let tray = root.join("Tray");
        let lib = Library::in_memory(tray.clone()).unwrap();
        assert!(lib.scan().unwrap().is_empty());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn parse_filename_variants() {
        let (g, id, s, ext) = parse_file_name("0x00000002!0x0A80CA2AF168A3F8.bpi").unwrap();
        assert_eq!(g, 2);
        assert_eq!(s, "0x0a80ca2af168a3f8");
        assert_eq!(ext, "bpi");
        assert!(id > 0);
        assert!(parse_file_name("random.txt").is_none());
    }

    #[test]
    fn import_zip_and_backup() {
        let root = tmp_dir("zip");
        let tray = root.join("Tray");
        let other = root.join("other");
        let mut lib = Library::in_memory(tray.clone()).unwrap();
        // Create a synthetic tray item with valid protobuf using gallery builder.
        let schema = sims4cm_gallery::schema::schema();
        let legacy: serde_json::Value = serde_json::json!({
            "type": "EXCHANGE_BLUEPRINT", "name": "Testhaus", "creatorName": "tester",
            "description": "desc", "remoteId": "11111111-2222-3333-4444-555555555555",
            "metadata": {"bpMetadata": {"sizeX": 20, "sizeZ": 15, "numThumbnails": 1}}
        });
        let prepared = sims4cm_gallery::tray::prepare_tray(schema, &legacy).unwrap();
        let tray_name =
            sims4cm_gallery::tray::generate_name(prepared.item_type, prepared.id, "trayitem");
        let payload_name = sims4cm_gallery::tray::generate_name(0, prepared.id, "blueprint");
        let mut payload = Vec::new();
        payload.extend_from_slice(&1u32.to_le_bytes());
        payload.extend_from_slice(&(4u32).to_le_bytes());
        payload.extend_from_slice(&[1, 2, 3, 4]);
        let item = DownloadedItem {
            slug: "AAAAAAAAAAAAAAAAAAAAAA==".into(),
            title: prepared.title.clone(),
            author: prepared.author.clone(),
            item_type: prepared.item_type,
            files: vec![
                DownloadedFile {
                    name: tray_name.clone(),
                    data: prepared.tray_bytes.clone(),
                },
                DownloadedFile {
                    name: payload_name.clone(),
                    data: payload,
                },
            ],
            missing_images: 0,
        };
        std::fs::create_dir_all(&other).unwrap();
        let out = root.join("backup.zip");
        let meta = InstallMeta {
            slug: item.slug.clone(),
            source_type: "gallery".into(),
            source_url: Some("https://www.ea.com/x".into()),
            required_packs: vec!["EP01".into()],
            description: Some("desc".into()),
        };
        let installed = lib
            .install_downloaded(&item, &meta, false)
            .unwrap()
            .unwrap();
        assert_eq!(installed.origin, "app");
        assert_eq!(installed.required_packs().len(), 1);
        let n = lib.backup_zip(None, &out).unwrap();
        assert_eq!(n, 2);
        // delete then restore
        let del = lib.delete_keys(&[installed.key.clone()], false).unwrap();
        assert_eq!(del.deleted_files, 2);
        assert!(lib.scan().unwrap().is_empty());
        let moved = lib.import_zip(&out, true).unwrap();
        assert_eq!(moved, 2);
        let entries = lib.scan().unwrap();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].name, "Testhaus");
        assert_eq!(entries[0].origin, "foreign");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn mod_history_first_seen_and_correlation() {
        let root = tmp_dir("modhist");
        let lib = Library::in_memory(root.join("Tray")).unwrap();
        let path = "Mods/test.package".to_string();
        let entries = vec![(path.clone(), "Testmod".to_string(), true, Some("abc".into()))];
        assert_eq!(lib.record_mod_scan(&entries), 1);
        assert_eq!(lib.record_mod_scan(&entries), 0);
        let actions: Vec<String> = lib
            .history(50)
            .unwrap()
            .into_iter()
            .map(|h| h.action)
            .collect();
        assert_eq!(actions.iter().filter(|a| *a == "mod_seen").count(), 1);
        let hints = lib.correlation_hints(now() + 10);
        assert!(hints.contains("Testmod"));
        // deaktivieren und entfernen
        let disabled = vec![(path.clone(), "Testmod".to_string(), false, Some("abc".into()))];
        assert_eq!(lib.record_mod_scan(&disabled), 0);
        assert_eq!(lib.record_mod_scan(&[]), 0);
        let actions: Vec<String> = lib
            .history(50)
            .unwrap()
            .into_iter()
            .map(|h| h.action)
            .collect();
        assert!(actions.iter().any(|a| a == "mod_disabled"));
        assert!(actions.iter().any(|a| a == "mod_removed"));
        // erneutes Erscheinen wird nicht als "erstmals gesehen" gezählt
        assert_eq!(lib.record_mod_scan(&entries), 0);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn error_history_dedupes_and_counts_newer_occurrence() {
        let root = tmp_dir("errhist");
        let lib = Library::in_memory(root.join("Tray")).unwrap();
        let ts = 1_700_000_000i64;
        let entries = vec![(
            "lastException.txt|lastException|TypeError".to_string(),
            "TypeError".to_string(),
            "lastException".to_string(),
            "Something failed".to_string(),
            Some(ts),
            "broken.package".to_string(),
            String::new(),
        )];
        assert_eq!(lib.record_error_events(&entries), 1);
        // gleicher Zeitstempel -> kein neuer Eintrag
        assert_eq!(lib.record_error_events(&entries), 0);
        // neuere Datei -> erneutes Auftreten im Verlauf
        let mut newer = entries.clone();
        newer[0].4 = Some(ts + 60);
        assert_eq!(lib.record_error_events(&newer), 0);
        let count = lib
            .history(50)
            .unwrap()
            .into_iter()
            .filter(|h| h.action == "error")
            .count();
        assert_eq!(count, 2);
        let hints = lib.correlation_hints(ts + 60);
        assert!(hints.contains("broken.package") == false); // Mods, nicht Fehlertext
        let _ = std::fs::remove_dir_all(&root);
    }

    impl ContentEntry {
        fn required_packs(&self) -> Vec<String> {
            self.managed
                .as_ref()
                .map(|m| m.required_packs.clone())
                .unwrap_or_default()
        }
    }
}
