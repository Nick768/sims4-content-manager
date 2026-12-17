//! Local, source-free diagnostics:
//! - mods folder scanner (file validation, duplicates, layout warnings, actions)
//! - game error log analyzer correlated with installed mods

pub mod logs;
pub mod mods;

pub use logs::{analyze_logs, LogAnalysis, LogFinding};
pub use mods::{
    delete_mods, mod_label, scan_mods, toggle_mod, DeleteReport, DuplicateGroup, ModEntry,
    ModScan, ModSummary, NameConflict,
};
