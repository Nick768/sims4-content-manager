//! Kommandozeile für den Sims 4 Content Manager (Diagnose, Automatisierung, Tests).

use clap::{Parser, Subcommand};
use sims4cm_core::error::AppError;
use sims4cm_core::game::{detect_game, GameProbeOptions};
use sims4cm_core::http::HttpClient;
use sims4cm_core::paths::detect_tray_dir;
use sims4cm_core::{AppPaths, AppSettings};
use sims4cm_gallery::client::GalleryClient;
use sims4cm_gallery::fetch::download_item;
use sims4cm_gallery::models::parse_gallery_input;
use sims4cm_gallery::schema::schema;
use sims4cm_store::{
    check_update, fetch_pack_catalog, fetch_store_products, import_all_packs_from_install,
    import_pack_from_install, install_pack_from_manifest,
};
use sims4cm_tray::{InstallMeta, Library};
use std::collections::HashSet;
use std::path::PathBuf;

#[derive(Parser)]
#[command(name = "sims4cm", version, about = "Sims 4 Content Manager (CLI)")]
struct Cli {
    #[arg(long, global = true)]
    tray_dir: Option<PathBuf>,
    #[arg(long, global = true)]
    json: bool,
    /// Live-Canary gegen alle EA-Schnittstellen ausführen
    #[arg(long, global = true)]
    selftest: bool,
    /// Selftest mit Live-Netzwerk (Standard bei --selftest)
    #[arg(long, global = true)]
    live: bool,
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Galerie durchsuchen
    Search {
        #[arg(default_value = "")]
        query: String,
        #[arg(long, default_value = "de")]
        locale: String,
        #[arg(long, default_value_t = 0)]
        offset: usize,
        #[arg(long, default_value_t = 20)]
        limit: usize,
    },
    /// Link/Slug auflösen und herunterladen + installieren
    Download {
        input: String,
        #[arg(long)]
        replace: bool,
        #[arg(long, default_value = "de")]
        locale: String,
    },
    /// Installierte Inhalte (auch fremde) auflisten
    List,
    /// Inhalte löschen
    Delete {
        keys: Vec<String>,
        #[arg(long)]
        permanent: bool,
    },
    /// Duplikate/verwaiste Einträge anzeigen
    Duplicates,
    /// Tray-Eintrag validieren
    Validate { key: String },
    /// Backup als ZIP
    Backup {
        #[arg(long)]
        out: PathBuf,
        keys: Vec<String>,
    },
    /// ZIP importieren
    ImportZip {
        path: PathBuf,
        #[arg(long)]
        overwrite: bool,
    },
    /// Ordner importieren
    ImportFolder {
        path: PathBuf,
        #[arg(long)]
        overwrite: bool,
    },
    /// Verlauf anzeigen
    History {
        #[arg(long, default_value_t = 50)]
        limit: usize,
    },
    /// Spielversion/GameInfo
    Game,
    /// Store-Packs anzeigen
    Store {
        #[arg(long, default_value = "de")]
        locale: String,
    },
    /// Update prüfen
    Update,
    /// Experimenteller Pack-Download per Manifest
    PackInstall {
        code: String,
        #[arg(long)]
        manifest: Option<PathBuf>,
    },
    /// Packs aus einer kostenlosen EA-Basisinstallation übernehmen (Delta/<CODE>)
    PacksImport {
        /// Spielordner der EA-Basisinstallation (enthält Delta/<CODE>)
        #[arg(long)]
        source: Option<PathBuf>,
        /// Ziel-Spielordner (Standard: Einstellungen/automatisch erkannt)
        #[arg(long)]
        game: Option<PathBuf>,
        /// Optional nur diese Codes, z. B. EP01 GP05; leer = alle
        codes: Vec<String>,
    },
    /// Kurze Selbstdiagnose
    Doctor,
}

fn fail(e: AppError) -> ! {
    eprintln!(
        "{} {}\n  Was tun: {}\n  Technisch: {}\n  Report: {}",
        e.code, e.title, e.user_action, e.detail, e.report_id
    );
    std::process::exit(10);
}

fn main() {
    let cli = Cli::parse();
    let paths = AppPaths::resolve();
    let _ = paths.ensure_dirs();
    sims4cm_core::logging::install_panic_logger(&paths.logs_dir);
    let endpoints = paths.endpoints();
    let http = HttpClient::new(endpoints);
    if cli.selftest {
        let report = sims4cm_gallery::canary::run_canary(&http, "de");
        if cli.json {
            println!(
                "{}",
                serde_json::to_string_pretty(&report).unwrap_or_default()
            );
        } else {
            println!("Selbsttest (live): {}", report.summary);
            for c in &report.checks {
                println!(
                    "[{}] {:<24} {} ({} ms)",
                    c.status, c.endpoint, c.message, c.elapsed_ms
                );
            }
            for d in report.drift_messages() {
                println!("{d}");
            }
            println!("Exit-Code: {}", report.exit_code);
        }
        std::process::exit(report.exit_code);
    }
    let settings = AppSettings::load(&paths.settings_file);
    let tray_dir = cli.tray_dir.clone().or_else(|| detect_tray_dir(&settings));
    let open_lib = |tray: PathBuf| -> Library {
        Library::open(&paths.library_db, tray)
            .map(|l| l.with_cache_dir(paths.cache_dir.clone()))
            .unwrap_or_else(|e| fail(e))
    };
    match cli.cmd {
        Cmd::Search {
            query,
            locale,
            offset,
            limit,
        } => {
            let client = GalleryClient::new(&http);
            match client.search_page(&query, &locale, offset, limit) {
                Ok(res) => {
                    if cli.json {
                        println!(
                            "{}",
                            serde_json::json!({"count": res.items.len(), "hasNext": res.has_next, "items": res.items})
                        );
                    } else {
                        for it in &res.items {
                            println!(
                                "{}\t{}\t{}\t{}\t{}",
                                it.type_label(),
                                it.name,
                                it.creator_name,
                                it.slug,
                                it.downloads_count
                            );
                        }
                        println!("-- {} Treffer, mehr: {}", res.items.len(), res.has_next);
                    }
                }
                Err(e) => fail(e),
            }
        }
        Cmd::Download {
            input,
            replace,
            locale,
        } => {
            let link = match parse_gallery_input(&input) {
                Ok(l) => l,
                Err(e) => {
                    eprintln!("{e}");
                    std::process::exit(12);
                }
            };
            let slug = match link {
                sims4cm_gallery::models::GalleryLink::Item(s) => s,
                sims4cm_gallery::models::GalleryLink::Search(q) => {
                    let client = GalleryClient::new(&http);
                    match client.search_page(&q, &locale, 0, 1) {
                        Ok(r) if !r.items.is_empty() => r.items[0].slug.clone(),
                        Ok(_) => {
                            eprintln!("Kein Treffer für '{q}'");
                            std::process::exit(10);
                        }
                        Err(e) => fail(e),
                    }
                }
                other => {
                    eprintln!("Dieser Linktyp wird nur in der Oberfläche unterstützt: {other:?}");
                    std::process::exit(12);
                }
            };
            let tray = tray_dir.unwrap_or_else(|| {
                eprintln!(
                    "Kein Tray-Ordner gefunden. --tray-dir angeben oder SIMS4_TRAY_DIR setzen."
                );
                std::process::exit(11);
            });
            let client = GalleryClient::new(&http);
            let detail = client.item_detail(&slug).ok();
            let mut lib = open_lib(tray);
            match download_item(&http, schema(), &slug) {
                Ok(item) => {
                    let packs: Vec<String> = detail
                        .as_ref()
                        .map(|d| {
                            d.required_packs
                                .iter()
                                .map(|p| p.pack_code.clone())
                                .collect()
                        })
                        .unwrap_or_default();
                    let meta = InstallMeta {
                        slug: slug.clone(),
                        source_type: "gallery".into(),
                        source_url: Some(format!(
                            "https://www.ea.com/games/the-sims/the-sims-4/gallery/item/{}",
                            sims4cm_gallery::client::encode_query(&slug)
                        )),
                        required_packs: packs,
                        description: detail.as_ref().and_then(|d| d.description.clone()),
                    };
                    match lib.install_downloaded(&item, &meta, replace) {
                        Ok(Some(entry)) => println!(
                            "Installiert: {} ({}, {} Dateien)",
                            entry.name,
                            entry.key,
                            entry.files.len()
                        ),
                        Ok(None) => println!("Bereits installiert: {}", item.title),
                        Err(e) => fail(e),
                    }
                }
                Err(e) => fail(e),
            }
        }
        Cmd::List => {
            let tray = tray_dir.expect("Tray-Ordner");
            let lib = open_lib(tray);
            match lib.scan() {
                Ok(entries) => {
                    if cli.json {
                        println!("{}", serde_json::to_string_pretty(&entries).unwrap());
                    } else {
                        for e in entries {
                            println!(
                                "{}\t{}\t{}\t{}\t{}\t{}",
                                e.key, e.type_label, e.origin, e.name, e.creator, e.size_bytes
                            );
                        }
                    }
                }
                Err(e) => fail(e),
            }
        }
        Cmd::Delete { keys, permanent } => {
            let tray = tray_dir.expect("Tray-Ordner");
            let mut lib = open_lib(tray);
            let to_trash = if permanent {
                false
            } else {
                settings.delete_to_trash
            };
            match lib.delete_keys(&keys, to_trash) {
                Ok(r) => println!(
                    "Gelöscht: {} Einträge, {} Dateien (Papierkorb: {})",
                    r.deleted_keys.len(),
                    r.deleted_files,
                    r.used_trash
                ),
                Err(e) => fail(e),
            }
        }
        Cmd::Duplicates => {
            let tray = tray_dir.expect("Tray-Ordner");
            let lib = open_lib(tray);
            match lib.duplicates() {
                Ok((groups, orphans)) => {
                    for g in groups {
                        println!(
                            "Duplikat ({}): {} -> {:?}",
                            g.reason,
                            g.names.join(" | "),
                            g.keys
                        );
                    }
                    for o in orphans {
                        println!("Verwaist: {} ({})", o.key, o.name);
                    }
                }
                Err(e) => fail(e),
            }
        }
        Cmd::Validate { key } => {
            let tray = tray_dir.expect("Tray-Ordner");
            let lib = open_lib(tray);
            match lib.validate_entry(&key) {
                Ok(r) => println!("{:?}", r),
                Err(e) => fail(e),
            }
        }
        Cmd::Backup { out, keys } => {
            let tray = tray_dir.expect("Tray-Ordner");
            let lib = open_lib(tray);
            let sel = if keys.is_empty() {
                None
            } else {
                Some(keys.as_slice())
            };
            match lib.backup_zip(sel, &out) {
                Ok(n) => println!("Backup: {n} Dateien -> {}", out.display()),
                Err(e) => fail(e),
            }
        }
        Cmd::ImportZip { path, overwrite } => {
            let tray = tray_dir.expect("Tray-Ordner");
            let mut lib = open_lib(tray);
            match lib.import_zip(&path, overwrite) {
                Ok(n) => println!("Importiert: {n} Dateien"),
                Err(e) => fail(e),
            }
        }
        Cmd::ImportFolder { path, overwrite } => {
            let tray = tray_dir.expect("Tray-Ordner");
            let mut lib = open_lib(tray);
            match lib.import_folder(&path, overwrite) {
                Ok(n) => println!("Importiert: {n} Dateien"),
                Err(e) => fail(e),
            }
        }
        Cmd::History { limit } => {
            let tray = tray_dir.unwrap_or_else(|| PathBuf::from("."));
            let lib = open_lib(tray);
            match lib.history(limit) {
                Ok(h) => {
                    for e in h {
                        println!(
                            "{}\t{}\t{}\t{}",
                            e.ts,
                            e.action,
                            e.item_name,
                            e.detail.unwrap_or_default()
                        );
                    }
                }
                Err(e) => fail(e),
            }
        }
        Cmd::Game => {
            let info = detect_game(&GameProbeOptions {
                install_dir: settings.game_dir.clone(),
                version: settings.game_version_manual.clone(),
                env: None,
            });
            println!(
                "{}",
                serde_json::to_string_pretty(&info).unwrap_or_default()
            );
        }
        Cmd::Store { locale } => {
            let game = detect_game(&GameProbeOptions {
                install_dir: settings.game_dir.clone(),
                version: settings.game_version_manual.clone(),
                env: None,
            });
            let installed: HashSet<String> = game.packs.iter().cloned().collect();
            match fetch_store_products(&http, &locale, &installed) {
                Ok(list) => {
                    if cli.json {
                        println!("{}", serde_json::to_string_pretty(&list).unwrap());
                    } else {
                        for p in list {
                            println!(
                                "{}\t{}\t{}\t{}",
                                p.pack_code.unwrap_or_default(),
                                p.title,
                                p.price.unwrap_or_default(),
                                if p.installed { "installiert" } else { "" }
                            );
                        }
                    }
                }
                Err(e) => fail(e),
            }
        }
        Cmd::Update => match check_update(&http, env!("CARGO_PKG_VERSION")) {
            Ok(u) => {
                println!(
                    "Version {} verfügbar (neuer: {}): {}",
                    u.version, u.is_newer, u.url
                );
                if let Some(asset) = &u.asset_url {
                    println!("Download: {asset}");
                }
                if !u.notes.is_empty() {
                    println!("Changelog:\n{}", u.notes);
                }
            }
            Err(e) => fail(e),
        },
        Cmd::PackInstall { code, manifest } => {
            let game_dir = settings.game_dir.clone().or_else(|| {
                detect_game(&GameProbeOptions {
                    install_dir: settings.game_dir.clone(),
                    version: settings.game_version_manual.clone(),
                    env: None,
                })
                .install_dir
            });
            let Some(game_dir) = game_dir else {
                eprintln!("Kein Spielverzeichnis gefunden (Einstellungen prüfen).");
                std::process::exit(11);
            };
            match install_pack_from_manifest(
                &http,
                &paths.data_dir,
                &game_dir,
                &code,
                manifest.as_deref(),
            ) {
                Ok(r) => println!(
                    "Pack {} installiert: {} Dateien, {} Bytes, Backup: {:?}",
                    r.code, r.files, r.bytes, r.backup_zip
                ),
                Err(e) => fail(e),
            }
        }
        Cmd::PacksImport { source, game, codes } => {
            let game_dir = game.or(settings.game_dir.clone()).or_else(|| {
                detect_game(&GameProbeOptions {
                    install_dir: settings.game_dir.clone(),
                    version: settings.game_version_manual.clone(),
                    env: None,
                })
                .install_dir
            });
            let Some(game_dir) = game_dir else {
                eprintln!("Kein Ziel-Spielverzeichnis gefunden (Einstellungen prüfen oder --game angeben).");
                std::process::exit(11);
            };
            let source_dir = source.or_else(|| {
                let mut candidates = Vec::new();
                if let Ok(pf) = std::env::var("ProgramFiles") {
                    let p = PathBuf::from(pf);
                    candidates.push(p.join("EA Games").join("The Sims 4"));
                    candidates.push(p.join("EA Games").join("Die Sims 4"));
                }
                if let Ok(pf) = std::env::var("ProgramFiles(x86)") {
                    let p = PathBuf::from(pf);
                    candidates.push(p.join("EA Games").join("The Sims 4"));
                    candidates.push(p.join("Origin Games").join("The Sims 4"));
                }
                candidates.into_iter().find(|p| p.join("Delta").is_dir() || p.join("Game").join("Bin").exists())
            });
            let Some(source_dir) = source_dir else {
                eprintln!("Keine EA-Basisinstallation gefunden (--source angeben).");
                std::process::exit(11);
            };
            let result = if codes.is_empty() {
                import_all_packs_from_install(&source_dir, &paths.data_dir, &game_dir)
            } else {
                let mut out = Vec::new();
                for code in &codes {
                    match import_pack_from_install(&source_dir, &paths.data_dir, &game_dir, code) {
                        Ok(r) => out.push(r),
                        Err(e) => fail(e),
                    }
                }
                Ok(out)
            };
            match result {
                Ok(reports) => {
                    if cli.json {
                        println!("{}", serde_json::to_string_pretty(&reports).unwrap_or_default());
                    } else {
                        let mut files = 0usize;
                        let mut bytes = 0u64;
                        for r in &reports {
                            files += r.files;
                            bytes += r.bytes;
                            println!(
                                "Pack {} übernommen: {} Dateien, {} Bytes, Ziel: {}",
                                r.code, r.files, r.bytes, r.dest
                            );
                        }
                        println!(
                            "Fertig: {} Packs, {} Dateien, {} Bytes aus {}",
                            reports.len(), files, bytes, source_dir.display()
                        );
                    }
                }
                Err(e) => fail(e),
            }
        }
        Cmd::Doctor => {
            let _ = fetch_pack_catalog(&http, "de").map(|p| println!("Katalog: {} Packs", p.len()));
            let info = detect_game(&GameProbeOptions {
                install_dir: settings.game_dir.clone(),
                version: settings.game_version_manual.clone(),
                env: None,
            });
            println!("Spiel gefunden: {:?}", info.install_dir);
            println!("Docs: {:?}", info.docs_dir);
            println!("Version: {:?}", info.version.map(|v| v.display()));
            println!("Packs: {}", info.packs.len());
            println!("Tray: {:?}", tray_dir);
            println!("Daten: {}", paths.data_dir.display());
        }
    }
}
