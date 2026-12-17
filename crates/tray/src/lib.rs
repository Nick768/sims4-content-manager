//! Tray-Dateien: Builder-Ergebnisse installieren, verwalten, löschen, sichern.

pub mod files;
pub mod library;

pub use files::{
    parse_file_name, parse_trayitem, scan_dir, sha256_hex, validate_files, ScannedItem, TrayFile,
    ValidationReport,
};
pub use library::{
    is_game_running, ContentEntry, ContentFile, DeleteResult, DuplicateGroup, HistoryEntry,
    InstallMeta, Library, ManagedInfo,
};
