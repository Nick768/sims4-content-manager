//! Einfache, rotierende Logdatei (deutsch, mit Zeitstempel und Fehlercodes).
//! Keine Tokens, keine Zugangsdaten. Fehler beim Schreiben werden ignoriert,
//! damit Logging niemals eine Aktion blockiert.

use std::fs::OpenOptions;
use std::io::Write;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

const MAX_LOG_BYTES: u64 = 1_000_000;

fn timestamp_utc() -> String {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    // Civil date from Unix seconds (Howard Hinnant's algorithm), UTC.
    let days = (secs / 86_400) as i64;
    let rem = secs % 86_400;
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}Z",
        y,
        m,
        d,
        rem / 3600,
        (rem % 3600) / 60,
        rem % 60
    )
}

fn log_path(logs_dir: &Path) -> std::path::PathBuf {
    logs_dir.join("sims4cm.log")
}

/// Schreibt eine Zeile ins Log und rotiert bei > 1 MB nach `sims4cm.log.1`.
pub fn append_log(logs_dir: &Path, level: &str, message: &str) {
    let _ = std::fs::create_dir_all(logs_dir);
    let path = log_path(logs_dir);
    if let Ok(meta) = std::fs::metadata(&path) {
        if meta.len() > MAX_LOG_BYTES {
            let old = logs_dir.join("sims4cm.log.1");
            let _ = std::fs::remove_file(&old);
            let _ = std::fs::rename(&path, &old);
        }
    }
    if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(&path) {
        let line = format!("{} [{}] {}\n", timestamp_utc(), level, message);
        let _ = f.write_all(line.as_bytes());
    }
}

/// Pfad der aktuellen Logdatei (für Diagnose-UI / „Logordner öffnen“).
pub fn current_log_path(logs_dir: &Path) -> std::path::PathBuf {
    log_path(logs_dir)
}

/// Installiert einen globalen Panic-Hook, der Abstürze (auch bei verstecktem
/// Konsolenfenster) in die Logdatei schreibt.
pub fn install_panic_logger(logs_dir: &Path) {
    let dir = logs_dir.to_path_buf();
    std::panic::set_hook(Box::new(move |info| {
        let msg = info
            .payload()
            .downcast_ref::<&str>()
            .map(|s| s.to_string())
            .or_else(|| info.payload().downcast_ref::<String>().cloned())
            .unwrap_or_else(|| "unbekannter Panic".to_string());
        let location = info
            .location()
            .map(|l| format!("{}:{}:{}", l.file(), l.line(), l.column()))
            .unwrap_or_else(|| "unbekannte Stelle".to_string());
        append_log(
            &dir,
            "PANIC",
            &format!("Programm-Absturz: {msg} ({location})"),
        );
    }));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_and_reads_log_line() {
        let dir = std::env::temp_dir().join(format!("sims4cm-log-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        append_log(&dir, "INFO", "Hallo Welt");
        let text = std::fs::read_to_string(current_log_path(&dir)).unwrap();
        assert!(text.contains("[INFO] Hallo Welt"));
        assert!(text.contains("T"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
