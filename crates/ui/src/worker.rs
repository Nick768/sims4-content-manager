//! Hintergrund-Worker der UI: alle Netzwerk-, Tray- und Store-Aktionen
//! laufen hier, damit die Oberfläche (Slint, Software-Renderer) nie blockiert.

use sims4cm_core::error::{AppError, ErrorCode};
use sims4cm_core::game::{detect_game, scan_packs, GameProbeOptions};
use sims4cm_core::http::HttpClient;
use sims4cm_core::logging::append_log;
use sims4cm_core::paths::{normalize_path, AppPaths};
use sims4cm_diagnostics::{analyze_logs, delete_mods, scan_mods, toggle_mod, LogAnalysis, ModScan};
use sims4cm_gallery::canary::{run_canary, CanaryReport};
use sims4cm_gallery::client::GalleryClient;
use sims4cm_gallery::fetch::download_item;
use sims4cm_gallery::models::{
    parse_gallery_input, GalleryFilters, GalleryItemDetail, GalleryLink, GallerySummary,
};
use sims4cm_gallery::schema::schema;
use sims4cm_store::{
    check_update, fetch_store_products, import_all_packs_from_install, import_pack_from_install,
    install_pack_from_manifest, prepare_update, StoreProduct, UpdateInfo, UpdatePlan,
};
use sims4cm_tray::{
    sha256_hex, ContentEntry, DeleteResult, DuplicateGroup, HistoryEntry, InstallMeta, Library,
    ValidationReport,
};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;

fn source_has_pack(source: &Path, code: &str) -> bool {
    let up = code.to_ascii_uppercase();
    source.join("Delta").join(&up).is_dir()
        || source.join(&up).is_dir()
        || source.join("Game").join("Bin").join("Packs").join(&up).is_dir()
}

fn default_ea_base_dir() -> Option<PathBuf> {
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
    candidates.into_iter().find(|p| p.join("Delta").is_dir())
}

pub enum BatchSource {
    Slugs(Vec<String>),
    Query {
        query: String,
        order_by: Option<String>,
        packs: Vec<String>,
        max_items: usize,
    },
}

pub enum Cmd {
    Search {
        locale: String,
        query: String,
        offset: usize,
        limit: usize,
        order_by: Option<String>,
        packs: Vec<String>,
    },
    Filters {
        locale: String,
    },
    Detail {
        slug: String,
        tray: PathBuf,
    },
    Download {
        slug: String,
        locale: String,
        tray: PathBuf,
    },
    Batch {
        source: BatchSource,
        locale: String,
        tray: PathBuf,
        cancel: Arc<AtomicBool>,
    },
    Scan {
        tray: PathBuf,
    },
    Delete {
        keys: Vec<String>,
        to_trash: bool,
        tray: PathBuf,
    },
    Duplicates {
        tray: PathBuf,
    },
    ValidateAll {
        tray: PathBuf,
    },
    Backup {
        keys: Option<Vec<String>>,
        out: PathBuf,
        tray: PathBuf,
    },
    ImportZip {
        path: PathBuf,
        overwrite: bool,
        tray: PathBuf,
    },
    ImportFolder {
        path: PathBuf,
        overwrite: bool,
        tray: PathBuf,
    },
    History {
        tray: PathBuf,
        export: Option<PathBuf>,
    },
    Store {
        locale: String,
        game_dir: Option<PathBuf>,
    },
    Game {
        install_dir: Option<PathBuf>,
        version: Option<String>,
    },
    PackInstall {
        code: String,
        game_dir: PathBuf,
    },
    PackImportAll {
        game_dir: PathBuf,
    },
    CheckUpdate,
    InstallUpdate(UpdateInfo),
    FetchImage {
        url: String,
    },
    Canary {
        locale: String,
    },
    FilterInstalledCheck {
        slug: String,
        tray: PathBuf,
    },
    ModsScan {
        mods_dir: PathBuf,
    },
    ModsToggle {
        mods_dir: PathBuf,
        path: PathBuf,
    },
    ModsDelete {
        mods_dir: PathBuf,
        paths: Vec<PathBuf>,
        to_trash: bool,
    },
    LogsScan {
        docs_dir: PathBuf,
        mods_dir: Option<PathBuf>,
    },
}

pub enum Payload {
    Filters(GalleryFilters),
    Search {
        items: Vec<GallerySummary>,
        has_next: bool,
        offset: usize,
    },
    Detail {
        detail: GalleryItemDetail,
        installed: bool,
    },
    Installed {
        title: String,
        already: bool,
        entry: Option<ContentEntry>,
    },
    BatchDone {
        installed: usize,
        skipped: usize,
        failed: Vec<(String, AppError)>,
        cancelled: bool,
    },
    Scan(Vec<ContentEntry>),
    Deleted(DeleteResult),
    Duplicates {
        groups: Vec<DuplicateGroup>,
        orphans: Vec<ContentEntry>,
    },
    Validated(Vec<(String, String, ValidationReport)>),
    Backup {
        files: usize,
        out: PathBuf,
    },
    Imported {
        count: usize,
        what: String,
    },
    History {
        entries: Vec<HistoryEntry>,
        exported: Option<PathBuf>,
    },
    Store {
        products: Vec<StoreProduct>,
        packs: Vec<String>,
        manifest_dir: String,
    },
    Game(sims4cm_core::game::GameInfo),
    PackInstalled(sims4cm_store::PackInstallReport),
    PacksImported {
        reports: Vec<sims4cm_store::PackInstallReport>,
        source: String,
    },
    Update(UpdateInfo),
    UpdateReady(UpdatePlan),
    Image {
        key: String,
        path: Option<String>,
    },
    Canary(CanaryReport),
    Mods {
        scan: ModScan,
        note: String,
    },
    Logs(LogAnalysis),
    None,
}

pub enum Event {
    Progress {
        id: u64,
        step: String,
        fraction: Option<f32>,
        queue: Option<Vec<(String, String, i32)>>,
    },
    Done {
        id: u64,
        payload: Payload,
    },
    Failed {
        id: u64,
        error: Box<AppError>,
    },
}

pub fn spawn(paths: AppPaths) -> (Sender<(u64, Cmd)>, Receiver<Event>) {
    let (cmd_tx, cmd_rx) = mpsc::channel::<(u64, Cmd)>();
    let (evt_tx, evt_rx) = mpsc::channel::<Event>();

    // Bild-Worker (4 Threads) mit eigenem Kanal. try_recv statt blockierendem
    // recv unter Mutex, damit die Threads tatsächlich parallel arbeiten.
    let (img_tx, img_rx) = mpsc::channel::<ImageJob>();
    let img_rx = Arc::new(Mutex::new(img_rx));
    let mut jobs_tx = Vec::new();
    for _ in 0..4 {
        let rx = img_rx.clone();
        let tx = evt_tx.clone();
        let cache_dir = paths.cache_dir.clone();
        let _ = std::thread::Builder::new()
            .name("sims4cm-images".into())
            .spawn(move || loop {
                let job = loop {
                    let guard = match rx.lock() {
                        Ok(g) => g,
                        Err(_) => return,
                    };
                    match guard.try_recv() {
                        Ok(j) => break j,
                        Err(mpsc::TryRecvError::Empty) => {
                            drop(guard);
                            std::thread::sleep(std::time::Duration::from_millis(15));
                        }
                        Err(mpsc::TryRecvError::Disconnected) => return,
                    }
                };
                let result = fetch_image_to_cache(&job.url, &cache_dir);
                let _ = tx.send(Event::Done {
                    id: 0,
                    payload: Payload::Image {
                        key: job.key,
                        path: result,
                    },
                });
            });
        jobs_tx.push(img_tx.clone());
    }

    let img_tx = jobs_tx.first().cloned();

    let _ = std::thread::Builder::new()
        .name("sims4cm-worker".into())
        .spawn(move || {
            let mut service = Service::new(paths.clone(), evt_tx.clone(), img_tx);
            while let Ok((id, cmd)) = cmd_rx.recv() {
                match cmd {
                    Cmd::Search {
                        locale,
                        query,
                        offset,
                        limit,
                        order_by,
                        packs,
                    } => {
                        let _ = evt_tx.send(Event::Progress {
                            id,
                            step: "Suche in der Galerie …".into(),
                            fraction: None,
                            queue: None,
                        });
                        let res =
                            service.gallery_search(&locale, &query, offset, limit, order_by, packs);
                        service.send_result(
                            id,
                            res.map(|(items, has_next)| Payload::Search {
                                items,
                                has_next,
                                offset,
                            }),
                        );
                    }
                    Cmd::Filters { locale } => {
                        let res = GalleryClient::new(&service.http).filters(&locale);
                        service.send_result(id, res.map(Payload::Filters));
                    }
                    Cmd::Detail { slug, tray } => {
                        let res = service.detail(&slug, &tray);
                        service.send_result(id, res);
                    }
                    Cmd::FilterInstalledCheck { slug, tray } => {
                        let installed = service.is_installed(&slug, &tray);
                        service.send_result(
                            id,
                            Ok(Payload::Detail {
                                detail: GalleryItemDetail {
                                    slug: slug.clone(),
                                    ..GalleryItemDetail::default_detail()
                                },
                                installed,
                            }),
                        );
                        // Detail ohne API nur für Installationsstatus – UI nutzt dieses Variant nicht.
                    }
                    Cmd::Download { slug, locale, tray } => {
                        let res = service.download(&slug, &locale, &tray, id);
                        service.send_result(id, res);
                    }
                    Cmd::Batch {
                        source,
                        locale,
                        tray,
                        cancel,
                    } => {
                        let res = service.batch(source, &locale, &tray, &cancel, id);
                        service.send_result(id, res);
                    }
                    Cmd::Scan { tray } => {
                        let res = service
                            .library(&tray)
                            .and_then(|lib| lib.scan().map(Payload::Scan));
                        service.send_result(id, res);
                    }
                    Cmd::Delete {
                        keys,
                        to_trash,
                        tray,
                    } => {
                        let res = (|| {
                            let lib = service.library(&tray)?;
                            let result = lib.delete_keys(&keys, to_trash)?;
                            append_log(
                                &service.paths.logs_dir,
                                "INFO",
                                &format!(
                                    "Löschen: {} Einträge, {} Dateien, Papierkorb={}",
                                    result.deleted_keys.len(),
                                    result.deleted_files,
                                    result.used_trash
                                ),
                            );
                            service.record_history_best_effort(
                                "delete",
                                &format!("{} Inhalte gelöscht", result.deleted_keys.len()),
                                None,
                                Some(&result.deleted_keys.join(",")),
                            );
                            Ok(Payload::Deleted(result))
                        })();
                        service.send_result(id, res);
                    }
                    Cmd::Duplicates { tray } => {
                        let res = service.library(&tray).and_then(|lib| {
                            let (groups, orphans) = lib.duplicates()?;
                            Ok(Payload::Duplicates { groups, orphans })
                        });
                        service.send_result(id, res);
                    }
                    Cmd::ValidateAll { tray } => {
                        let res = (|| {
                            let lib = service.library(&tray)?;
                            let entries = lib.scan()?;
                            let mut out = Vec::new();
                            for e in entries {
                                let report = lib.validate_entry(&e.key)?;
                                out.push((e.key, e.name, report));
                            }
                            Ok(Payload::Validated(out))
                        })();
                        service.send_result(id, res);
                    }
                    Cmd::Backup { keys, out, tray } => {
                        let res = (|| {
                            let lib = service.library(&tray)?;
                            let files = lib.backup_zip(keys.as_deref(), &out)?;
                            service.record_history_best_effort(
                                "backup",
                                &out.file_name().unwrap_or_default().to_string_lossy(),
                                None,
                                Some(&format!("{files} Dateien")),
                            );
                            Ok(Payload::Backup { files, out })
                        })();
                        service.send_result(id, res);
                    }
                    Cmd::ImportZip {
                        path,
                        overwrite,
                        tray,
                    } => {
                        let res = (|| {
                            let lib = service.library(&tray)?;
                            let count = lib.import_zip(&path, overwrite)?;
                            Ok(Payload::Imported {
                                count,
                                what: format!("ZIP {}", path.display()),
                            })
                        })();
                        service.send_result(id, res);
                    }
                    Cmd::ImportFolder {
                        path,
                        overwrite,
                        tray,
                    } => {
                        let res = (|| {
                            let lib = service.library(&tray)?;
                            let count = lib.import_folder(&path, overwrite)?;
                            Ok(Payload::Imported {
                                count,
                                what: format!("Ordner {}", path.display()),
                            })
                        })();
                        service.send_result(id, res);
                    }
                    Cmd::History { tray, export } => {
                        let res = (|| {
                            let lib = service.library(&tray)?;
                            let entries = lib.history(200)?;
                            let mut exported = None;
                            if let Some(path) = export {
                                let json = serde_json::to_string_pretty(&entries)
                                    .unwrap_or_else(|_| "[]".into());
                                std::fs::write(&path, json).map_err(|e| {
                                    AppError::new(
                                        ErrorCode::Internal,
                                        "Der Verlauf konnte nicht gespeichert werden",
                                        "Wähle einen anderen Speicherort.",
                                        format!("{}: {e}", path.display()),
                                    )
                                })?;
                                exported = Some(path);
                            }
                            Ok(Payload::History { entries, exported })
                        })();
                        service.send_result(id, res);
                    }
                    Cmd::Store { locale, game_dir } => {
                        let res = service.store(&locale, game_dir);
                        service.send_result(id, res);
                    }
                    Cmd::Game {
                        install_dir,
                        version,
                    } => {
                        let info = detect_game(&GameProbeOptions {
                            install_dir,
                            version,
                            env: None,
                        });
                        service.send_result(id, Ok(Payload::Game(info)));
                    }
                    Cmd::PackInstall { code, game_dir } => {
                        let res = (|| {
                            let report = match default_ea_base_dir()
                                .filter(|src| source_has_pack(src, &code))
                            {
                                Some(src) => import_pack_from_install(
                                    &src,
                                    &service.paths.data_dir,
                                    &game_dir,
                                    &code,
                                )?,
                                None => install_pack_from_manifest(
                                    &service.http,
                                    &service.paths.data_dir,
                                    &game_dir,
                                    &code,
                                    None,
                                )?,
                            };
                            if let Ok(lib) = Library::open(
                                &service.paths.library_db,
                                service.paths.data_dir.clone(),
                            ) {
                                lib.log_history(
                                    "pack_install",
                                    &format!("Pack {code}"),
                                    None,
                                    Some("Experimenteller Pack-Download"),
                                );
                            }
                            Ok(Payload::PackInstalled(report))
                        })();
                        service.send_result(id, res);
                    }
                    Cmd::PackImportAll { game_dir } => {
                        let res = (|| {
                            let Some(source) = default_ea_base_dir() else {
                                return Err(AppError::new(
                                    ErrorCode::Pack,
                                    "Keine kostenlose EA-Basisinstallation gefunden",
                                    "Installiere Die Sims 4 kostenlos über die EA App oder importiere die Packs per CLI mit --source.",
                                    "Standardpfade enthalten kein Delta/<CODE>",
                                ));
                            };
                            let reports = import_all_packs_from_install(
                                &source,
                                &service.paths.data_dir,
                                &game_dir,
                            )?;
                            if let Ok(lib) = Library::open(
                                &service.paths.library_db,
                                service.paths.data_dir.clone(),
                            ) {
                                lib.log_history(
                                    "pack_import",
                                    &format!("{} Packs aus EA-Basisinstallation", reports.len()),
                                    None,
                                    Some(&source.to_string_lossy()),
                                );
                            }
                            Ok(Payload::PacksImported {
                                reports,
                                source: source.to_string_lossy().to_string(),
                            })
                        })();
                        service.send_result(id, res);
                    }
                    Cmd::CheckUpdate => {
                        let res = check_update(&service.http, env!("CARGO_PKG_VERSION"));
                        service.send_result(id, res.map(Payload::Update));
                    }
                    Cmd::InstallUpdate(info) => {
                        let res = std::env::current_exe().map_err(|e| {
                            AppError::new(
                                ErrorCode::Update,
                                "Programmdatei konnte nicht ermittelt werden",
                                "Starte das Programm aus einem normalen Ordner.",
                                format!("current_exe: {e}"),
                            )
                        }).and_then(|exe| {
                            prepare_update(&service.http, &info, &exe, std::process::id())
                        });
                        service.send_result(id, res.map(Payload::UpdateReady));
                    }
                    Cmd::FetchImage { url } => {
                        let cached = cached_image_path(&service.paths.cache_dir, &url);
                        if let Some(path) = cached {
                            let _ = evt_tx.send(Event::Done {
                                id,
                                payload: Payload::Image {
                                    key: url,
                                    path: Some(path.to_string_lossy().to_string()),
                                },
                            });
                        } else if let Some(tx) = &service.img_tx {
                            let _ = tx.send(ImageJob {
                                key: url.clone(),
                                url,
                            });
                        }
                    }
                    Cmd::Canary { locale } => {
                        let res = (|| {
                            let report = run_canary(&service.http, &locale);
                            Ok(Payload::Canary(report))
                        })();
                        service.send_result(id, res);
                    }
                    Cmd::ModsScan { mods_dir } => {
                        let scan = scan_mods(&mods_dir);
                        let note = service.record_mod_scan_history(&scan);
                        service.send_result(id, Ok(Payload::Mods { scan, note }));
                    }
                    Cmd::ModsToggle { mods_dir, path } => {
                        let res = (|| {
                            let note = match toggle_mod(&path) {
                                Ok(new_path) => {
                                    let name = new_path
                                        .file_name()
                                        .map(|n| n.to_string_lossy().to_string())
                                        .unwrap_or_default();
                                    if name.to_ascii_lowercase().ends_with(".disabled") {
                                        format!("Deaktiviert: {name}")
                                    } else {
                                        format!("Aktiviert: {name}")
                                    }
                                }
                                Err(e) => format!("Umschalten fehlgeschlagen: {e}"),
                            };
                            let scan = scan_mods(&mods_dir);
                            service.record_mod_scan_history(&scan);
                            Ok(Payload::Mods { scan, note })
                        })();
                        service.send_result(id, res);
                    }
                    Cmd::ModsDelete {
                        mods_dir,
                        paths,
                        to_trash,
                    } => {
                        let res = (|| {
                            let report = delete_mods(&paths, to_trash);
                            let note = if report.failed.is_empty() {
                                format!(
                                    "{} Datei(en) gelöscht{}",
                                    report.deleted_files,
                                    if report.used_trash { " (Papierkorb)" } else { "" }
                                )
                            } else {
                                format!(
                                    "{} gelöscht, {} fehlgeschlagen: {}",
                                    report.deleted_files,
                                    report.failed.len(),
                                    report.failed.join("; ")
                                )
                            };
                            let scan = scan_mods(&mods_dir);
                            service.record_mod_scan_history(&scan);
                            Ok(Payload::Mods { scan, note })
                        })();
                        service.send_result(id, res);
                    }
                    Cmd::LogsScan { docs_dir, mods_dir } => {
                        let analysis = analyze_logs(&docs_dir, mods_dir.as_deref());
                        service.record_error_history(&analysis);
                        service.send_result(id, Ok(Payload::Logs(analysis)));
                    }
                }
            }
        });

    (cmd_tx, evt_rx)
}

trait DetailDefault {
    fn default_detail() -> Self;
}
impl DetailDefault for GalleryItemDetail {
    fn default_detail() -> Self {
        GalleryItemDetail {
            slug: String::new(),
            name: String::new(),
            description: None,
            item_type: String::new(),
            comments_count: 0,
            downloads_count: 0,
            creator: None,
            images: Vec::new(),
            type_details: None,
            favourites_count: 0,
            required_packs: Vec::new(),
        }
    }
}

struct ImageJob {
    key: String,
    url: String,
}

pub struct Service {
    paths: AppPaths,
    evt_tx: Sender<Event>,
    img_tx: Option<Sender<ImageJob>>,
    http: HttpClient,
    lib: Option<(PathBuf, Library)>,
}

impl Service {
    fn new(paths: AppPaths, evt_tx: Sender<Event>, img_tx: Option<Sender<ImageJob>>) -> Self {
        let endpoints = paths.endpoints();
        let http = HttpClient::new(endpoints).with_retries(2);
        Service {
            paths,
            evt_tx,
            img_tx,
            http,
            lib: None,
        }
    }

    fn log(&self, level: &str, msg: &str) {
        append_log(&self.paths.logs_dir, level, msg);
    }

    fn send_result(&self, id: u64, res: Result<Payload, AppError>) {
        match res {
            Ok(payload) => {
                let _ = self.evt_tx.send(Event::Done { id, payload });
            }
            Err(error) => {
                self.log("ERROR", &error.summary());
                let _ = self.evt_tx.send(Event::Failed {
                    id,
                    error: Box::new(error),
                });
            }
        }
    }

    fn library(&mut self, tray: &Path) -> Result<&mut Library, AppError> {
        let _ = std::fs::create_dir_all(tray);
        let same = match &self.lib {
            Some((p, _)) => p == tray,
            None => false,
        };
        if !same {
            let lib = Library::open(&self.paths.library_db, tray.to_path_buf())?
                .with_cache_dir(self.paths.thumbs_dir.clone());
            self.lib = Some((tray.to_path_buf(), lib));
        }
        Ok(&mut self.lib.as_mut().unwrap().1)
    }

    /// Schreibt neue/geänderte Mods in die Verlaufshistorie und liefert einen
    /// kurzen Hinweis für die Oberfläche, wenn neue Mods dazugekommen sind.
    fn record_mod_scan_history(&self, scan: &ModScan) -> String {
        let Ok(lib) = Library::open(&self.paths.library_db, self.paths.data_dir.clone()) else {
            return String::new();
        };
        let entries: Vec<(String, String, bool, Option<String>)> = scan
            .entries
            .iter()
            .map(|e| {
                (
                    e.path.to_string_lossy().to_string(),
                    e.name.clone(),
                    e.enabled,
                    e.sha256.clone(),
                )
            })
            .collect();
        let new = lib.record_mod_scan(&entries);
        if new > 0 {
            format!("{new} neue Mod(s) erstmals im Verlauf erfasst")
        } else {
            String::new()
        }
    }

    /// Schreibt Fehlerbefunde mit ihrem Protokoll-Zeitstempel in die Historie.
    fn record_error_history(&self, analysis: &LogAnalysis) {
        let Ok(lib) = Library::open(&self.paths.library_db, self.paths.data_dir.clone()) else {
            return;
        };
        let entries: Vec<(String, String, String, String, Option<i64>, String, String)> = analysis
            .logs
            .iter()
            .map(|f| {
                (
                    format!("{}|{}|{}", f.log_name, f.kind, f.title),
                    f.title.clone(),
                    f.kind.clone(),
                    f.summary.clone(),
                    f.modified,
                    f.suspected_mods.join(", "),
                    f.not_installed.join(", "),
                )
            })
            .collect();
        lib.record_error_events(&entries);
    }

    fn record_history_best_effort(
        &mut self,
        action: &str,
        name: &str,
        remote_id: Option<&str>,
        detail: Option<&str>,
    ) {
        if let Some((_, lib)) = &mut self.lib {
            lib.log_history(action, name, remote_id, detail);
        }
    }

    fn gallery_search(
        &self,
        locale: &str,
        query: &str,
        offset: usize,
        limit: usize,
        order_by: Option<String>,
        packs: Vec<String>,
    ) -> Result<(Vec<GallerySummary>, bool), AppError> {
        let client = GalleryClient::new(&self.http);
        let res =
            client.search_filtered(query, locale, offset, limit, order_by.as_deref(), &packs)?;
        Ok((res.items, res.has_next))
    }

    fn is_installed(&mut self, slug: &str, tray: &Path) -> bool {
        let guid = match sims4cm_gallery::tray::uuid2guid(slug) {
            Ok(g) => normalize_remote(&g),
            Err(_) => return false,
        };
        let lib = match self.library(tray) {
            Ok(l) => l,
            Err(_) => return false,
        };
        match lib.scan() {
            Ok(entries) => entries.iter().any(|e| {
                e.remote_id
                    .as_deref()
                    .map(normalize_remote)
                    .map(|r| r == guid)
                    .unwrap_or(false)
            }),
            Err(_) => false,
        }
    }

    fn detail(&mut self, slug: &str, tray: &Path) -> Result<Payload, AppError> {
        let client = GalleryClient::new(&self.http);
        let detail = client.item_detail(slug)?;
        let installed = self.is_installed(slug, tray);
        Ok(Payload::Detail { detail, installed })
    }

    fn download(
        &mut self,
        slug: &str,
        locale: &str,
        tray: &Path,
        id: u64,
    ) -> Result<Payload, AppError> {
        self.progress(id, "Details werden geladen …", Some(0.05), None);
        let client = GalleryClient::new(&self.http);
        let detail = client.item_detail(slug)?;
        let packs: Vec<String> = detail
            .required_packs
            .iter()
            .map(|p| p.pack_code.clone())
            .collect();
        let desc = detail.description.clone().unwrap_or_default();
        let creator = detail
            .creator
            .as_ref()
            .map(|c| c.username.clone())
            .unwrap_or_default();

        self.progress(id, "Inhalt wird heruntergeladen …", Some(0.25), None);
        let item = download_item(&self.http, schema(), slug)?;

        self.progress(id, "Wird in deine Bibliothek gelegt …", Some(0.8), None);
        let meta = InstallMeta {
            slug: slug.to_string(),
            source_type: "gallery".into(),
            source_url: Some(format!(
                "https://www.ea.com/games/the-sims/the-sims-4/gallery/item/{}",
                slug
            )),
            required_packs: packs,
            description: Some(desc),
        };
        let already;
        let entry;
        {
            let lib = self.library(tray)?;
            let existing = lib.scan()?;
            let guid = sims4cm_gallery::tray::uuid2guid(slug)
                .ok()
                .map(|g| normalize_remote(&g));
            let dup = existing.iter().find(|e| {
                guid.as_deref()
                    .map(|g| e.remote_id.as_deref().map(normalize_remote).as_deref() == Some(g))
                    .unwrap_or(false)
            });
            if dup.is_some() {
                already = true;
                entry = None;
            } else {
                already = false;
                entry = lib.install_downloaded(&item, &meta, false)?;
                lib.log_history(
                    "install",
                    &item.title,
                    Some(slug),
                    Some(&format!("{} Dateien", item.files.len())),
                );
            }
        }
        self.log(
            "INFO",
            &format!(
                "Download {} ({}), Ersteller {}, bereits installiert={}",
                item.title, slug, creator, already
            ),
        );
        self.progress(id, "Fertig!", Some(1.0), None);
        Ok(Payload::Installed {
            title: item.title,
            already,
            entry,
        })
    }

    fn batch(
        &mut self,
        source: BatchSource,
        locale: &str,
        tray: &Path,
        cancel: &Arc<AtomicBool>,
        id: u64,
    ) -> Result<Payload, AppError> {
        let mut slugs: Vec<String> = Vec::new();
        match source {
            BatchSource::Slugs(list) => slugs = list,
            BatchSource::Query {
                query,
                order_by,
                packs,
                max_items,
            } => {
                let client = GalleryClient::new(&self.http);
                let mut offset = 0usize;
                while slugs.len() < max_items {
                    if cancel.load(Ordering::Relaxed) {
                        break;
                    }
                    self.progress(
                        id,
                        &format!(
                            "Suche Seite {} … ({} gefunden)",
                            offset / 50 + 1,
                            slugs.len()
                        ),
                        Some(0.05),
                        Some(vec![(
                            format!(
                                "Suche: {}",
                                if query.is_empty() { "Stöbern" } else { &query }
                            ),
                            "läuft".into(),
                            1,
                        )]),
                    );
                    let page = client.search_filtered(
                        &query,
                        locale,
                        offset,
                        50,
                        order_by.as_deref(),
                        &packs,
                    )?;
                    if page.items.is_empty() {
                        break;
                    }
                    for s in page.items {
                        if !s.slug.is_empty() {
                            slugs.push(s.slug);
                        }
                        if slugs.len() >= max_items {
                            break;
                        }
                    }
                    if !page.has_next {
                        break;
                    }
                    offset += 50;
                    if offset >= 1000 {
                        break;
                    }
                }
            }
        }

        let total = slugs.len();
        let mut installed = 0usize;
        let mut skipped = 0usize;
        let mut failed: Vec<(String, AppError)> = Vec::new();
        let mut queue: Vec<(String, String, i32)> = Vec::new();
        let mut cancelled = false;

        for (idx, slug) in slugs.iter().enumerate() {
            if cancel.load(Ordering::Relaxed) {
                cancelled = true;
                break;
            }
            let frac = if total > 0 {
                idx as f32 / total as f32
            } else {
                0.0
            };
            self.progress(
                id,
                &format!("Wird geladen: {} von {}", idx + 1, total),
                Some(frac),
                Some(queue.clone()),
            );
            match self.is_installed(slug, tray) {
                true => {
                    skipped += 1;
                    queue.push((slug.clone(), "schon vorhanden – übersprungen".into(), 2));
                    continue;
                }
                false => {}
            }
            let result = (|| -> Result<(String, bool), AppError> {
                let client = GalleryClient::new(&self.http);
                let detail = client.item_detail(slug)?;
                let packs: Vec<String> = detail
                    .required_packs
                    .iter()
                    .map(|p| p.pack_code.clone())
                    .collect();
                let desc = detail.description.clone().unwrap_or_default();
                let item = download_item(&self.http, schema(), slug)?;
                let meta = InstallMeta {
                    slug: slug.clone(),
                    source_type: "gallery".into(),
                    source_url: Some(format!(
                        "https://www.ea.com/games/the-sims/the-sims-4/gallery/item/{}",
                        slug
                    )),
                    required_packs: packs,
                    description: Some(desc),
                };
                let lib = self.library(tray)?;
                let entry = lib.install_downloaded(&item, &meta, false)?;
                lib.log_history("install", &item.title, Some(slug), Some("Batch-Download"));
                Ok((item.title, entry.is_none()))
            })();
            match result {
                Ok((title, was_already)) => {
                    if was_already {
                        skipped += 1;
                        queue.push((title, "schon vorhanden".into(), 2));
                    } else {
                        installed += 1;
                        queue.push((title, "installiert".into(), 2));
                    }
                }
                Err(e) => {
                    let msg = format!("{} – {}", e.code, e.title);
                    queue.push((slug.clone(), msg, 3));
                    failed.push((slug.clone(), e));
                }
            }
        }
        if !cancelled && cancel.load(Ordering::Relaxed) {
            cancelled = true;
        }
        self.log(
            "INFO",
            &format!(
                "Batch beendet: {} installiert, {} übersprungen, {} Fehler, abgebrochen={}",
                installed,
                skipped,
                failed.len(),
                cancelled
            ),
        );
        Ok(Payload::BatchDone {
            installed,
            skipped,
            failed,
            cancelled,
        })
    }

    fn store(&mut self, locale: &str, game_dir: Option<PathBuf>) -> Result<Payload, AppError> {
        let installed: HashSet<String> = game_dir
            .as_deref()
            .map(scan_packs)
            .unwrap_or_default()
            .into_iter()
            .collect();
        let products = fetch_store_products(&self.http, locale, &installed)?;
        let packs: Vec<String> = installed.into_iter().collect();
        let manifest_dir = match &game_dir {
            Some(g) => format!(
                "Packs im Spielordner: {}",
                normalize_path(g.clone()).display()
            ),
            None => "Spielordner nicht erkannt – bitte in den Einstellungen wählen.".to_string(),
        };
        Ok(Payload::Store {
            products,
            packs,
            manifest_dir,
        })
    }

    fn progress(
        &self,
        id: u64,
        step: &str,
        fraction: Option<f32>,
        queue: Option<Vec<(String, String, i32)>>,
    ) {
        let _ = self.evt_tx.send(Event::Progress {
            id,
            step: step.to_string(),
            fraction,
            queue,
        });
    }
}

fn normalize_remote(s: &str) -> String {
    s.chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .flat_map(|c| c.to_lowercase())
        .collect()
}

fn cached_image_path(cache_dir: &Path, url: &str) -> Option<PathBuf> {
    let dir = cache_dir.join("thumbs");
    let hash = sha256_hex(url.as_bytes());
    for ext in ["jpg", "png", "webp", "img"] {
        let p = dir.join(format!("{hash}.{ext}"));
        if p.is_file() {
            return Some(p);
        }
    }
    None
}

fn webp_bytes_to_jpeg(bytes: &[u8]) -> Option<Vec<u8>> {
    let img = image::load_from_memory(bytes).ok()?.to_rgb8();
    let mut out = Vec::new();
    let mut enc = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 92);
    enc.encode_image(&img).ok()?;
    Some(out)
}

/// Slint kann WebP nicht direkt laden. Bereits gecachte WebP-Dateien werden
/// beim Zugriff einmalig nach JPEG umgewandelt, damit auch alte Caches funktionieren.
fn convert_cached_to_jpeg(cache_dir: &Path, url: &str, path: &Path) -> Option<PathBuf> {
    let bytes = std::fs::read(path).ok()?;
    let jpeg = webp_bytes_to_jpeg(&bytes)?;
    let dir = cache_dir.join("thumbs");
    std::fs::create_dir_all(&dir).ok()?;
    let out = dir.join(format!("{}.jpg", sha256_hex(url.as_bytes())));
    if !out.exists() {
        std::fs::write(&out, jpeg).ok()?;
    }
    Some(out)
}

fn fetch_image_to_cache(url: &str, cache_dir: &Path) -> Option<String> {
    if url.trim().is_empty() {
        return None;
    }
    if let Some(p) = cached_image_path(cache_dir, url) {
        let ext = p
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or_default()
            .to_ascii_lowercase();
        if ext == "webp" || ext == "img" {
            if let Some(jpg) = convert_cached_to_jpeg(cache_dir, url, &p) {
                return Some(jpg.to_string_lossy().to_string());
            }
        }
        return Some(p.to_string_lossy().to_string());
    }
    let resp = ureq::get(url)
        .set(
            "User-Agent",
            "Mozilla/5.0 (Windows NT 10.0; Win64; x64) Sims4ContentManager/0.1",
        )
        .set("Accept", "image/jpeg,image/png,image/webp,*/*")
        .timeout(Duration::from_secs(15))
        .call()
        .ok()?;
    let mut bytes = Vec::new();
    let mut reader = resp.into_reader().take(5_000_000);
    use std::io::Read;
    reader.read_to_end(&mut bytes).ok()?;
    if bytes.len() < 32 {
        return None;
    }
    let ext = if bytes.starts_with(&[0x89, b'P', b'N', b'G']) {
        "png"
    } else if bytes.starts_with(&[0xFF, 0xD8]) {
        "jpg"
    } else if bytes.starts_with(b"RIFF") && &bytes[8..12] == b"WEBP" {
        "webp"
    } else {
        "img"
    };
    let dir = cache_dir.join("thumbs");
    std::fs::create_dir_all(&dir).ok()?;
    if ext == "webp" || ext == "img" {
        if let Some(jpeg) = webp_bytes_to_jpeg(&bytes) {
            let path = dir.join(format!("{}.jpg", sha256_hex(url.as_bytes())));
            if !path.exists() {
                std::fs::write(&path, &jpeg).ok()?;
            }
            return Some(path.to_string_lossy().to_string());
        }
    }
    let path = dir.join(format!("{}.{}", sha256_hex(url.as_bytes()), ext));
    if !path.exists() {
        std::fs::write(&path, &bytes).ok()?;
    }
    Some(path.to_string_lossy().to_string())
}

/// Wandelt einen Galerie-Link in eine Suchanfrage um (für Link einfügen).
pub fn link_to_search(link: &GalleryLink) -> Option<(String, Option<String>)> {
    match link {
        GalleryLink::Item(slug) => Some((slug.clone(), None)),
        GalleryLink::Creator(name) => Some((name.clone(), Some("creator".into()))),
        GalleryLink::Hashtag(tag) => Some((format!("#{tag}"), Some("hashtag".into()))),
        GalleryLink::Search(q) => Some((q.clone(), None)),
    }
}

pub fn parse_link(input: &str) -> Result<GalleryLink, String> {
    parse_gallery_input(input)
}
