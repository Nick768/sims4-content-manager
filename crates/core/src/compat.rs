//! Compatibility warnings: installed game version / packs vs. a gallery item.
//!
//! The pack -> minimum game version table (`data/pack_versions.json`) is data,
//! not code, so it can be updated without a new build. When the table is empty
//! the checker still warns about missing packs and about items that are newer
//! than the installed game version's release date.

use crate::game::{GameInfo, GameVersion};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::Path;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct PackTable {
    #[serde(default)]
    pub latest_known: Option<LatestKnown>,
    #[serde(default)]
    pub packs: BTreeMap<String, PackRequirement>,
    /// Known game version release dates, used to estimate whether an item is
    /// newer than the installed game. Unix milliseconds.
    #[serde(default)]
    pub versions: Vec<VersionRelease>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LatestKnown {
    pub version: String,
    #[serde(default)]
    pub date: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PackRequirement {
    #[serde(default)]
    pub display_name: Option<String>,
    /// Minimum game version that ships this pack, e.g. "1.110.289.1020".
    #[serde(default)]
    pub min_version: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VersionRelease {
    pub version: String,
    /// Release date of the patch, unix milliseconds.
    pub date: i64,
}

impl PackTable {
    pub fn load(path: &Path) -> Result<Self, String> {
        let text = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
        serde_json::from_str(&text).map_err(|e| e.to_string())
    }

    pub fn load_or_default(path: &Path) -> Self {
        Self::load(path).unwrap_or_default()
    }

    pub fn installed_version_release(&self, installed: &GameVersion) -> Option<i64> {
        self.versions
            .iter()
            .filter_map(|v| {
                GameVersion::parse(&v.version)
                    .map(|gv| (gv, v.date))
            })
            .filter(|(gv, _)| gv.core_ord() <= installed.core_ord())
            .max_by_key(|(gv, _)| gv.core_ord())
            .map(|(_, d)| d)
    }

    pub fn min_version_for_pack(&self, code: &str) -> Option<GameVersion> {
        self.packs
            .get(&code.to_uppercase())
            .and_then(|p| p.min_version.as_deref())
            .and_then(GameVersion::parse)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum Severity {
    /// Context only; does not imply incompatibility.
    Info,
    /// Likely incomplete/incorrect; user should reconsider.
    Warning,
    /// Known requirement is not met (e.g. pack requires newer version).
    RequiresNewerVersion,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CompatibilityWarning {
    pub severity: Severity,
    pub code: String,
    pub title: String,
    pub message: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct RequiredPack {
    #[serde(rename = "packCode")]
    pub pack_code: String,
    #[serde(rename = "displayName", default)]
    pub display_name: String,
}

#[derive(Debug, Clone, Default)]
pub struct ItemCompatibilityInput {
    pub required_packs: Vec<RequiredPack>,
    /// Creation/upload timestamp of the item, unix milliseconds (if known).
    pub item_timestamp: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CompatibilityReport {
    pub game_version: Option<String>,
    pub game_version_source: Option<String>,
    pub game_install_dir: Option<String>,
    pub installed_packs: Vec<String>,
    pub warnings: Vec<CompatibilityWarning>,
    pub has_blocking_hint: bool,
}

impl CompatibilityReport {
    /// True when at least one requirement is known not to be met.
    pub fn requires_newer_version(&self) -> bool {
        self.warnings
            .iter()
            .any(|w| w.severity == Severity::RequiresNewerVersion)
    }

    /// Short headline for the detail pane / install dialog.
    pub fn headline(&self) -> Option<String> {
        let w = self
            .warnings
            .iter()
            .find(|w| w.severity == Severity::RequiresNewerVersion)
            .or_else(|| {
                self.warnings
                    .iter()
                    .find(|w| w.severity == Severity::Warning)
            })?;
        Some(w.title.clone())
    }
}

pub fn check_item(
    input: &ItemCompatibilityInput,
    game: &GameInfo,
    table: &PackTable,
) -> CompatibilityReport {
    let mut warnings = Vec::new();
    let installed = game.version.clone();
    let installed_packs: Vec<String> = game
        .packs
        .iter()
        .map(|p| p.to_uppercase())
        .collect();
    let can_check_packs = game.install_dir.is_some();

    if installed.is_none() {
        warnings.push(CompatibilityWarning {
            severity: Severity::Info,
            code: "version-unknown".into(),
            title: "Spielversion unbekannt".into(),
            message: "Die installierte Spielversion konnte nicht ermittelt werden. Ob dieses Objekt eine neuere Version benötigt, kann daher nicht geprüft werden.".into(),
            detail: Some(
                "Die Version lässt sich in den Einstellungen manuell eintragen (Hauptmenü des Spiels unten links).".into(),
            ),
        });
    }

    // Missing packs.
    if can_check_packs && !input.required_packs.is_empty() {
        let missing: Vec<&RequiredPack> = input
            .required_packs
            .iter()
            .filter(|p| !installed_packs.contains(&p.pack_code.to_uppercase()))
            .collect();
        if !missing.is_empty() {
            let names = missing
                .iter()
                .map(|p| {
                    if p.display_name.is_empty() {
                        p.pack_code.clone()
                    } else {
                        format!("{} ({})", p.display_name, p.pack_code)
                    }
                })
                .collect::<Vec<_>>()
                .join(", ");
            warnings.push(CompatibilityWarning {
                severity: Severity::Warning,
                code: "missing-packs".into(),
                title: format!("Benötigte Packs fehlen ({})", missing.len()),
                message: format!(
                    "Dieses Objekt verwendet Inhalte aus Packs, die nicht (oder nicht erkannt) installiert sind: {names}."
                ),
                detail: Some(
                    "Fehlende Packs werden im Spiel durch Platzhalter ersetzt oder das Objekt lädt unvollständig. Bei Installationen können Packs auch anders eingebunden sein als im Ordner Game/Bin/Packs.".into(),
                ),
            });
        }
    }

    // Pack requires newer game version.
    if let Some(inst) = &installed {
        for p in &input.required_packs {
            if let Some(min) = table.min_version_for_pack(&p.pack_code) {
                if inst.is_older_than(&min) {
                    let name = if p.display_name.is_empty() {
                        p.pack_code.clone()
                    } else {
                        format!("{} ({})", p.display_name, p.pack_code)
                    };
                    warnings.push(CompatibilityWarning {
                        severity: Severity::RequiresNewerVersion,
                        code: "pack-requires-newer-version".into(),
                        title: "Neuere Spielversion erforderlich".into(),
                        message: format!(
                            "Dieses Objekt benötigt mindestens Spielversion {} – installiert ist {}. Das Pack „{}“ setzt diese Version voraus.",
                            min.raw, inst.raw, name
                        ),
                        detail: Some(
                            "Das Objekt kann unvollständig geladen werden, Gegenstände können fehlen oder falsch aussehen.".into(),
                        ),
                    });
                }
            }
        }
    }

    // Item is newer than the installed version's release.
    if let (Some(inst), Some(item_ts)) = (&installed, input.item_timestamp) {
        if let Some(inst_release) = table.installed_version_release(inst) {
            if item_ts > inst_release {
                warnings.push(CompatibilityWarning {
                    severity: Severity::Warning,
                    code: "item-newer-than-game".into(),
                    title: "Objekt ist neuer als deine Spielversion".into(),
                    message: format!(
                        "Das Objekt stammt vom {} und ist damit neuer als deine Spielversion {} (erschienen {}). Es kann Inhalte aus neueren Patches verwenden.",
                        fmt_date(item_ts),
                        inst.raw,
                        fmt_date(inst_release)
                    ),
                    detail: Some(
                        "Das Datum ist ein Schätzwert (Upload-/Erstellungsdatum). Ohne passendes Pack kann es trotzdem funktionieren, muss aber nicht.".into(),
                    ),
                });
            }
        }
    }

    if let (Some(inst), Some(latest)) = (&installed, &table.latest_known) {
        if let Some(lv) = GameVersion::parse(&latest.version) {
            if inst.is_older_than(&lv) {
                warnings.push(CompatibilityWarning {
                    severity: Severity::Info,
                    code: "game-outdated".into(),
                    title: format!("Spielversion {} ist nicht die neueste", inst.raw),
                    message: format!(
                        "Bekannt ist bereits Version {}. Neuere Galerie-Objekte können eine neuere Version als deine benötigen.",
                        lv.raw
                    ),
                    detail: None,
                });
            }
        }
    }

    CompatibilityReport {
        game_version: installed.as_ref().map(|v| v.raw.clone()),
        game_version_source: game.version_source.clone(),
        game_install_dir: game.install_dir.as_ref().map(|p| p.display().to_string()),
        installed_packs,
        has_blocking_hint: warnings
            .iter()
            .any(|w| matches!(w.severity, Severity::Warning | Severity::RequiresNewerVersion)),
        warnings,
    }
}

/// Simple UTC date formatting without pulling in a date library.
pub fn fmt_date(unix_ms: i64) -> String {
    let secs = unix_ms.div_euclid(1000);
    let days = secs.div_euclid(86_400);
    // Howard Hinnant's civil_from_days.
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 }.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    format!("{:04}-{:02}-{:02}", y, m, d)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::GameVersion;
    use std::path::PathBuf;

    fn game(version: &str, packs: &[&str]) -> GameInfo {
        GameInfo {
            install_dir: Some(PathBuf::from("/game")),
            install_source: Some("test".into()),
            version: Some(GameVersion::parse(version).unwrap()),
            version_source: Some("test".into()),
            packs: packs.iter().map(|s| s.to_string()).collect(),
            docs_dir: None,
        }
    }

    fn table() -> PackTable {
        let mut t = PackTable::default();
        t.latest_known = Some(LatestKnown {
            version: "1.112.519.1020".into(),
            date: None,
        });
        t.versions = vec![
            VersionRelease {
                version: "1.108.349.1020".into(),
                date: 1_700_000_000_000,
            },
            VersionRelease {
                version: "1.112.519.1020".into(),
                date: 1_750_000_000_000,
            },
        ];
        t.packs.insert(
            "EP20".into(),
            PackRequirement {
                display_name: Some("Test Pack".into()),
                min_version: Some("1.112.519.1020".into()),
            },
        );
        t
    }

    #[test]
    fn missing_pack_and_newer_version_warning() {
        let g = game("1.108.349.1020", &["EP01"]);
        let input = ItemCompatibilityInput {
            required_packs: vec![RequiredPack {
                pack_code: "EP20".into(),
                display_name: "Test Pack".into(),
            }],
            item_timestamp: None,
        };
        let r = check_item(&input, &g, &table());
        assert!(r.requires_newer_version());
        assert!(r.warnings.iter().any(|w| w.code == "missing-packs"));
        let w = r
            .warnings
            .iter()
            .find(|w| w.code == "pack-requires-newer-version")
            .unwrap();
        assert_eq!(w.severity, Severity::RequiresNewerVersion);
        assert!(w.message.contains("1.112.519.1020"));
        assert!(w.message.contains("1.108.349.1020"));
        assert!(r.warnings.iter().any(|w| w.code == "game-outdated"));
        assert!(r.headline().unwrap().contains("Neuere Spielversion"));
    }

    #[test]
    fn newer_item_by_timestamp() {
        let g = game("1.108.349.1020", &["EP01"]);
        let input = ItemCompatibilityInput {
            required_packs: vec![],
            item_timestamp: Some(1_720_000_000_000),
        };
        let r = check_item(&input, &g, &table());
        assert!(r.warnings.iter().any(|w| w.code == "item-newer-than-game"));
        assert!(!r.requires_newer_version()); // heuristic is only a warning
    }

    #[test]
    fn compatible_item_has_no_warnings() {
        let g = game("1.112.519.1020", &["EP01", "EP20"]);
        let input = ItemCompatibilityInput {
            required_packs: vec![RequiredPack {
                pack_code: "EP20".into(),
                display_name: "Test Pack".into(),
            }],
            item_timestamp: Some(1_720_000_000_000),
        };
        let r = check_item(&input, &g, &table());
        assert!(r.warnings.is_empty());
        assert!(r.headline().is_none());
    }

    #[test]
    fn unknown_version_is_reported() {
        let mut g = game("1.108.349.1020", &[]);
        g.version = None;
        g.version_source = None;
        let r = check_item(&ItemCompatibilityInput::default(), &g, &table());
        assert!(r.warnings.iter().any(|w| w.code == "version-unknown"));
    }

    #[test]
    fn date_format() {
        assert_eq!(fmt_date(0), "1970-01-01");
        assert_eq!(fmt_date(1_700_000_000_000), "2023-11-14");
    }
}
