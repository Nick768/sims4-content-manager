#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]
//! Slint-Oberfläche (Software-Renderer) für den Sims-4-Inhaltsmanager.

slint::include_modules!();

use sims4cm_core::error::AppError;
use sims4cm_core::game::GameInfo;
use sims4cm_core::paths::{detect_mods_dir, detect_tray_dir, docs_dir_from_tray, normalize_path, AppPaths};
use sims4cm_diagnostics::{LogAnalysis, ModScan};
use sims4cm_core::settings::AppSettings;
use sims4cm_gallery::models::{GalleryFilters, GallerySummary};
use sims4cm_gallery::tray::uuid2guid;
use sims4cm_store::{open_url, UpdateInfo, UpdatePlan};
use sims4cm_tray::{ContentEntry, DuplicateGroup, HistoryEntry, ValidationReport};
use slint::{Model, ModelRc, SharedString, Timer, TimerMode, VecModel};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender};
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use worker::{BatchSource, Cmd, Event, Payload, Service};

mod worker;

#[derive(Clone)]
struct ReqPack {
    code: String,
    name: String,
    kind: String,
}

#[derive(Clone)]
struct PendingDownload {
    slug: String,
    locale: String,
    tray: PathBuf,
    from_detail: bool,
}

type RowModel = Rc<VecModel<GalleryRow>>;
type ContentModel = Rc<VecModel<ContentItem>>;
type StoreModel = Rc<VecModel<StoreItem>>;

struct State {
    paths: AppPaths,
    settings: AppSettings,
    tray: Option<PathBuf>,
    game: GameInfo,
    tx: Sender<(u64, Cmd)>,
    next_id: u64,
    pending: HashMap<u64, u64>,
    // Galerie
    cards: Vec<GalleryCard>,
    gallery_columns: i32,
    selected_slugs: HashSet<String>,
    query: String,
    offset: usize,
    has_next: bool,
    sort_index: i32,
    type_index: i32,
    pack_code: Option<String>,
    filter_packs: Vec<FilterPack>,
    filters_loaded: bool,
    // Inhalte
    content_all: Vec<ContentEntry>,
    content_selected: HashSet<String>,
    content_query: String,
    content_type_index: i32,
    // Store
    store_loaded: bool,
    store_products: Vec<sims4cm_store::StoreProduct>,
    store_installed: HashSet<String>,
    pending_store: Option<(String, String)>,
    // Löschen
    pending_delete: Vec<String>,
    delete_single_key: Option<String>,
    // Cache Status
    last_error_text: String,
    installed_ids: HashSet<String>,
    cancel_flag: Option<Arc<AtomicBool>>,
    last_search_cmd: Option<Cmd>,
    last_detail_slug: Option<String>,
    detail_slug: String,
    detail_images: Vec<String>,
    detail_gallery_model: Option<Rc<VecModel<slint::Image>>>,
    detail_required_packs: Vec<ReqPack>,
    detail_missing_packs: Vec<ReqPack>,
    pending_download: Option<PendingDownload>,
    pack_queue: VecDeque<ReqPack>,
    pack_total: usize,
    update_checked_this_session: bool,
    latest_update: Option<UpdateInfo>,
    dup_keys_all: Vec<String>,
    // Mods
    mods_dir: Option<PathBuf>,
    mods: Option<ModScan>,
    mods_query: String,
    pending_mod_delete: Option<String>,
    // Fehlerprotokolle
    logs: Option<LogAnalysis>,
}

impl State {
    fn new(paths: AppPaths, tx: Sender<(u64, Cmd)>) -> Self {
        let settings = AppSettings::load(&paths.settings_file);
        let tray = detect_tray_dir(&settings);
        let mods_dir = detect_mods_dir(&settings, tray.as_deref());
        State {
            paths,
            settings,
            tray,
            game: GameInfo::default(),
            tx,
            next_id: 1,
            pending: HashMap::new(),
            cards: Vec::new(),
            gallery_columns: 3,
            selected_slugs: HashSet::new(),
            query: String::new(),
            offset: 0,
            has_next: false,
            sort_index: 0,
            type_index: 0,
            pack_code: None,
            filter_packs: Vec::new(),
            filters_loaded: false,
            content_all: Vec::new(),
            content_selected: HashSet::new(),
            content_query: String::new(),
            content_type_index: 1,
            store_loaded: false,
            store_products: Vec::new(),
            store_installed: HashSet::new(),
            pending_store: None,
            pending_delete: Vec::new(),
            delete_single_key: None,
            last_error_text: String::new(),
            installed_ids: HashSet::new(),
            cancel_flag: None,
            last_search_cmd: None,
            last_detail_slug: None,
            detail_images: Vec::new(),
            detail_gallery_model: None,
            detail_slug: String::new(),
            detail_required_packs: Vec::new(),
            detail_missing_packs: Vec::new(),
            pending_download: None,
            pack_queue: VecDeque::new(),
            pack_total: 0,
            update_checked_this_session: false,
            latest_update: None,
            dup_keys_all: Vec::new(),
            mods_dir,
            mods: None,
            mods_query: String::new(),
            pending_mod_delete: None,
            logs: None,
        }
    }

    fn send(&mut self, cmd: Cmd) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        let _ = self.tx.send((id, cmd));
        id
    }

    fn tray_or_err(&self, ui: &App) -> Option<PathBuf> {
        if let Some(t) = &self.tray {
            return Some(t.clone());
        }
        set_error(
            ui,
            &AppError::new(
                sims4cm_core::error::ErrorCode::Internal,
                "Der Sims-4-Ordner ist noch nicht gefunden",
                "Lege den Tray-Ordner in den Einstellungen fest.",
                "Kein Tray-Ordner bekannt",
            ),
        );
        None
    }

    fn missing_detail_packs(&self) -> Vec<ReqPack> {
        let installed: HashSet<String> = self
            .game
            .packs
            .iter()
            .map(|c| c.to_ascii_uppercase())
            .collect();
        self.detail_required_packs
            .iter()
            .filter(|p| !p.code.is_empty() && !installed.contains(&p.code.to_ascii_uppercase()))
            .cloned()
            .collect()
    }

    fn game_dir_for_packs(&self) -> Option<PathBuf> {
        self.game
            .install_dir
            .clone()
            .or_else(|| self.settings.game_dir.clone())
    }

    fn refresh_installed_ids(&mut self) {
        let mut ids = HashSet::new();
        for e in &self.content_all {
            if let Some(rid) = &e.remote_id {
                ids.insert(normalize(rid));
            }
        }
        self.installed_ids = ids;
        for c in self.cards.iter_mut() {
            if let Ok(g) = uuid2guid(&c.slug) {
                if self.installed_ids.contains(&normalize(&g)) {
                    c.installed = true;
                }
            }
        }
    }
}

fn normalize(s: &str) -> String {
    s.chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .flat_map(|c| c.to_lowercase())
        .collect()
}


fn game_executable(install_dir: Option<&std::path::Path>) -> Option<std::path::PathBuf> {
    let dir = install_dir?;
    for name in ["Game/Bin/TS4_x64.exe", "Game/Bin/TS4.exe", "TS4_x64.exe"] {
        let p = dir.join(name);
        if p.is_file() {
            return Some(p);
        }
    }
    None
}

fn msg(ui: &App, kind: i32, text: impl Into<SharedString>) {
    ui.set_status_kind(kind);
    ui.set_status_text(text.into());
}

fn set_error(ui: &App, err: &AppError) {
    let mut full = err.report_text();
    ui.set_error_title(err.title.clone().into());
    ui.set_error_action(err.user_action.clone().into());
    ui.set_error_code(err.code.clone().into());
    ui.set_error_report_id(err.report_id.clone().into());
    ui.set_error_retryable(err.retryable);
    ui.set_error_detail(full.clone().into());
    full.push_str("\n");
    ui.set_show_error(true);
    msg(ui, 1, format!("{}", err.title));
}

fn image_src(path: &str) -> String {
    if path.starts_with("http://") || path.starts_with("https://") || path.starts_with("file://") {
        return path.to_string();
    }
    let p = path.replace('\\', "/");
    if p.starts_with('/') {
        format!("file://{p}")
    } else {
        format!("file:///{p}")
    }
}

fn slint_image(src: &str) -> slint::Image {
    if src.is_empty() || src.starts_with("http://") || src.starts_with("https://") {
        return slint::Image::default();
    }
    let p = src.strip_prefix("file://").unwrap_or(src);
    let p = if cfg!(windows) && p.starts_with('/') && p.as_bytes().get(2) == Some(&b':') {
        &p[1..]
    } else {
        p
    };
    slint::Image::load_from_path(std::path::Path::new(p)).unwrap_or_default()
}

fn card_rows(cards: &[GalleryCard], type_index: i32, columns: i32) -> Vec<GalleryRow> {
    let wanted = match type_index {
        1 => Some("Haushalt"),
        2 => Some("Grundstück"),
        3 => Some("Raum"),
        4 => Some("Objekt"),
        _ => None,
    };
    let cols = columns.clamp(2, 6) as usize;
    let filtered: Vec<GalleryCard> = cards
        .iter()
        .filter(|c| wanted.map(|w| c.kind.as_str() == w).unwrap_or(true))
        .cloned()
        .collect();
    filtered
        .chunks(cols)
        .map(|chunk| {
            let mut items: Vec<GalleryCard> = chunk.to_vec();
            while items.len() < cols {
                items.push(GalleryCard {
                    slug: "".into(),
                    title: "".into(),
                    creator: "".into(),
                    kind: "".into(),
                    meta: "".into(),
                    thumb: slint::Image::default(),
                    thumb_key: "".into(),
                    installed: false,
                    selected: false,
                });
            }
            GalleryRow {
                items: ModelRc::new(VecModel::from(items)),
            }
        })
        .collect()
}

fn refresh_cards(ui: &App, st: &State) {
    let rows = card_rows(&st.cards, st.type_index, st.gallery_columns);
    ui.set_cards_rows(ModelRc::new(VecModel::from(rows)));
    ui.set_gallery_selected_count(
        st.cards
            .iter()
            .filter(|c| c.selected && !c.slug.is_empty())
            .count() as i32,
    );
    ui.set_has_more(st.has_next);
}

/// Aktualisiert nur die Karte mit dem passenden Thumbnail-Schlüssel im bestehenden
/// Modell. Ein kompletter Modell-Neuaufbau pro Bild ließ die UI bei 24 Bildern
/// mehrere Sekunden pro Bild einfrieren.
fn update_card_image(ui: &App, key: &str, img: &slint::Image) {
    let model = ui.get_cards_rows();
    for r in 0..model.row_count() {
        let Some(row) = model.row_data(r) else {
            continue;
        };
        for c in 0..row.items.row_count() {
            let Some(mut card) = row.items.row_data(c) else {
                continue;
            };
            if !card.slug.is_empty() && card.thumb_key == key {
                card.thumb = img.clone();
                row.items.set_row_data(c, card);
            }
        }
    }
}
/// Aktualisiert genau ein Store-Produkt im bestehenden Modell (statt aller
/// Produkte), sobald sein Bild fertig geladen ist.
fn update_store_image(ui: &App, url: &str, img: &slint::Image) {
    let model = ui.get_store_items();
    for i in 0..model.row_count() {
        let Some(mut item) = model.row_data(i) else {
            continue;
        };
        if item.url == url {
            item.image = img.clone();
            model.set_row_data(i, item);
        }
    }
}

fn content_item(ui: &App, st: &State, e: &ContentEntry) -> ContentItem {
    let thumb = st
        .tray
        .as_ref()
        .map(|t| {
            let lib = sims4cm_tray::Library::open(&st.paths.library_db, t.clone());
            lib.ok()
                .and_then(|l| {
                    l.entry_thumbnail(e)
                        .map(|p| p.to_string_lossy().to_string())
                })
                .unwrap_or_default()
        })
        .unwrap_or_default();
    let badge = if e.orphan {
        "Verwaist".to_string()
    } else if e.managed.is_some() {
        "App".to_string()
    } else {
        "Spiel".to_string()
    };
    let file_names: Vec<String> = e.files.iter().map(|f| f.name.clone()).collect();
    let meta = format!(
        "{} Dateien · {} · {}",
        e.files.len(),
        format_size(e.size_bytes),
        if e.creator.is_empty() {
            "unbekannt"
        } else {
            &e.creator
        }
    );
    ContentItem {
        key: e.key.clone().into(),
        title: if e.name.is_empty() {
            "Ohne Namen".into()
        } else {
            e.name.clone().into()
        },
        creator: e.creator.clone().into(),
        kind: e.type_label.clone().into(),
        meta: meta.into(),
        badge: badge.into(),
        managed: e.managed.is_some(),
        thumb: slint_image(&image_src(&thumb)),
        selected: st.content_selected.contains(&e.key),
        files: file_names.join(", ").into(),
    }
}

fn refresh_content(ui: &App, st: &State) {
    let q = st.content_query.to_lowercase();
    let wanted = match st.content_type_index {
        1 => None,
        2 => Some("Haushalt"),
        3 => Some("Grundstück"),
        4 => Some("Raum"),
        5 => Some("Objekt"),
        _ => None,
    };
    let items: Vec<ContentItem> = st
        .content_all
        .iter()
        .filter(|e| {
            wanted.map(|w| e.type_label == w).unwrap_or(true)
                && (q.is_empty()
                    || e.name.to_lowercase().contains(&q)
                    || e.creator.to_lowercase().contains(&q))
        })
        .map(|e| content_item(ui, st, e))
        .collect();
    let selected_count = items.iter().filter(|i| i.selected).count() as i32;
    ui.set_content_items(ModelRc::new(VecModel::from(items.clone())));
    ui.set_content_total_count(items.len() as i32);
    ui.set_content_selected_count(selected_count);
}

fn format_size(bytes: u64) -> String {
    if bytes >= 1024 * 1024 {
        format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0))
    } else if bytes >= 1024 {
        format!("{:.0} KB", bytes as f64 / 1024.0)
    } else {
        format!("{bytes} B")
    }
}

fn sort_value(idx: i32) -> &'static str {
    match idx {
        1 => "favorites:desc",
        2 => "downloads:desc",
        _ => "date:desc",
    }
}

fn locale_of(st: &State) -> String {
    match st.settings.locale.as_str() {
        "en" | "en-US" => "en".into(),
        _ => "de".into(),
    }
}

fn format_ts(ts: i64) -> String {
    // Einfache, lokale Näherung: UTC-Datum + Uhrzeit.
    let secs = if ts < 0 { 0 } else { ts as u64 };
    let days = secs / 86400;
    let rem = secs % 86400;
    // Zivil aus Tage seit 1970 (Howard Hinnant).
    let z = days as i64 + 719468;
    let era = if z >= 0 { z } else { z - 146096 } / 146097;
    let doe = (z - era * 146097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    format!(
        "{:02}.{:02}.{} {:02}:{:02}",
        d,
        m,
        y,
        rem / 3600,
        (rem % 3600) / 60
    )
}

/// Startet das vorbereitete Update-Skript losgelöst vom UI-Prozess; der
/// Aufrufer beendet danach den aktuellen Prozess, damit das Skript die EXE
/// austauschen kann.
fn spawn_update_script(plan: &UpdatePlan) {
    let _ = &plan.staging_dir;
    let _ = &plan.install_dir;
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let _ = std::process::Command::new("cmd")
            .arg("/C")
            .arg(&plan.script_path)
            .creation_flags(CREATE_NO_WINDOW)
            .spawn();
    }
    #[cfg(not(windows))]
    {
        let _ = std::process::Command::new("sh")
            .arg(&plan.script_path)
            .spawn();
    }
}

fn main() -> Result<(), slint::PlatformError> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "--selftest") {
        let json = args.iter().any(|a| a == "--json");
        let paths = AppPaths::resolve();
        let http = sims4cm_core::http::HttpClient::new(paths.endpoints());
        let report = sims4cm_gallery::canary::run_canary(&http, "de");
        if json {
            println!(
                "{}",
                serde_json::to_string_pretty(&report).unwrap_or_default()
            );
        } else {
            println!("Selbsttest (live): {}", report.summary);
            for c in &report.checks {
                println!(
                    "  [{}] {:<24} {} ({} ms){}{}",
                    c.status,
                    c.endpoint,
                    c.message,
                    c.elapsed_ms,
                    if c.breaking { " BREAKING" } else { "" },
                    c.schema_path
                        .as_ref()
                        .map(|p| format!(" Pfad {p}"))
                        .unwrap_or_default()
                );
            }
            for d in report.drift_messages() {
                println!("{d}");
            }
            println!("Exit-Code: {}", report.exit_code);
        }
        std::process::exit(report.exit_code);
    }
    let paths = AppPaths::resolve();
    let _ = paths.ensure_dirs();
    sims4cm_core::logging::install_panic_logger(&paths.logs_dir);
    let (tx, rx): (Sender<(u64, Cmd)>, Receiver<Event>) = worker::spawn(paths.clone());
    let st = Rc::new(RefCell::new(State::new(paths.clone(), tx)));

    let ui = App::new()?;
    ui.set_app_version(env!("CARGO_PKG_VERSION").into());
    ui.set_settings_tray_text(
        st.borrow()
            .tray
            .as_ref()
            .map(|p| p.display().to_string())
            .unwrap_or_default()
            .into(),
    );
    ui.set_settings_game_text(
        st.borrow()
            .settings
            .game_dir
            .as_ref()
            .map(|p| p.display().to_string())
            .unwrap_or_default()
            .into(),
    );
    ui.set_settings_mods_text(
        st.borrow()
            .mods_dir
            .as_ref()
            .map(|p| p.display().to_string())
            .unwrap_or_default()
            .into(),
    );
    ui.set_settings_version_text(
        st.borrow()
            .settings
            .game_version_manual
            .clone()
            .unwrap_or_default()
            .into(),
    );
    ui.set_settings_locale_index(if st.borrow().settings.locale.starts_with("en") {
        1
    } else {
        0
    });
    ui.set_settings_delete_to_trash(st.borrow().settings.delete_to_trash);

    wire_callbacks(&ui, &st);

    // Startdiagnose
    {
        let mut s = st.borrow_mut();
        // Sofort beim Start erste Galerie-Inhalte laden, damit die Startseite nicht leer bleibt.
        do_search(&ui, &mut s, false);
        if !s.paths.settings_file.exists() {
            let tray = detect_tray_dir(&s.settings);
            if let Some(t) = &tray {
                s.settings.tray_dir = Some(t.clone());
                let _ = s.settings.save(&s.paths.settings_file);
            }
        }
        if let Some(t) = s.tray.clone() {
            ui.set_tray_status_text(format!("Tray: {}", t.display()).into());
            ui.set_tray_found(true);
            let scan_id = s.send(Cmd::Scan { tray: t });
            s.pending.insert(scan_id, 100);
        } else {
            ui.set_tray_found(false);
            ui.set_tray_status_text(
                "Sims-4-Ordner nicht gefunden – bitte in den Einstellungen wählen.".into(),
            );
        }
        let locale = locale_of(&s);
        let game_dir = s.settings.game_dir.clone();
        let game_version = s.settings.game_version_manual.clone();
        let game_id = s.send(Cmd::Game {
            install_dir: game_dir.clone(),
            version: game_version,
        });
        s.pending.insert(game_id, 103);
        let filters_id = s.send(Cmd::Filters { locale });
        s.pending.insert(filters_id, 101);
        let store_locale = locale_of(&s);
        let store_id = s.send(Cmd::Store {
            locale: store_locale,
            game_dir,
        });
        s.pending.insert(store_id, 102);
        if let Some(m) = s.mods_dir.clone() {
            ui.set_mods_dir_text(m.display().to_string().into());
            let id = s.send(Cmd::ModsScan { mods_dir: m });
            s.pending.insert(id, 40);
        }
        if let Some(docs) = docs_dir_from_tray(s.tray.as_deref()) {
            ui.set_logs_dir_text(docs.display().to_string().into());
            let mods = s.mods_dir.clone();
            let id = s.send(Cmd::LogsScan {
                docs_dir: docs,
                mods_dir: mods,
            });
            s.pending.insert(id, 41);
        }
    }

    // Ereignis-Polling (100 ms)
    {
        let ui_weak = ui.as_weak();
        let st2 = st.clone();
        let rx = RefCell::new(rx);
        let timer = Timer::default();
        timer.start(TimerMode::Repeated, Duration::from_millis(100), move || {
            let ui = match ui_weak.upgrade() {
                Some(u) => u,
                None => return,
            };
            loop {
                let ev = match rx.borrow().try_recv() {
                    Ok(e) => e,
                    Err(_) => break,
                };
                handle_event(&ui, &st2, ev);
            }
        });
        // Timer muss am Leben bleiben.
        std::mem::forget(timer);
    }

    if let Some(tray) = st.borrow().tray.clone() {
        if !tray.exists() {
            msg(
                &ui,
                2,
                "Tray-Ordner existiert noch nicht – wird bei Bedarf angelegt.",
            );
        }
    }

    ui.run()
}

fn handle_event(ui: &App, st_rc: &Rc<RefCell<State>>, ev: Event) {
    let mut st = st_rc.borrow_mut();
    match ev {
        Event::Progress {
            id,
            step,
            fraction,
            queue,
        } => {
            let _ = id;
            ui.set_busy(true);
            ui.set_busy_text(step.into());
            if let Some(f) = fraction {
                ui.set_busy_fraction(f);
            }
            if let Some(q) = queue {
                let items: Vec<QueueItem> = q
                    .into_iter()
                    .map(|(title, status, state)| QueueItem {
                        title: title.into(),
                        status: status.into(),
                        state,
                    })
                    .collect();
                ui.set_queue_items(ModelRc::new(VecModel::from(items)));
            }
        }
        Event::Failed { id, error } => {
            let kind = st.pending.remove(&id).unwrap_or(0);
            if kind == 0
                || kind == 1
                || kind == 2
                || kind == 10
                || kind == 11
                || kind == 20
                || kind == 21
                || kind == 40
            {
                ui.set_busy(false);
                ui.set_busy_fraction(0.0);
            }
            if kind == 10 {
                ui.set_batch_running(false);
            }
            if kind == 20 {
                ui.set_detail_download_label("Herunterladen".into());
            }
            if kind == 21 {
                st.pending_download = None;
            }
            if kind == 40 {
                st.pack_queue.clear();
                st.pack_total = 0;
                ui.set_detail_download_label("Herunterladen".into());
                if let Some(pd) = st.pending_download.take() {
                    msg(
                        ui,
                        0,
                        format!(
                            "Pack-Installation fehlgeschlagen ({}). Inhalt wird trotzdem geladen …",
                            error.title
                        ),
                    );
                    begin_download(ui, &mut st, pd);
                    return;
                }
            }
            if kind == 31 {
                ui.set_store_loading(false);
                ui.set_store_status(error.title.clone().into());
            }
            st.last_error_text = error.report_text();
            if kind == 5 {
                ui.set_update_installing(false);
                ui.set_update_status(format!("Update fehlgeschlagen: {}", error.title).into());
            }
            match kind {
                // Hintergrundaufgaben (Auto-Update, Startdiagnose) nicht als Modal stören.
                0 => {
                    ui.set_update_status(error.title.clone().into());
                    return;
                }
                101 => {
                    msg(
                        ui,
                        2,
                        format!("Filter konnten nicht geladen werden: {}", error.title),
                    );
                    return;
                }
                102 => {
                    ui.set_store_loading(false);
                    ui.set_store_status(error.title.clone().into());
                    return;
                }
                103 => {
                    ui.set_game_version_text(error.title.clone().into());
                    return;
                }
                _ => {}
            }
            set_error(ui, &error);
        }
        Event::Done { id, payload } => {
            let kind = st.pending.remove(&id).unwrap_or(0);
            handle_payload(ui, &mut st, kind, payload);
        }
    }
}

fn handle_payload(ui: &App, st: &mut State, kind: u64, payload: Payload) {
    match payload {
        Payload::None => {}
        Payload::Scan(entries) => {
            if kind != 100 && kind != 0 {
                // Refresh nach Aktion: auch installierte Karten aktualisieren.
            }
            st.content_all = entries;
            st.refresh_installed_ids();
            refresh_content(ui, st);
            refresh_cards(ui, st);
            if kind == 100 {
                ui.set_tray_found(true);
                if let Some(t) = &st.tray {
                    ui.set_tray_status_text(format!("Tray verbunden: {}", t.display()).into());
                }
                msg(
                    ui,
                    0,
                    format!("{} Inhalte in deinem Spiel gefunden.", st.content_all.len()),
                );
            }
        }
        Payload::Filters(filters) => {
            st.filters_loaded = true;
            apply_filters(ui, st, filters);
        }
        Payload::Search {
            items,
            has_next,
            offset,
        } => {
            ui.set_searching(false);
            ui.set_busy(false);
            ui.set_busy_fraction(0.0);
            st.has_next = has_next;
            st.offset = offset + items.len();
            let urls: Vec<String> = items
                .iter()
                .filter_map(|s| s.thumbnail_url.clone())
                .collect();
            let installed = &st.installed_ids;
            let cards: Vec<GalleryCard> = items
                .into_iter()
                .map(|s| summary_to_card(&s, installed, st))
                .collect();
            if offset == 0 {
                st.cards = cards;
            } else {
                st.cards.extend(cards);
            }
            refresh_cards(ui, st);
            for url in urls {
                st.send(Cmd::FetchImage { url });
            }
            if st.cards.is_empty() {
                msg(
                    ui,
                    2,
                    "Nichts gefunden. Versuch es mit einem anderen Suchbegriff.",
                );
            } else {
                msg(ui, 2, format!("{} Ideen gefunden.", st.cards.len()));
            }
        }
        Payload::Detail { detail, installed } => {
            if detail.slug.is_empty() {
                return;
            }
            st.detail_slug = detail.slug.clone();
            if let Some(card) = st.cards.iter().find(|c| c.slug == detail.slug) {
                let mut c = card.clone();
                c.installed = installed;
                apply_detail(ui, st, &detail, installed);
                // Karte aktualisieren
                if let Some(slot) = st.cards.iter_mut().find(|x| x.slug == detail.slug) {
                    *slot = c;
                }
                refresh_cards(ui, st);
            } else {
                apply_detail(ui, st, &detail, installed);
            }
            if kind == 21 {
                if let Some(pd) = st.pending_download.take() {
                    if pd.slug == detail.slug {
                        let missing = st.missing_detail_packs();
                        if missing.is_empty() {
                            begin_download(ui, st, pd);
                        } else {
                            ui.set_busy(false);
                            ui.set_busy_fraction(0.0);
                            st.detail_missing_packs = missing.clone();
                            open_dependency_dialog(ui, &detail.name, &missing, st);
                            st.pending_download = Some(pd);
                        }
                    } else {
                        ui.set_busy(false);
                        ui.set_busy_fraction(0.0);
                        st.pending_download = Some(pd);
                    }
                } else {
                    ui.set_busy(false);
                    ui.set_busy_fraction(0.0);
                }
                return;
            }
            ui.set_show_detail(true);
            let urls: Vec<String> = detail.images.clone();
            for url in urls {
                st.send(Cmd::FetchImage { url });
            }
        }
        Payload::Installed {
            title,
            already,
            entry: _,
        } => {
            ui.set_busy(false);
            ui.set_busy_fraction(0.0);
            ui.set_detail_download_label("Nochmal laden (ersetzt nicht)".into());
            if already {
                ui.set_success_title("Schon da!".into());
                ui.set_success_text(format!("{title} ist bereits in deiner Bibliothek.").into());
            } else {
                ui.set_success_title("Fertig!".into());
                ui.set_success_text(format!(
                    "{title} ist jetzt in deiner Bibliothek. Starte Sims 4 und schau unter „Meine Bibliothek“."
                ).into());
            }
            ui.set_show_detail(false);
            ui.set_show_success(true);
            if let Some(t) = st.tray.clone() {
                let scan_id = st.send(Cmd::Scan { tray: t });
                st.pending.insert(scan_id, 0);
            }
            let _ = st_rc_unused();
        }
        Payload::BatchDone {
            installed,
            skipped,
            failed,
            cancelled,
        } => {
            ui.set_busy(false);
            ui.set_busy_fraction(0.0);
            ui.set_batch_running(false);
            st.cancel_flag = None;
            let mut text = format!("{installed} installiert, {skipped} übersprungen");
            if !failed.is_empty() {
                text.push_str(&format!(", {} Fehler", failed.len()));
            }
            if cancelled {
                text.push_str(" – abgebrochen");
            }
            msg(ui, if failed.is_empty() { 0 } else { 1 }, text.clone());
            ui.set_success_title(if cancelled { "Abgebrochen" } else { "Fertig!" }.into());
            ui.set_success_text(
                format!("{text}\nStarte Sims 4 und schau in deine Bibliothek.").into(),
            );
            ui.set_show_success(true);
            if let Some(t) = st.tray.clone() {
                let scan_id = st.send(Cmd::Scan { tray: t });
                st.pending.insert(scan_id, 0);
            }
        }
        Payload::Deleted(res) => {
            msg(
                ui,
                0,
                format!(
                    "Gelöscht: {} Inhalte ({} Dateien){}",
                    res.deleted_keys.len(),
                    res.deleted_files,
                    if res.used_trash {
                        " – im Papierkorb"
                    } else {
                        ""
                    }
                ),
            );
            st.content_selected.clear();
            if let Some(t) = st.tray.clone() {
                let scan_id = st.send(Cmd::Scan { tray: t });
                st.pending.insert(scan_id, 0);
            }
            ui.set_show_delete_confirm(false);
        }
        Payload::Duplicates { groups, orphans } => {
            let mut items = Vec::new();
            let mut all_keys = Vec::new();
            for g in &groups {
                for (i, k) in g.keys.iter().enumerate() {
                    items.push(DuplicateItem {
                        key: k.clone().into(),
                        title: g.names.get(i).cloned().unwrap_or_else(|| "?".into()).into(),
                        meta: format!("{} – Gruppe {}", g.reason, g.keys.len()).into(),
                    });
                    if i > 0 {
                        all_keys.push(k.clone());
                    }
                }
            }
            for o in &orphans {
                items.push(DuplicateItem {
                    key: o.key.clone().into(),
                    title: if o.name.is_empty() {
                        "Ohne Namen".into()
                    } else {
                        o.name.clone().into()
                    },
                    meta: "Verwaiste Dateien (kein passender Eintrag)".into(),
                });
                all_keys.push(o.key.clone());
            }
            st.dup_keys_all = all_keys;
            if items.is_empty() {
                meta(ui, "Keine Duplikate gefunden.");
            } else {
                ui.set_duplicate_items(ModelRc::new(VecModel::from(items)));
                ui.set_show_duplicates(true);
            }
        }
        Payload::Validated(list) => {
            let mut items = Vec::new();
            let mut bad = 0;
            for (key, name, report) in list {
                let ok = report.problems.is_empty();
                if !ok {
                    bad += 1;
                }
                items.push(ValidationItem {
                    title: if name.is_empty() {
                        key.clone()
                    } else {
                        name.clone()
                    }
                    .into(),
                    status: if ok {
                        "In Ordnung".into()
                    } else {
                        format!("{} Probleme", report.problems.len()).into()
                    },
                    ok,
                    detail: if report.problems.is_empty() {
                        format!("{} Probleme", report.problems.len()).into()
                    } else {
                        report.problems.join("\n").into()
                    },
                });
            }
            ui.set_validation_summary(
                format!(
                    "{} Inhalte geprüft, {} mit Auffälligkeiten.",
                    items.len(),
                    bad
                )
                .into(),
            );
            ui.set_validation_items(ModelRc::new(VecModel::from(items)));
            ui.set_show_validation(true);
        }
        Payload::Backup { files, out } => {
            msg(
                ui,
                0,
                format!("Sicherung erstellt: {} ({} Dateien)", out.display(), files),
            );
            ui.set_success_title("Sicherung fertig!".into());
            ui.set_success_text(format!("Gespeichert unter:\n{}", out.display()).into());
            ui.set_show_success(true);
        }
        Payload::Imported { count, what } => {
            msg(
                ui,
                0,
                format!("Importiert: {} Einträge aus {}", count, what),
            );
            if let Some(t) = st.tray.clone() {
                let scan_id = st.send(Cmd::Scan { tray: t });
                st.pending.insert(scan_id, 0);
            }
        }
        Payload::History { entries, exported } => {
            let items: Vec<HistoryItem> = entries
                .into_iter()
                .map(|h| HistoryItem {
                    when: format_ts(h.ts).into(),
                    action: action_label(&h.action).into(),
                    name: h.item_name.into(),
                    detail: h.detail.unwrap_or_default().into(),
                })
                .collect();
            ui.set_history_items(ModelRc::new(VecModel::from(items)));
            ui.set_show_history(true);
            if let Some(p) = exported {
                msg(ui, 0, format!("Verlauf gespeichert: {}", p.display()));
            }
        }
        Payload::Store {
            products,
            packs,
            manifest_dir,
        } => {
            ui.set_store_loading(false);
            st.store_loaded = true;
            st.store_installed = packs.into_iter().collect();
            st.store_products = products.clone();
            let items: Vec<StoreItem> = products
                .iter()
                .map(|p| StoreItem {
                    code: p.pack_code.clone().unwrap_or_default().into(),
                    title: clean_store_title(&p.title).into(),
                    kind: p
                        .pack_code
                        .as_deref()
                        .map(store_kind)
                        .unwrap_or("Pack")
                        .into(),
                    price: p.price.clone().unwrap_or_else(|| "–".into()).into(),
                    status: if p.installed {
                        "Installiert".into()
                    } else {
                        "Nicht installiert".into()
                    },
                    installed: p.installed,
                    image: p
                        .image_url
                        .as_deref()
                        .map(|u| slint_image(&image_src(u)))
                        .unwrap_or_default(),
                    url: p.store_url.clone().into(),
                })
                .collect();
            ui.set_store_items(ModelRc::new(VecModel::from(items)));
            for url in products.iter().filter_map(|p| p.image_url.clone()) {
                st.send(Cmd::FetchImage { url });
            }
            ui.set_store_status(
                format!(
                    "{} Produkte geladen. {}",
                    st.store_products.len(),
                    manifest_dir
                )
                .into(),
            );
        }
        Payload::Game(info) => {
            let version = info
                .version
                .as_ref()
                .map(|v| v.display())
                .unwrap_or_else(|| "Unbekannt".into());
            ui.set_game_found(info.install_dir.is_some() || info.version.is_some());
            ui.set_game_exe_found(game_executable(info.install_dir.as_deref()).is_some());
            let text = match &info.version {
                Some(v) => {
                    let src = info.version_source.clone().unwrap_or_default();
                    format!(
                        "Sims 4 Version {} ({})",
                        v.display(),
                        if src.is_empty() { "erkannt" } else { &src }
                    )
                }
                None => "Spielversion nicht erkannt – in den Einstellungen eintragen".to_string(),
            };
            ui.set_game_version_text(text.into());
            ui.set_settings_game_status(
                format!(
                    "Spielordner: {} · Packs: {}",
                    info.install_dir
                        .as_ref()
                        .map(|p| p.display().to_string())
                        .unwrap_or_else(|| "nicht gefunden".into()),
                    info.packs.len()
                )
                .into(),
            );
            st.game = info;
            // Falls die Store-Seite bereits offen ist, Installationsstatus aktualisieren.
            if ui.get_page() == 2 {
                let locale = locale_of(st);
                let game_dir = st.game.install_dir.clone();
                ui.set_store_loading(true);
                let id = st.send(Cmd::Store { locale, game_dir });
                st.pending.insert(id, 31);
            }
            // Auto-Update-Check 1×/Tag
            if !st.update_checked_this_session {
                st.update_checked_this_session = true;
                let now = SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .map(|d| d.as_secs() as i64)
                    .unwrap_or(0);
                let due = st
                    .settings
                    .last_update_check
                    .map(|t| now - t > 86400)
                    .unwrap_or(true);
                if due {
                    st.send(Cmd::CheckUpdate);
                }
            }
        }
        Payload::PackInstalled(report) => {
            if kind == 40 {
                let code = report.code.to_ascii_uppercase();
                if !st.game.packs.iter().any(|c| c.eq_ignore_ascii_case(&code)) {
                    st.game.packs.push(code);
                }
                msg(
                    ui,
                    0,
                    format!(
                        "Pack {} installiert ({} Dateien).",
                        report.code, report.files
                    ),
                );
                st.pack_queue.pop_front();
                if st.pack_queue.is_empty() {
                    if let Some(pd) = st.pending_download.take() {
                        begin_download(ui, st, pd);
                    } else {
                        ui.set_busy(false);
                        ui.set_busy_fraction(0.0);
                    }
                } else {
                    start_next_pack(ui, st);
                }
                return;
            }
            msg(
                ui,
                0,
                format!(
                    "Pack {} installiert: {} Dateien, Backup: {}",
                    report.code,
                    report.files,
                    report.backup_zip.unwrap_or_else(|| "–".into())
                ),
            );
            ui.set_success_title("Pack installiert!".into());
            ui.set_success_text(
                format!(
                    "{} wurde nach {} entpackt ({} Dateien).\nHinweis: experimentelle Funktion – bitte im Spiel prüfen.",
                    report.code, report.dest, report.files
                )
                .into(),
            );
            ui.set_show_success(true);
        }
        Payload::PacksImported { reports, source } => {
            if kind == 41 {
                let mut files = 0usize;
                let mut bytes = 0u64;
                for r in &reports {
                    files += r.files;
                    bytes += r.bytes;
                    let code = r.code.to_ascii_uppercase();
                    if !st.game.packs.iter().any(|c| c.eq_ignore_ascii_case(&code)) {
                        st.game.packs.push(code);
                    }
                }
                msg(
                    ui,
                    0,
                    format!(
                        "{} Packs aus der EA-Basisinstallation übernommen ({} Dateien, {} MB).",
                        reports.len(),
                        files,
                        bytes / (1024 * 1024)
                    ),
                );
                ui.set_store_status(
                    format!(
                        "{} Packs aus {} übernommen – {} Dateien, {} MB.",
                        reports.len(),
                        source,
                        files,
                        bytes / (1024 * 1024)
                    )
                    .into(),
                );
                ui.set_store_loading(true);
                let locale = locale_of(st);
                let game_dir = st
                    .game
                    .install_dir
                    .clone()
                    .or_else(|| st.settings.game_dir.clone());
                let id = st.send(Cmd::Store { locale, game_dir });
                st.pending.insert(id, 31);
            }
        }
        Payload::Update(info) => {
            let now = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_secs() as i64)
                .unwrap_or(0);
            st.settings.last_update_check = Some(now);
            let _ = st.settings.save(&st.paths.settings_file);
            ui.set_update_installing(false);
            if info.is_newer
                && st.settings.skipped_update_version.as_deref() != Some(info.version.as_str())
            {
                ui.set_update_status(
                    format!(
                        "Neue Version {} verfügbar (du hast {}).",
                        info.version,
                        env!("CARGO_PKG_VERSION")
                    )
                    .into(),
                );
                ui.set_update_url(info.url.clone().into());
                ui.set_update_version(info.version.clone().into());
                ui.set_update_notes(info.notes.clone().into());
                ui.set_update_available(true);
                st.latest_update = Some(info);
            } else {
                ui.set_update_status("Deine Version ist aktuell.".into());
                ui.set_update_available(false);
                ui.set_update_version("".into());
                ui.set_update_notes("".into());
                st.latest_update = None;
            }
        }
        Payload::UpdateReady(plan) => {
            spawn_update_script(&plan);
            ui.set_update_status("Update wird installiert – das Fenster wird neu gestartet …".into());
            std::process::exit(0);
        }
        Payload::Image { key, path } => {
            if let Some(p) = path {
                let src = image_src(&p);
                let img = slint_image(&src);
                if let Some(idx) = st.detail_images.iter().position(|u| u == &key) {
                    if let Some(model) = &st.detail_gallery_model {
                        if idx < model.row_count() {
                            model.set_row_data(idx, img.clone());
                        }
                    }
                }
                let mut card_changed = false;
                for c in st.cards.iter_mut() {
                    if c.thumb_key == key {
                        c.thumb = img.clone();
                        card_changed = true;
                    }
                }
                if card_changed {
                    update_card_image(ui, &key, &img);
                }
                let mut store_url: Option<String> = None;
                for p in st.store_products.iter_mut() {
                    if p.image_url.as_deref() == Some(key.as_str()) {
                        p.image_url = Some(src.clone());
                        store_url = Some(p.store_url.clone());
                    }
                }
                if let Some(url) = store_url {
                    update_store_image(ui, &url, &img);
                }
            }
        }
        Payload::Canary(_) => {}
        Payload::Mods { scan, note } => {
            st.mods = Some(scan);
            ui.set_mods_loading(false);
            refresh_mods_ui(ui, st, &note);
        }
        Payload::Logs(analysis) => {
            st.logs = Some(analysis);
            ui.set_logs_loading(false);
            refresh_logs_ui(ui, st);
        }
    }
}

fn st_rc_unused() {}

fn fmt_size(bytes: u64) -> String {
    if bytes >= 1024 * 1024 {
        format!("{:.1} MB", bytes as f64 / 1024.0 / 1024.0)
    } else if bytes >= 1024 {
        format!("{:.0} KB", bytes as f64 / 1024.0)
    } else {
        format!("{bytes} B")
    }
}

fn fmt_when(modified: Option<i64>) -> String {
    let Some(ts) = modified else {
        return "Datum unbekannt".into();
    };
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    let diff = (now - ts).max(0);
    if diff < 3600 {
        "vor wenigen Minuten".into()
    } else if diff < 86_400 {
        format!("vor {} Std.", diff / 3600)
    } else if diff < 86_400 * 30 {
        format!("vor {} Tagen", diff / 86_400)
    } else {
        format!("vor {} Monaten", diff / (86_400 * 30))
    }
}

fn mod_kind_label(kind: &str) -> &'static str {
    match kind {
        "package" => "PKG",
        "script" => "PY",
        "other" => "DATEI",
        _ => "MOD",
    }
}

fn refresh_mods_ui(ui: &App, st: &mut State, note: &str) {
    let Some(scan) = &st.mods else {
        return;
    };
    ui.set_mods_dir_text(scan.mods_dir.display().to_string().into());
    let s = &scan.summary;
    ui.set_mods_total(s.total as i32);
    ui.set_mods_enabled(s.enabled as i32);
    ui.set_mods_disabled(s.disabled as i32);
    ui.set_mods_packages(s.packages as i32);
    ui.set_mods_scripts(s.scripts as i32);
    ui.set_mods_warnings(s.warnings as i32);
    ui.set_mods_invalid(s.invalid as i32);
    ui.set_mods_duplicates(s.duplicates as i32);
    ui.set_mods_conflicts(scan.name_conflicts.len() as i32);
    let status = if !scan.exists {
        format!("Mods-Ordner nicht gefunden: {} – bitte in den Einstellungen wählen.", scan.mods_dir.display())
    } else if note.is_empty() {
        format!(
            "{} Mods gefunden: {} aktiv, {} deaktiviert, {} auffällig, {} Duplikat(e), {} Namenskonflikt(e).",
            s.total, s.enabled, s.disabled, s.invalid, s.duplicates, scan.name_conflicts.len()
        )
    } else {
        format!("{note} · jetzt {} Mods im Ordner.", s.total)
    };
    ui.set_mods_status(status.into());
    let q = st.mods_query.to_lowercase();
    let first_seen = sims4cm_tray::Library::open(&st.paths.library_db, st.paths.data_dir.clone())
        .map(|l| l.mod_first_seen())
        .unwrap_or_default();
    let items: Vec<ModItem> = scan
        .entries
        .iter()
        .filter(|e| {
            q.is_empty()
                || e.name.to_lowercase().contains(&q)
                || e.rel.to_lowercase().contains(&q)
                || e.folder.to_lowercase().contains(&q)
        })
        .map(|e| {
            let state = if !e.enabled {
                "Deaktiviert".to_string()
            } else if !e.valid {
                "Beschädigt/ungültig".to_string()
            } else if !e.issues.is_empty() {
                "Aktiv – Hinweis".to_string()
            } else {
                "Aktiv".to_string()
            };
            ModItem {
                key: e.path.to_string_lossy().to_string().into(),
                title: e.name.clone().into(),
                folder: if e.folder.is_empty() {
                    "Mods".into()
                } else {
                    e.folder.clone().into()
                },
                kind: mod_kind_label(&e.kind).into(),
                size: fmt_size(e.size).into(),
                meta: first_seen
                    .get(&e.path.to_string_lossy().to_string())
                    .map(|ts| {
                        format!(
                            "zuerst gesehen {} · geändert {}",
                            fmt_when(Some(*ts)),
                            fmt_when(e.modified)
                        )
                    })
                    .unwrap_or_else(|| fmt_when(e.modified))
                    .into(),
                state: state.into(),
                issues: e.issues.join(" · ").into(),
                toggle_label: if e.enabled { "Deaktivieren" } else { "Aktivieren" }.into(),
                enabled: e.enabled,
                valid: e.valid,
            }
        })
        .collect();
    ui.set_mod_items(ModelRc::new(VecModel::from(items)));
}

fn log_correlation_hint(paths: &AppPaths, modified: Option<i64>) -> String {
    let ts = modified.unwrap_or_else(|| {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0)
    });
    let Ok(lib) = sims4cm_tray::Library::open(&paths.library_db, paths.data_dir.clone()) else {
        return String::new();
    };
    lib.correlation_hints(ts)
}

fn refresh_logs_ui(ui: &App, st: &mut State) {
    let Some(analysis) = &st.logs else {
        return;
    };
    ui.set_logs_dir_text(analysis.docs_dir.display().to_string().into());
    ui.set_logs_count(analysis.logs.len() as i32);
    let suspect = analysis
        .logs
        .iter()
        .filter(|l| !l.suspected_mods.is_empty() || !l.not_installed.is_empty())
        .count();
    let missing = analysis
        .logs
        .iter()
        .flat_map(|l| l.not_installed.iter())
        .collect::<HashSet<_>>()
        .len();
    ui.set_logs_suspect_count(suspect as i32);
    ui.set_logs_missing_count(missing as i32);
    let status = if analysis.logs.is_empty() {
        format!("Keine Fehlerprotokolle gefunden ({} Protokolldateien geprüft).", analysis.scanned_logs)
    } else {
        format!(
            "{} Fehlerprotokoll(e) gefunden, davon {} mit Hinweis auf Mods. {} Protokolldateien geprüft.",
            analysis.logs.len(), suspect, analysis.scanned_logs
        )
    };
    ui.set_logs_status(status.into());
    let items: Vec<LogItem> = analysis
        .logs
        .iter()
        .map(|l| LogItem {
            key: l.log_path.to_string_lossy().to_string().into(),
            title: l.title.clone().into(),
            kind: l.kind.clone().into(),
            when: fmt_when(l.modified).into(),
            summary: l.summary.clone().into(),
            suspected: l.suspected_mods.join(", ").into(),
            missing: l.not_installed.join(", ").into(),
            correlation: log_correlation_hint(&st.paths, l.modified).into(),
            details: l.details.join("\n").into(),
        })
        .collect();
    ui.set_log_items(ModelRc::new(VecModel::from(items)));
}

fn meta(ui: &App, text: &str) {
    ui.set_success_title(text.into());
    ui.set_success_text(text.into());
    ui.set_show_success(true);
}

fn action_label(a: &str) -> String {
    match a {
        "install" => "Installiert".into(),
        "delete" => "Gelöscht".into(),
        "backup" => "Sicherung".into(),
        "import" => "Importiert".into(),
        "mod_seen" => "Mod erstmals gesehen".into(),
        "mod_found" => "Mod wieder gefunden".into(),
        "mod_enabled" => "Mod aktiviert".into(),
        "mod_disabled" => "Mod deaktiviert".into(),
        "mod_changed" => "Mod geändert".into(),
        "mod_removed" => "Mod entfernt".into(),
        "error" => "Spiel-Fehler".into(),
        "pack_install" => "Pack installiert".into(),
        other => other.to_string(),
    }
}

fn clean_store_title(title: &str) -> String {
    title
        .replace("\\n", " ")
        .replace("\n", " ")
        .replace("\r", " ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn store_kind(code: &str) -> &'static str {
    let up = code.to_ascii_uppercase();
    if up.starts_with("EP") {
        "Erweiterung"
    } else if up.starts_with("GP") {
        "Gameplay-Pack"
    } else if up.starts_with("SP") {
        "Accessoires"
    } else if up.starts_with("KIT") || up.starts_with("FP") {
        "Kit"
    } else if up == "BASE" || up == "FREE" {
        "Kostenlos"
    } else {
        "Pack"
    }
}

fn summary_to_card(s: &GallerySummary, installed: &HashSet<String>, st: &State) -> GalleryCard {
    let thumb = s.thumbnail_url.clone().unwrap_or_default();
    let is_installed = uuid2guid(&s.slug)
        .map(|g| installed.contains(&normalize(&g)))
        .unwrap_or(false);
    GalleryCard {
        slug: s.slug.clone().into(),
        title: if s.name.is_empty() {
            "Ohne Namen".into()
        } else {
            s.name.clone().into()
        },
        creator: if s.creator_name.is_empty() {
            "Unbekannt".into()
        } else {
            s.creator_name.clone().into()
        },
        kind: s.type_label().into(),
        meta: format!("⬇ {} · ♥ {}", s.downloads_count, s.favourites_count).into(),
        thumb: slint_image(&image_src(&thumb)),
        thumb_key: thumb.into(),
        installed: is_installed,
        selected: st.selected_slugs.contains(&s.slug),
    }
}

fn apply_filters(ui: &App, st: &mut State, filters: GalleryFilters) {
    let mut fp: Vec<FilterPack> = Vec::new();
    for p in &filters.packs {
        fp.push(FilterPack {
            code: p.pack_code.clone().into(),
            name: p.display_name.clone().into(),
            kind: sims4cm_store::pack_kind(&p.pack_type).into(),
        });
    }
    // Kits/Free ans Ende, sinnvoll sortiert nach Art.
    fp.sort_by(|a, b| {
        a.kind
            .as_str()
            .cmp(b.kind.as_str())
            .then(a.name.as_str().cmp(b.name.as_str()))
    });
    st.filter_packs = fp.clone();
    ui.set_filter_packs(ModelRc::new(VecModel::from(fp)));
}

fn apply_detail(
    ui: &App,
    st: &mut State,
    detail: &sims4cm_gallery::models::GalleryItemDetail,
    installed: bool,
) {
    ui.set_detail_slug(detail.slug.clone().into());
    ui.set_detail_title(detail.name.clone().into());
    ui.set_detail_creator(
        detail
            .creator
            .as_ref()
            .map(|c| c.username.clone())
            .unwrap_or_default()
            .into(),
    );
    ui.set_detail_kind(detail.type_label().into());
    ui.set_detail_description(detail.description.clone().unwrap_or_default().into());
    ui.set_detail_meta(
        format!(
            "⬇ {} Downloads · ♥ {} Favoriten · 💬 {} Kommentare",
            detail.downloads_count, detail.favourites_count, detail.comments_count
        )
        .into(),
    );
    // Detail-Bilder werden asynchron geladen und über Payload::Image gesetzt.
    st.detail_images = detail.images.clone();
    let gallery: Vec<slint::Image> = vec![slint::Image::default(); detail.images.len()];
    let model = Rc::new(VecModel::from(gallery));
    ui.set_detail_gallery(ModelRc::new(model.clone()));
    ui.set_detail_image_index(0);
    st.detail_gallery_model = Some(model);
    st.detail_required_packs = detail
        .required_packs
        .iter()
        .map(|p| ReqPack {
            code: p.pack_code.clone(),
            name: p.display_name.clone(),
            kind: p.pack_type.clone(),
        })
        .collect();
    let missing_packs = st.missing_detail_packs();
    st.detail_missing_packs = missing_packs.clone();
    let mut packs = Vec::new();
    let mut missing = Vec::new();
    let installed_packs: HashSet<String> = st
        .game
        .packs
        .iter()
        .map(|c| c.to_ascii_uppercase())
        .collect();
    for p in &detail.required_packs {
        let ok = installed_packs.contains(&p.pack_code.to_ascii_uppercase());
        if !ok {
            missing.push(p.display_name.clone());
        }
        packs.push(PackItem {
            name: p.display_name.clone().into(),
            kind: p.pack_type.clone().into(),
            status: if ok {
                "Vorhanden".into()
            } else {
                "Fehlt".into()
            },
            ok,
        });
    }
    let count = detail.required_packs.len();
    ui.set_detail_packs(ModelRc::new(VecModel::from(packs)));
    ui.set_detail_installed(installed);
    ui.set_detail_has_missing_packs(!missing.is_empty());
    ui.set_detail_pack_summary(
        if count == 0 {
            "Keine Packs nötig.".to_string()
        } else if missing.is_empty() {
            format!("Alle {count} nötigen Packs sind vorhanden.")
        } else {
            format!("Es fehlen: {}", missing.join(", "))
        }
        .into(),
    );
    ui.set_detail_download_label(
        if installed {
            "Nochmal laden (ersetzt nicht)"
        } else {
            "Herunterladen"
        }
        .into(),
    );
}

fn open_dependency_dialog(ui: &App, title: &str, missing: &[ReqPack], st: &State) {
    let items: Vec<PackItem> = missing
        .iter()
        .map(|p| PackItem {
            name: p.name.clone().into(),
            kind: p.kind.clone().into(),
            status: "Fehlt".into(),
            ok: false,
        })
        .collect();
    ui.set_dependency_title(format!("„{}“", title).into());
    ui.set_dependency_summary(
        format!(
            "Es fehlen {} Erweiterung(en). Sollen sie mitinstalliert werden? Vor der Installation wird ein Backup angelegt.",
            missing.len()
        )
        .into(),
    );
    ui.set_dependency_packs(ModelRc::new(VecModel::from(items)));
    ui.set_dependency_can_install(st.game_dir_for_packs().is_some());
    ui.set_show_dependency_dialog(true);
}

fn begin_download(ui: &App, st: &mut State, pd: PendingDownload) {
    ui.set_busy(true);
    ui.set_busy_text("Download wird vorbereitet …".into());
    ui.set_busy_fraction(0.0);
    if pd.from_detail {
        ui.set_detail_download_label("Wird geladen …".into());
    }
    let id = st.send(Cmd::Download {
        slug: pd.slug,
        locale: pd.locale,
        tray: pd.tray,
    });
    st.pending.insert(id, 20);
}

fn start_next_pack(ui: &App, st: &mut State) {
    let Some(next) = st.pack_queue.front().cloned() else {
        if let Some(pd) = st.pending_download.take() {
            begin_download(ui, st, pd);
        } else {
            ui.set_busy(false);
            ui.set_busy_fraction(0.0);
        }
        return;
    };
    let Some(game_dir) = st.game_dir_for_packs() else {
        st.pack_queue.clear();
        st.pack_total = 0;
        st.pending_download = None;
        ui.set_busy(false);
        ui.set_busy_fraction(0.0);
        set_error(
            ui,
            &AppError::new(
                sims4cm_core::error::ErrorCode::Pack,
                "Spielordner nicht gefunden",
                "Stelle den Spielordner in den Einstellungen ein.",
                "Ohne Spielordner können fehlende Packs nicht installiert werden",
            ),
        );
        return;
    };
    let done = st.pack_total.saturating_sub(st.pack_queue.len());
    let idx = done + 1;
    ui.set_busy(true);
    ui.set_busy_text(
        format!(
            "Pack {}/{}: {} wird geladen …",
            idx, st.pack_total, next.name
        )
        .into(),
    );
    ui.set_busy_fraction((done as f32) / ((st.pack_total + 1) as f32));
    let id = st.send(Cmd::PackInstall {
        code: next.code.clone(),
        game_dir,
    });
    st.pending.insert(id, 40);
}

fn wire_callbacks(ui: &App, st: &Rc<RefCell<State>>) {
    // Navigation
    {
        let w = ui.as_weak();
        let st = st.clone();
        ui.on_nav(move |page| {
            let ui = w.upgrade().unwrap();
            ui.set_page(page);
            let mut s = st.borrow_mut();
            if page == 0 && s.cards.is_empty() && !ui.get_searching() {
                do_search(&ui, &mut s, false);
            }
            if page == 1 {
                if let Some(t) = s.tray.clone() {
                    let id = s.send(Cmd::Scan { tray: t });
                    s.pending.insert(id, 0);
                }
            }
            if page == 2 {
                let locale = locale_of(&s);
                let game_dir = s
                    .game
                    .install_dir
                    .clone()
                    .or_else(|| s.settings.game_dir.clone());
                let id = s.send(Cmd::Store { locale, game_dir });
                s.pending.insert(id, 31);
                ui.set_store_loading(true);
            }
            if page == 4 {
                if let Some(m) = s.mods_dir.clone() {
                    ui.set_mods_loading(true);
                    let id = s.send(Cmd::ModsScan { mods_dir: m });
                    s.pending.insert(id, 40);
                }
            }
            if page == 5 {
                if let Some(docs) = docs_dir_from_tray(s.tray.as_deref()) {
                    ui.set_logs_loading(true);
                    let mods = s.mods_dir.clone();
                    let id = s.send(Cmd::LogsScan {
                        docs_dir: docs,
                        mods_dir: mods,
                    });
                    s.pending.insert(id, 41);
                }
            }
        });
    }
    // Suche
    {
        let w = ui.as_weak();
        let st = st.clone();
        ui.on_query_edited(move |text| {
            let mut s = st.borrow_mut();
            s.query = text.to_string();
        });
    }
    {
        let w = ui.as_weak();
        let st = st.clone();
        ui.on_do_search(move || {
            let ui = w.upgrade().unwrap();
            let mut s = st.borrow_mut();
            s.query = ui.get_query_text().to_string();
            do_search(&ui, &mut s, false);
        });
    }
    {
        let w = ui.as_weak();
        let st = st.clone();
        ui.on_load_more(move || {
            let ui = w.upgrade().unwrap();
            let mut s = st.borrow_mut();
            if s.has_next && !ui.get_searching() {
                do_search(&ui, &mut s, true);
            }
        });
    }
    {
        let w = ui.as_weak();
        let st = st.clone();
        ui.on_sort_changed(move |idx| {
            let ui = w.upgrade().unwrap();
            let mut s = st.borrow_mut();
            s.sort_index = idx;
            ui.set_sort_index(idx);
            s.query = ui.get_query_text().to_string();
            do_search(&ui, &mut s, false);
        });
    }
    {
        let w = ui.as_weak();
        let st = st.clone();
        ui.on_width_changed(move |width| {
            let cols = if width >= 1600 { 5 } else if width >= 1250 { 4 } else { 3 };
            let mut s = st.borrow_mut();
            if s.gallery_columns != cols {
                s.gallery_columns = cols;
                if let Some(ui) = w.upgrade() {
                    refresh_cards(&ui, &s);
                }
            }
        });
    }

    {
        let w = ui.as_weak();
        let st = st.clone();
        ui.on_type_changed(move |idx| {
            let ui = w.upgrade().unwrap();
            let mut s = st.borrow_mut();
            s.type_index = idx;
            ui.set_type_index(idx);
            refresh_cards(&ui, &s);
        });
    }
    {
        let w = ui.as_weak();
        let st = st.clone();
        ui.on_open_pack_filter(move || {
            let ui = w.upgrade().unwrap();
            let mut s = st.borrow_mut();
            if !s.filters_loaded {
                let locale = locale_of(&s);
                let id = s.send(Cmd::Filters { locale });
                s.pending.insert(id, 1);
            }
            ui.set_show_pack_filter(true);
        });
    }
    {
        let w = ui.as_weak();
        ui.on_close_pack_filter(move || {
            w.upgrade().unwrap().set_show_pack_filter(false);
        });
    }
    {
        let w = ui.as_weak();
        let st = st.clone();
        ui.on_pick_pack(move |code, name| {
            let ui = w.upgrade().unwrap();
            let mut s = st.borrow_mut();
            s.pack_code = if code.is_empty() {
                None
            } else {
                Some(code.to_string())
            };
            ui.set_active_pack_name(name);
            ui.set_show_pack_filter(false);
            s.query = ui.get_query_text().to_string();
            do_search(&ui, &mut s, false);
        });
    }
    {
        let w = ui.as_weak();
        let st = st.clone();
        ui.on_clear_pack_filter(move || {
            let ui = w.upgrade().unwrap();
            let mut s = st.borrow_mut();
            s.pack_code = None;
            ui.set_active_pack_name("Alle Packs".into());
            ui.set_show_pack_filter(false);
            s.query = ui.get_query_text().to_string();
            do_search(&ui, &mut s, false);
        });
    }
    // Karten / Detail
    {
        let w = ui.as_weak();
        let st = st.clone();
        ui.on_open_detail(move |slug| {
            let ui = w.upgrade().unwrap();
            let mut s = st.borrow_mut();
            let tray = match s.tray_or_err(&ui) {
                Some(t) => t,
                None => return,
            };
            if let Some(card) = s.cards.iter().find(|c| c.slug == slug.as_str()).cloned() {
                ui.set_detail_slug(card.slug.clone());
                ui.set_detail_title(card.title.clone());
                ui.set_detail_creator(card.creator.clone());
                ui.set_detail_kind(card.kind.clone());
                ui.set_detail_description("Wird geladen …".into());
                ui.set_detail_meta(card.meta.clone());
                let initial = Rc::new(VecModel::from(vec![card.thumb.clone()]));
                ui.set_detail_gallery(ModelRc::new(initial.clone()));
                ui.set_detail_image_index(0);
                s.detail_gallery_model = Some(initial);
                ui.set_detail_packs(ModelRc::new(VecModel::from(Vec::<PackItem>::new())));
                ui.set_detail_installed(card.installed);
                ui.set_detail_download_label(
                    if card.installed {
                        "Nochmal laden"
                    } else {
                        "Herunterladen"
                    }
                    .into(),
                );
                ui.set_detail_has_missing_packs(false);
                ui.set_detail_pack_summary("".into());
                ui.set_show_detail(true);
            }
            s.detail_required_packs.clear();
            s.detail_missing_packs.clear();
            let id = s.send(Cmd::Detail {
                slug: slug.to_string(),
                tray,
            });
            s.pending.insert(id, 2);
        });
    }
    {
        let w = ui.as_weak();
        ui.on_close_detail(move || {
            w.upgrade().unwrap().set_show_detail(false);
        });
    }
    {
        let w = ui.as_weak();
        let st = st.clone();
        ui.on_detail_prev(move || {
            let ui = w.upgrade().unwrap();
            let s = st.borrow();
            let n = s.detail_images.len() as i32;
            if n == 0 {
                return;
            }
            let cur = ui.get_detail_image_index();
            ui.set_detail_image_index((cur - 1).rem_euclid(n));
        });
    }
    {
        let w = ui.as_weak();
        let st = st.clone();
        ui.on_detail_next(move || {
            let ui = w.upgrade().unwrap();
            let s = st.borrow();
            let n = s.detail_images.len() as i32;
            if n == 0 {
                return;
            }
            let cur = ui.get_detail_image_index();
            ui.set_detail_image_index((cur + 1).rem_euclid(n));
        });
    }
    {
        let w = ui.as_weak();
        let st = st.clone();
        ui.on_detail_select_image(move |idx| {
            let ui = w.upgrade().unwrap();
            let s = st.borrow();
            if idx >= 0 && (idx as usize) < s.detail_images.len() {
                ui.set_detail_image_index(idx);
            }
        });
    }
    {
        let w = ui.as_weak();
        let st = st.clone();
        ui.on_download_detail(move || {
            let ui = w.upgrade().unwrap();
            let mut s = st.borrow_mut();
            let tray = match s.tray_or_err(&ui) {
                Some(t) => t,
                None => return,
            };
            let slug = s.detail_slug.clone();
            if slug.is_empty() {
                return;
            }
            let locale = locale_of(&s);
            let missing = s.missing_detail_packs();
            if !missing.is_empty() {
                let title = ui.get_detail_title().to_string();
                open_dependency_dialog(&ui, &title, &missing, &s);
                s.pending_download = Some(PendingDownload {
                    slug,
                    locale,
                    tray,
                    from_detail: true,
                });
                return;
            }
            begin_download(
                &ui,
                &mut s,
                PendingDownload {
                    slug,
                    locale,
                    tray,
                    from_detail: true,
                },
            );
        });
    }
    {
        let w = ui.as_weak();
        let st = st.clone();
        ui.on_download_card(move |slug| {
            let ui = w.upgrade().unwrap();
            let mut s = st.borrow_mut();
            let tray = match s.tray_or_err(&ui) {
                Some(t) => t,
                None => return,
            };
            let locale = locale_of(&s);
            let slug = slug.to_string();
            s.pending_download = Some(PendingDownload {
                slug: slug.clone(),
                locale,
                tray: tray.clone(),
                from_detail: false,
            });
            ui.set_busy(true);
            ui.set_busy_text("Abhängigkeiten werden geprüft …".into());
            ui.set_busy_fraction(0.0);
            let id = s.send(Cmd::Detail { slug, tray });
            s.pending.insert(id, 21);
        });
    }
    {
        let w = ui.as_weak();
        let st = st.clone();
        ui.on_dependency_cancel(move || {
            let ui = w.upgrade().unwrap();
            let mut s = st.borrow_mut();
            ui.set_show_dependency_dialog(false);
            if ui.get_busy() && s.pack_queue.is_empty() {
                ui.set_busy(false);
                ui.set_busy_fraction(0.0);
            }
            s.pending_download = None;
        });
    }
    {
        let w = ui.as_weak();
        let st = st.clone();
        ui.on_dependency_content_only(move || {
            let ui = w.upgrade().unwrap();
            let mut s = st.borrow_mut();
            ui.set_show_dependency_dialog(false);
            if let Some(pd) = s.pending_download.take() {
                begin_download(&ui, &mut s, pd);
            }
        });
    }
    {
        let w = ui.as_weak();
        let st = st.clone();
        ui.on_dependency_install_all(move || {
            let ui = w.upgrade().unwrap();
            let mut s = st.borrow_mut();
            ui.set_show_dependency_dialog(false);
            let Some(pd) = s.pending_download.take() else {
                return;
            };
            let missing = s.missing_detail_packs();
            if missing.is_empty() {
                begin_download(&ui, &mut s, pd);
                return;
            }
            if s.game_dir_for_packs().is_none() {
                s.pending_download = Some(pd);
                set_error(
                    &ui,
                    &AppError::new(
                        sims4cm_core::error::ErrorCode::Pack,
                        "Spielordner nicht gefunden",
                        "Stelle den Spielordner in den Einstellungen ein.",
                        "Ohne Spielordner können fehlende Packs nicht installiert werden",
                    ),
                );
                return;
            }
            s.pack_total = missing.len();
            s.pack_queue = missing.into_iter().collect();
            s.pending_download = Some(pd);
            start_next_pack(&ui, &mut s);
        });
    }
    {
        let w = ui.as_weak();
        let st = st.clone();
        ui.on_toggle_gallery_select(move |slug| {
            let ui = w.upgrade().unwrap();
            let mut s = st.borrow_mut();
            let slug = slug.to_string();
            if !s.selected_slugs.insert(slug.clone()) {
                s.selected_slugs.remove(&slug);
            }
            let selected = s.selected_slugs.contains(&slug);
            for c in s.cards.iter_mut() {
                if c.slug == slug.as_str() {
                    c.selected = selected;
                }
            }
            refresh_cards(&ui, &s);
        });
    }
    // Batch
    {
        let w = ui.as_weak();
        let st = st.clone();
        ui.on_batch_selected(move || {
            let ui = w.upgrade().unwrap();
            let mut s = st.borrow_mut();
            let tray = match s.tray_or_err(&ui) {
                Some(t) => t,
                None => return,
            };
            let slugs: Vec<String> = s.selected_slugs.iter().cloned().collect();
            if slugs.is_empty() {
                msg(&ui, 2, "Bitte zuerst Karten auswählen (Häkchen).");
                return;
            }
            start_batch(&ui, &mut s, tray, BatchSource::Slugs(slugs));
        });
    }
    {
        let w = ui.as_weak();
        let st = st.clone();
        ui.on_batch_all_search(move || {
            let ui = w.upgrade().unwrap();
            let mut s = st.borrow_mut();
            let tray = match s.tray_or_err(&ui) {
                Some(t) => t,
                None => return,
            };
            if s.query.trim().is_empty() {
                msg(
                    &ui,
                    2,
                    "Tippe zuerst einen Suchbegriff ein – „Alles“ lädt sonst die ganze Galerie.",
                );
                return;
            }
            let source = BatchSource::Query {
                query: s.query.clone(),
                order_by: Some(sort_value(s.sort_index).to_string()),
                packs: s.pack_code.clone().into_iter().collect(),
                max_items: 100,
            };
            start_batch(&ui, &mut s, tray, source);
        });
    }
    {
        let st = st.clone();
        ui.on_cancel_batch(move || {
            if let Some(flag) = &st.borrow().cancel_flag {
                flag.store(true, Ordering::Relaxed);
            }
        });
    }
    // Link
    {
        let w = ui.as_weak();
        ui.on_open_link(move || {
            w.upgrade().unwrap().set_show_link_dialog(true);
        });
    }
    {
        let w = ui.as_weak();
        ui.on_close_link(move || {
            w.upgrade().unwrap().set_show_link_dialog(false);
        });
    }
    {
        let w = ui.as_weak();
        let st = st.clone();
        ui.on_link_edited(move |text| {
            let mut s = st.borrow_mut();
            s.query = text.to_string();
        });
    }
    {
        let w = ui.as_weak();
        let st = st.clone();
        ui.on_submit_link(move || {
            let ui = w.upgrade().unwrap();
            let mut s = st.borrow_mut();
            let input = ui.get_link_text().to_string();
            match worker::parse_link(&input) {
                Ok(sims4cm_gallery::models::GalleryLink::Item(slug)) => {
                    ui.set_show_link_dialog(false);
                    ui.set_query_text("".into());
                    let tray = match s.tray_or_err(&ui) {
                        Some(t) => t,
                        None => return,
                    };
                    let mut s2 = s;
                    let id = s2.send(Cmd::Detail { slug, tray });
                    s2.pending.insert(id, 2);
                    s2.detail_slug = input.clone();
                }
                Ok(_) => {
                    let ui_text = input.clone();
                    ui.set_query_text(ui_text.clone().into());
                    s.query = ui_text.clone();
                    ui.set_show_link_dialog(false);
                    do_search(&ui, &mut s, false);
                    let _ = ui_text;
                }
                Err(e) => {
                    ui.set_error_title("Link nicht erkannt".into());
                    ui.set_error_action(
                        "Kopiere einen Link zu einem Galerie-Inhalt oder einer Suche.".into(),
                    );
                    ui.set_error_code("E-INT-001".into());
                    ui.set_error_report_id("".into());
                    ui.set_error_retryable(false);
                    ui.set_error_detail(e.clone().into());
                    ui.set_show_error(true);
                }
            }
        });
    }
    // Fehler / Erfolg
    {
        let w = ui.as_weak();
        ui.on_close_error(move || {
            w.upgrade().unwrap().set_show_error(false);
        });
    }
    {
        let w = ui.as_weak();
        ui.on_retry_last(move || {
            w.upgrade().unwrap().set_show_error(false);
        });
    }
    {
        let w = ui.as_weak();
        let st = st.clone();
        ui.on_copy_report(move |text| {
            let ui = w.upgrade().unwrap();
            if let Ok(mut cb) = arboard::Clipboard::new() {
                let _ = cb.set_text(text.to_string());
                msg(&ui, 0, "Bericht in die Zwischenablage kopiert.");
            } else {
                msg(&ui, 1, "Zwischenablage nicht verfügbar.");
            }
            let _ = &st;
        });
    }
    {
        let w = ui.as_weak();
        ui.on_close_success(move || {
            w.upgrade().unwrap().set_show_success(false);
        });
    }
    {
        let w = ui.as_weak();
        let st = st.clone();
        ui.on_launch_game(move || {
            let ui = w.upgrade().unwrap();
            let s = st.borrow();
            let exe = game_executable(s.game.install_dir.as_deref());
            let mut launched = false;
            if let Some(p) = exe {
                let _ = std::process::Command::new(p).spawn();
                launched = true;
            }
            if !launched {
                msg(
                    &ui,
                    2,
                    "Starte Sims 4 bitte selbst – der Spielordner ist nicht bekannt.",
                );
            } else {
                msg(&ui, 0, "Sims 4 wird gestartet …");
            }
        });
    }
    // Meine Sachen
    {
        let w = ui.as_weak();
        let st = st.clone();
        ui.on_content_query_edited(move |text| {
            let ui = w.upgrade().unwrap();
            let mut s = st.borrow_mut();
            s.content_query = text.to_string();
            refresh_content(&ui, &s);
        });
    }
    {
        let w = ui.as_weak();
        let st = st.clone();
        ui.on_content_type_changed(move |idx| {
            let ui = w.upgrade().unwrap();
            let mut s = st.borrow_mut();
            s.content_type_index = idx;
            ui.set_content_type_index(idx);
            refresh_content(&ui, &s);
        });
    }
    {
        let w = ui.as_weak();
        let st = st.clone();
        ui.on_content_refresh(move || {
            let ui = w.upgrade().unwrap();
            let mut s = st.borrow_mut();
            if let Some(t) = s.tray.clone() {
                let id = s.send(Cmd::Scan { tray: t });
                s.pending.insert(id, 0);
                msg(&ui, 2, "Liste wird neu eingelesen …");
            }
        });
    }
    {
        let w = ui.as_weak();
        let st = st.clone();
        ui.on_content_toggle(move |key| {
            let ui = w.upgrade().unwrap();
            let mut s = st.borrow_mut();
            let key = key.to_string();
            if !s.content_selected.insert(key.clone()) {
                s.content_selected.remove(&key);
            }
            refresh_content(&ui, &s);
        });
    }
    {
        let w = ui.as_weak();
        let st = st.clone();
        ui.on_content_select_all(move || {
            let ui = w.upgrade().unwrap();
            let mut s = st.borrow_mut();
            let keys: Vec<String> = s
                .content_all
                .iter()
                .filter(|e| {
                    let q = s.content_query.to_lowercase();
                    q.is_empty()
                        || e.name.to_lowercase().contains(&q)
                        || e.creator.to_lowercase().contains(&q)
                })
                .map(|e| e.key.clone())
                .collect();
            s.content_selected.extend(keys);
            refresh_content(&ui, &s);
        });
    }
    {
        let w = ui.as_weak();
        let st = st.clone();
        ui.on_content_select_none(move || {
            let ui = w.upgrade().unwrap();
            let mut s = st.borrow_mut();
            s.content_selected.clear();
            refresh_content(&ui, &s);
        });
    }
    {
        let w = ui.as_weak();
        let st = st.clone();
        ui.on_content_delete_selected(move || {
            let ui = w.upgrade().unwrap();
            let mut s = st.borrow_mut();
            let keys: Vec<String> = s
                .content_all
                .iter()
                .filter(|e| s.content_selected.contains(&e.key))
                .map(|e| e.key.clone())
                .collect();
            if keys.is_empty() {
                msg(&ui, 2, "Bitte zuerst Inhalte auswählen.");
                return;
            }
            s.pending_delete = keys;
            s.delete_single_key = None;
            ui.set_delete_label(
                format!("{} ausgewählte Inhalte löschen?", s.pending_delete.len()).into(),
            );
            ui.set_delete_path_text(
                if s.settings.delete_to_trash {
                    "Sie landen im Papierkorb – du kannst sie wiederherstellen.".to_string()
                } else {
                    "Sie werden endgültig gelöscht.".to_string()
                }
                .into(),
            );
            ui.set_show_delete_confirm(true);
        });
    }
    {
        let w = ui.as_weak();
        let st = st.clone();
        ui.on_content_delete_key(move |key| {
            let ui = w.upgrade().unwrap();
            let mut s = st.borrow_mut();
            let key = key.to_string();
            let name = s
                .content_all
                .iter()
                .find(|e| e.key == key)
                .map(|e| {
                    if e.name.is_empty() {
                        "Ohne Namen".into()
                    } else {
                        e.name.clone()
                    }
                })
                .unwrap_or_else(|| key.clone());
            s.pending_delete = vec![key.clone()];
            s.delete_single_key = Some(key);
            ui.set_delete_label(format!("„{}“ löschen?", name).into());
            ui.set_delete_path_text(
                if s.settings.delete_to_trash {
                    "Der Inhalt landet im Papierkorb – du kannst ihn wiederherstellen.".to_string()
                } else {
                    "Der Inhalt wird endgültig gelöscht.".to_string()
                }
                .into(),
            );
            ui.set_show_delete_confirm(true);
        });
    }
    {
        let w = ui.as_weak();
        let st = st.clone();
        ui.on_confirm_delete(move || {
            let ui = w.upgrade().unwrap();
            let mut s = st.borrow_mut();
            let tray = match s.tray_or_err(&ui) {
                Some(t) => t,
                None => return,
            };
            let keys = std::mem::take(&mut s.pending_delete);
            if keys.is_empty() {
                ui.set_show_delete_confirm(false);
                return;
            }
            let to_trash = s.settings.delete_to_trash;
            let id = s.send(Cmd::Delete {
                keys,
                to_trash,
                tray,
            });
            s.pending.insert(id, 30);
            ui.set_show_delete_confirm(false);
        });
    }
    {
        let w = ui.as_weak();
        ui.on_cancel_delete(move || {
            w.upgrade().unwrap().set_show_delete_confirm(false);
        });
    }
    {
        let w = ui.as_weak();
        let st = st.clone();
        ui.on_content_backup_selected(move || {
            let ui = w.upgrade().unwrap();
            let mut s = st.borrow_mut();
            let tray = match s.tray_or_err(&ui) {
                Some(t) => t,
                None => return,
            };
            let keys: Vec<String> = s.content_selected.iter().cloned().collect();
            if keys.is_empty() {
                msg(&ui, 2, "Bitte zuerst Inhalte auswählen.");
                return;
            }
            if let Some(out) = rfd::FileDialog::new()
                .set_file_name("sims4-sicherung.zip")
                .add_filter("ZIP", &["zip"])
                .save_file()
            {
                let id = s.send(Cmd::Backup {
                    keys: Some(keys),
                    out,
                    tray,
                });
                s.pending.insert(id, 30);
            }
        });
    }
    {
        let w = ui.as_weak();
        let st = st.clone();
        ui.on_content_backup_all(move || {
            let ui = w.upgrade().unwrap();
            let mut s = st.borrow_mut();
            let tray = match s.tray_or_err(&ui) {
                Some(t) => t,
                None => return,
            };
            if let Some(out) = rfd::FileDialog::new()
                .set_file_name("sims4-alle-inhalte.zip")
                .add_filter("ZIP", &["zip"])
                .save_file()
            {
                let id = s.send(Cmd::Backup {
                    keys: None,
                    out,
                    tray,
                });
                s.pending.insert(id, 30);
            }
        });
    }
    {
        let w = ui.as_weak();
        let st = st.clone();
        ui.on_content_duplicates(move || {
            let ui = w.upgrade().unwrap();
            let mut s = st.borrow_mut();
            let tray = match s.tray_or_err(&ui) {
                Some(t) => t,
                None => return,
            };
            let id = s.send(Cmd::Duplicates { tray });
            s.pending.insert(id, 30);
        });
    }
    {
        let w = ui.as_weak();
        let st = st.clone();
        ui.on_dup_delete(move |key| {
            let ui = w.upgrade().unwrap();
            let mut s = st.borrow_mut();
            let tray = match s.tray_or_err(&ui) {
                Some(t) => t,
                None => return,
            };
            let to_trash = s.settings.delete_to_trash;
            let id = s.send(Cmd::Delete {
                keys: vec![key.to_string()],
                to_trash,
                tray,
            });
            s.pending.insert(id, 31);
            ui.set_show_duplicates(false);
        });
    }
    {
        let w = ui.as_weak();
        let st = st.clone();
        ui.on_dup_delete_all(move || {
            let ui = w.upgrade().unwrap();
            let mut s = st.borrow_mut();
            let tray = match s.tray_or_err(&ui) {
                Some(t) => t,
                None => return,
            };
            let keys = std::mem::take(&mut s.dup_keys_all);
            if keys.is_empty() {
                ui.set_show_duplicates(false);
                return;
            }
            let to_trash = s.settings.delete_to_trash;
            let id = s.send(Cmd::Delete {
                keys,
                to_trash,
                tray,
            });
            s.pending.insert(id, 31);
            ui.set_show_duplicates(false);
        });
    }
    {
        let w = ui.as_weak();
        ui.on_dup_close(move || {
            w.upgrade().unwrap().set_show_duplicates(false);
        });
    }
    {
        let w = ui.as_weak();
        let st = st.clone();
        ui.on_content_history(move || {
            let ui = w.upgrade().unwrap();
            let mut s = st.borrow_mut();
            let tray = match s.tray_or_err(&ui) {
                Some(t) => t,
                None => return,
            };
            let id = s.send(Cmd::History { tray, export: None });
            s.pending.insert(id, 30);
        });
    }
    {
        let w = ui.as_weak();
        ui.on_history_close(move || {
            w.upgrade().unwrap().set_show_history(false);
        });
    }
    {
        let w = ui.as_weak();
        let st = st.clone();
        ui.on_history_export(move || {
            let ui = w.upgrade().unwrap();
            let mut s = st.borrow_mut();
            let tray = match s.tray_or_err(&ui) {
                Some(t) => t,
                None => return,
            };
            if let Some(out) = rfd::FileDialog::new()
                .set_file_name("sims4-verlauf.json")
                .add_filter("JSON", &["json"])
                .save_file()
            {
                let id = s.send(Cmd::History {
                    tray,
                    export: Some(out),
                });
                s.pending.insert(id, 30);
            }
            ui.set_show_history(false);
        });
    }
    {
        let w = ui.as_weak();
        let st = st.clone();
        ui.on_content_validate(move || {
            let ui = w.upgrade().unwrap();
            let mut s = st.borrow_mut();
            let tray = match s.tray_or_err(&ui) {
                Some(t) => t,
                None => return,
            };
            msg(&ui, 2, "Inhalte werden geprüft …");
            let id = s.send(Cmd::ValidateAll { tray });
            s.pending.insert(id, 30);
        });
    }
    {
        let w = ui.as_weak();
        ui.on_validation_close(move || {
            w.upgrade().unwrap().set_show_validation(false);
        });
    }
    {
        let w = ui.as_weak();
        let st = st.clone();
        ui.on_content_import_zip(move || {
            let ui = w.upgrade().unwrap();
            let mut s = st.borrow_mut();
            let tray = match s.tray_or_err(&ui) {
                Some(t) => t,
                None => return,
            };
            if let Some(path) = rfd::FileDialog::new()
                .add_filter("ZIP", &["zip"])
                .pick_file()
            {
                let id = s.send(Cmd::ImportZip {
                    path,
                    overwrite: false,
                    tray,
                });
                s.pending.insert(id, 30);
            }
        });
    }
    {
        let w = ui.as_weak();
        let st = st.clone();
        ui.on_content_import_folder(move || {
            let ui = w.upgrade().unwrap();
            let mut s = st.borrow_mut();
            let tray = match s.tray_or_err(&ui) {
                Some(t) => t,
                None => return,
            };
            if let Some(path) = rfd::FileDialog::new().pick_folder() {
                let id = s.send(Cmd::ImportFolder {
                    path,
                    overwrite: false,
                    tray,
                });
                s.pending.insert(id, 30);
            }
        });
    }
    {
        let w = ui.as_weak();
        let st = st.clone();
        ui.on_content_open_tray(move || {
            let ui = w.upgrade().unwrap();
            let s = st.borrow();
            if let Some(t) = &s.tray {
                let _ = sims4cm_store::open_folder(t);
            } else {
                msg(&ui, 2, "Kein Tray-Ordner bekannt.");
            }
        });
    }
    {
        let w = ui.as_weak();
        let st = st.clone();
        ui.on_drop_file(move |_path| {
            let ui = w.upgrade().unwrap();
            let mut s = st.borrow_mut();
            let path = PathBuf::from(_path.to_string());
            let tray = match s.tray_or_err(&ui) {
                Some(t) => t,
                None => return,
            };
            if path
                .extension()
                .and_then(|e| e.to_str())
                .map(|e| e.eq_ignore_ascii_case("zip"))
                .unwrap_or(false)
            {
                let id = s.send(Cmd::ImportZip {
                    path,
                    overwrite: false,
                    tray,
                });
                s.pending.insert(id, 30);
            } else {
                let id = s.send(Cmd::ImportFolder {
                    path,
                    overwrite: false,
                    tray,
                });
                s.pending.insert(id, 30);
            }
        });
    }
    // Store
    {
        let w = ui.as_weak();
        let st = st.clone();
        ui.on_store_load(move || {
            let ui = w.upgrade().unwrap();
            let mut s = st.borrow_mut();
            let locale = locale_of(&s);
            ui.set_store_loading(true);
            let game_dir = s
                .game
                .install_dir
                .clone()
                .or_else(|| s.settings.game_dir.clone());
            let id = s.send(Cmd::Store { locale, game_dir });
            s.pending.insert(id, 31);
        });
    }
    {
        let w = ui.as_weak();
        ui.on_store_open_url(move |url| {
            let _ = open_url(url.as_str());
            let _ = w;
        });
    }
    {
        let w = ui.as_weak();
        let st = st.clone();
        ui.on_store_install(move |code, title| {
            let ui = w.upgrade().unwrap();
            let mut s = st.borrow_mut();
            let code = code.to_string();
            if code.is_empty() {
                msg(&ui, 2, "Für dieses Produkt ist kein Pack-Code bekannt.");
                return;
            }
            s.pending_store = Some((code.clone(), title.to_string()));
            ui.set_store_confirm_code(code.into());
            ui.set_store_confirm_name(title);
            ui.set_show_store_confirm(true);
        });
    }
    {
        let w = ui.as_weak();
        let st = st.clone();
        ui.on_store_confirm_install(move || {
            let ui = w.upgrade().unwrap();
            let mut s = st.borrow_mut();
            ui.set_show_store_confirm(false);
            let (code, _) = match s.pending_store.clone() {
                Some(x) => x,
                None => return,
            };
            let game_dir = s
                .game
                .install_dir
                .clone()
                .or_else(|| s.settings.game_dir.clone());
            let game_dir = match game_dir {
                Some(d) => d,
                None => {
                    set_error(
                        &ui,
                        &AppError::new(
                            sims4cm_core::error::ErrorCode::Pack,
                            "Spielordner nicht gefunden",
                            "Stelle den Spielordner in den Einstellungen ein.",
                            "Ohne Spielordner kann kein Pack installiert werden",
                        ),
                    );
                    return;
                }
            };
            let id = s.send(Cmd::PackInstall { code, game_dir });
            s.pending.insert(id, 31);
            msg(&ui, 2, "Pack wird geladen – das kann etwas dauern …");
        });
    }
    {
        let w = ui.as_weak();
        let st = st.clone();
        ui.on_store_import_ea(move || {
            let ui = w.upgrade().unwrap();
            let mut s = st.borrow_mut();
            let game_dir = s
                .game
                .install_dir
                .clone()
                .or_else(|| s.settings.game_dir.clone());
            let Some(game_dir) = game_dir else {
                set_error(
                    &ui,
                    &AppError::new(
                        sims4cm_core::error::ErrorCode::Pack,
                        "Spielordner nicht gefunden",
                        "Stelle den Spielordner in den Einstellungen ein.",
                        "Ohne Spielordner können keine Packs übernommen werden",
                    ),
                );
                return;
            };
            ui.set_store_status("Packs aus der EA-Basisinstallation werden übernommen – das kann etwas dauern …".into());
            let id = s.send(Cmd::PackImportAll { game_dir });
            s.pending.insert(id, 41);
        });
    }
    {
        let w = ui.as_weak();
        ui.on_store_cancel_install(move || {
            w.upgrade().unwrap().set_show_store_confirm(false);
        });
    }
    {
        let w = ui.as_weak();
        ui.on_store_close(move || {
            w.upgrade().unwrap().set_page(0);
        });
    }
    // Einstellungen
    {
        let w = ui.as_weak();
        let st = st.clone();
        ui.on_settings_browse_tray(move || {
            let ui = w.upgrade().unwrap();
            if let Some(dir) = rfd::FileDialog::new()
                .set_title("Sims-4-Tray-Ordner wählen")
                .pick_folder()
            {
                let dir = normalize_path(dir);
                let mut s = st.borrow_mut();
                s.settings.tray_dir = Some(dir.clone());
                s.tray = Some(dir.clone());
                if s.settings.mods_dir.is_none() {
                    s.mods_dir = detect_mods_dir(&s.settings, Some(&dir));
                    if let Some(m) = &s.mods_dir {
                        ui.set_settings_mods_text(m.display().to_string().into());
                        ui.set_mods_dir_text(m.display().to_string().into());
                    }
                }
                ui.set_settings_tray_text(dir.display().to_string().into());
                ui.set_tray_found(true);
                ui.set_tray_status_text(format!("Tray: {}", dir.display()).into());
                let _ = s.settings.save(&s.paths.settings_file);
                let id = s.send(Cmd::Scan { tray: dir });
                s.pending.insert(id, 0);
                if let Some(m) = s.mods_dir.clone() {
                    let id = s.send(Cmd::ModsScan { mods_dir: m });
                    s.pending.insert(id, 40);
                }
                if let Some(docs) = docs_dir_from_tray(s.tray.as_deref()) {
                    ui.set_logs_dir_text(docs.display().to_string().into());
                    let mods = s.mods_dir.clone();
                    let id = s.send(Cmd::LogsScan { docs_dir: docs, mods_dir: mods });
                    s.pending.insert(id, 41);
                }
            }
        });
    }
    {
        let w = ui.as_weak();
        let st = st.clone();
        ui.on_settings_browse_game(move || {
            let ui = w.upgrade().unwrap();
            if let Some(dir) = rfd::FileDialog::new()
                .set_title("Sims-4-Spielordner wählen")
                .pick_folder()
            {
                let dir = normalize_path(dir);
                let mut s = st.borrow_mut();
                s.settings.game_dir = Some(dir.clone());
                ui.set_settings_game_text(dir.display().to_string().into());
                let _ = s.settings.save(&s.paths.settings_file);
                let game_version = s.settings.game_version_manual.clone();
                let gid = s.send(Cmd::Game {
                    install_dir: Some(dir),
                    version: game_version,
                });
            }
        });
    }
    {
        let w = ui.as_weak();
        let st = st.clone();
        ui.on_settings_save(move || {
            let ui = w.upgrade().unwrap();
            let mut s = st.borrow_mut();
            let locale = if ui.get_settings_locale_index() == 1 {
                "en"
            } else {
                "de"
            };
            s.settings.locale = locale.to_string();
            s.settings.delete_to_trash = ui.get_settings_delete_to_trash();
            let tray_text = ui.get_settings_tray_text().trim().to_string();
            s.settings.tray_dir = if tray_text.is_empty() {
                None
            } else {
                Some(normalize_path(PathBuf::from(tray_text)))
            };
            ui.set_settings_tray_text(
                s.settings
                    .tray_dir
                    .as_ref()
                    .map(|p| p.display().to_string())
                    .unwrap_or_default()
                    .into(),
            );
            s.tray = s
                .settings
                .tray_dir
                .clone()
                .or_else(|| detect_tray_dir(&s.settings));
            let game_text = ui.get_settings_game_text().trim().to_string();
            s.settings.game_dir = if game_text.is_empty() {
                None
            } else {
                Some(normalize_path(PathBuf::from(game_text)))
            };
            ui.set_settings_game_text(
                s.settings
                    .game_dir
                    .as_ref()
                    .map(|p| p.display().to_string())
                    .unwrap_or_default()
                    .into(),
            );
            let version_text = ui.get_settings_version_text().trim().to_string();
            s.settings.game_version_manual = if version_text.is_empty() {
                None
            } else {
                Some(version_text)
            };
            let mods_text = ui.get_settings_mods_text().trim().to_string();
            s.settings.mods_dir = if mods_text.is_empty() {
                None
            } else {
                Some(normalize_path(PathBuf::from(mods_text)))
            };
            ui.set_settings_mods_text(
                s.settings
                    .mods_dir
                    .as_ref()
                    .map(|p| p.display().to_string())
                    .unwrap_or_default()
                    .into(),
            );
            s.mods_dir = detect_mods_dir(&s.settings, s.tray.as_deref());
            match s.settings.save(&s.paths.settings_file) {
                Ok(_) => msg(&ui, 0, "Einstellungen gespeichert."),
                Err(e) => msg(
                    &ui,
                    1,
                    format!("Einstellungen konnten nicht gespeichert werden: {e}"),
                ),
            }
            let install = s.settings.game_dir.clone();
            let version = s.settings.game_version_manual.clone();
            s.send(Cmd::Game {
                install_dir: install,
                version,
            });
            if let Some(t) = s.tray.clone() {
                ui.set_tray_found(true);
                ui.set_tray_status_text(format!("Tray: {}", t.display()).into());
                let id = s.send(Cmd::Scan { tray: t });
                s.pending.insert(id, 0);
            } else {
                ui.set_tray_found(false);
            }
            if let Some(m) = s.mods_dir.clone() {
                ui.set_mods_dir_text(m.display().to_string().into());
                let id = s.send(Cmd::ModsScan { mods_dir: m });
                s.pending.insert(id, 40);
            }
            if let Some(docs) = docs_dir_from_tray(s.tray.as_deref()) {
                ui.set_logs_dir_text(docs.display().to_string().into());
                let mods = s.mods_dir.clone();
                let id = s.send(Cmd::LogsScan { docs_dir: docs, mods_dir: mods });
                s.pending.insert(id, 41);
            }
            if s.store_loaded {
                let locale = locale_of(&s);
                let game_dir = s.settings.game_dir.clone();
                let id = s.send(Cmd::Store { locale, game_dir });
                s.pending.insert(id, 31);
            }
        });
    }
    {
        let w = ui.as_weak();
        let st = st.clone();
        ui.on_settings_check_update(move || {
            let ui = w.upgrade().unwrap();
            let mut s = st.borrow_mut();
            ui.set_update_status("Suche nach Updates …".into());
            ui.set_update_installing(false);
            s.send(Cmd::CheckUpdate);
        });
    }
    {
        let w = ui.as_weak();
        let st = st.clone();
        ui.on_install_update(move || {
            let ui = w.upgrade().unwrap();
            let mut s = st.borrow_mut();
            let Some(info) = s.latest_update.clone() else {
                return;
            };
            ui.set_update_installing(true);
            ui.set_update_status("Update wird heruntergeladen und vorbereitet …".into());
            let id = s.send(Cmd::InstallUpdate(info));
            s.pending.insert(id, 5);
        });
    }
    {
        let w = ui.as_weak();
        ui.on_open_repo(move || {
            let _ = w.upgrade();
            let _ = open_url("https://github.com/Nick768/sims4-content-manager");
        });
    }
    {
        let w = ui.as_weak();
        let st = st.clone();
        ui.on_open_update_url(move || {
            let ui = w.upgrade().unwrap();
            let url = ui.get_update_url().to_string();
            if !url.is_empty() {
                let _ = open_url(&url);
            }
            let _ = st.borrow();
        });
    }
    {
        let w = ui.as_weak();
        let st = st.clone();
        ui.on_settings_open_logs(move || {
            let s = st.borrow();
            let _ = sims4cm_store::open_folder(&s.paths.logs_dir);
        });
    }
    // ---------- Mods ----------
    {
        let w = ui.as_weak();
        let st = st.clone();
        ui.on_mods_refresh(move || {
            let ui = w.upgrade().unwrap();
            let mut s = st.borrow_mut();
            let Some(m) = s.mods_dir.clone() else {
                msg(&ui, 1, "Kein Mods-Ordner bekannt – bitte in den Einstellungen wählen.");
                return;
            };
            ui.set_mods_loading(true);
            let id = s.send(Cmd::ModsScan { mods_dir: m });
            s.pending.insert(id, 40);
        });
    }
    {
        let w = ui.as_weak();
        let st = st.clone();
        ui.on_mods_filter_edited(move |text| {
            let mut s = st.borrow_mut();
            s.mods_query = text.to_string();
            if let Some(ui) = w.upgrade() {
                refresh_mods_ui(&ui, &mut s, "");
            }
        });
    }
    {
        let w = ui.as_weak();
        let st = st.clone();
        ui.on_mods_clear_filter(move || {
            let ui = w.upgrade().unwrap();
            let mut s = st.borrow_mut();
            s.mods_query.clear();
            ui.set_mods_filter_text("".into());
            refresh_mods_ui(&ui, &mut s, "");
        });
    }
    {
        let w = ui.as_weak();
        let st = st.clone();
        ui.on_mods_toggle(move |key| {
            let ui = w.upgrade().unwrap();
            let mut s = st.borrow_mut();
            let Some(m) = s.mods_dir.clone() else { return; };
            ui.set_mods_loading(true);
            let id = s.send(Cmd::ModsToggle {
                mods_dir: m,
                path: PathBuf::from(key.as_str()),
            });
            s.pending.insert(id, 40);
        });
    }
    {
        let w = ui.as_weak();
        let st = st.clone();
        ui.on_mods_delete(move |key| {
            let ui = w.upgrade().unwrap();
            let mut s = st.borrow_mut();
            s.pending_mod_delete = Some(key.to_string());
            ui.set_mod_delete_label(key.into());
            ui.set_show_mod_delete(true);
        });
    }
    {
        let w = ui.as_weak();
        let st = st.clone();
        ui.on_mods_confirm_delete(move || {
            let ui = w.upgrade().unwrap();
            let mut s = st.borrow_mut();
            ui.set_show_mod_delete(false);
            let Some(key) = s.pending_mod_delete.take() else { return; };
            let Some(m) = s.mods_dir.clone() else { return; };
            ui.set_mods_loading(true);
            let to_trash = s.settings.delete_to_trash;
            let id = s.send(Cmd::ModsDelete {
                mods_dir: m,
                paths: vec![PathBuf::from(key)],
                to_trash,
            });
            s.pending.insert(id, 40);
        });
    }
    {
        let w = ui.as_weak();
        let st = st.clone();
        ui.on_mods_cancel_delete(move || {
            let ui = w.upgrade().unwrap();
            st.borrow_mut().pending_mod_delete = None;
            ui.set_show_mod_delete(false);
        });
    }
    {
        let st = st.clone();
        ui.on_mods_open_folder(move || {
            let s = st.borrow();
            if let Some(m) = &s.mods_dir {
                let _ = std::fs::create_dir_all(m);
                let _ = sims4cm_store::open_folder(m);
            }
        });
    }
    // ---------- Fehlerprotokolle ----------
    {
        let w = ui.as_weak();
        let st = st.clone();
        ui.on_logs_refresh(move || {
            let ui = w.upgrade().unwrap();
            let mut s = st.borrow_mut();
            let Some(docs) = docs_dir_from_tray(s.tray.as_deref()) else {
                msg(&ui, 1, "Sims-4-Ordner nicht gefunden – bitte in den Einstellungen wählen.");
                return;
            };
            ui.set_logs_loading(true);
            let mods = s.mods_dir.clone();
            let id = s.send(Cmd::LogsScan {
                docs_dir: docs,
                mods_dir: mods,
            });
            s.pending.insert(id, 41);
        });
    }
    {
        let w = ui.as_weak();
        let st = st.clone();
        ui.on_logs_open(move |key| {
            let ui = w.upgrade().unwrap();
            let s = st.borrow();
            let Some(analysis) = &s.logs else { return; };
            if let Some(l) = analysis
                .logs
                .iter()
                .find(|l| l.log_path.to_string_lossy() == key.as_str())
            {
                ui.set_log_detail_title(format!("{} · {}", l.title, l.kind).into());
                ui.set_log_detail_summary(l.summary.clone().into());
                ui.set_log_detail_suspected(
                    if l.suspected_mods.is_empty() {
                        "Verdächtige Mods: keine eindeutigen Treffer".to_string()
                    } else {
                        format!("Verdächtige Mods: {}", l.suspected_mods.join(", "))
                    }
                    .into(),
                );
                ui.set_log_detail_missing(
                    if l.not_installed.is_empty() {
                        "Fehlende Dateien: keine".to_string()
                    } else {
                        format!("Fehlende Dateien: {}", l.not_installed.join(", "))
                    }
                    .into(),
                );
                let mut details = l.details.clone();
                if !l.referenced_files.is_empty() {
                    details.push("\nErwähnte Dateien:\n".to_string());
                    details.extend(l.referenced_files.iter().cloned());
                }
                ui.set_log_detail_correlation(log_correlation_hint(&s.paths, l.modified).into());
                ui.set_log_detail_details(details.join("\n").into());
                ui.set_show_log_detail(true);
            }
        });
    }
    {
        let w = ui.as_weak();
        ui.on_logs_close_detail(move || {
            w.upgrade().unwrap().set_show_log_detail(false);
        });
    }
    {
        let st = st.clone();
        ui.on_logs_open_folder(move || {
            let s = st.borrow();
            if let Some(docs) = docs_dir_from_tray(s.tray.as_deref()) {
                let _ = sims4cm_store::open_folder(&docs);
            }
        });
    }
    {
        let w = ui.as_weak();
        let st = st.clone();
        ui.on_settings_browse_mods(move || {
            let ui = w.upgrade().unwrap();
            if let Some(dir) = rfd::FileDialog::new()
                .set_title("Sims-4-Mods-Ordner wählen")
                .pick_folder()
            {
                let dir = normalize_path(dir);
                let mut s = st.borrow_mut();
                s.settings.mods_dir = Some(dir.clone());
                s.mods_dir = Some(dir.clone());
                ui.set_settings_mods_text(dir.display().to_string().into());
                ui.set_mods_dir_text(dir.display().to_string().into());
                let _ = s.settings.save(&s.paths.settings_file);
                let id = s.send(Cmd::ModsScan { mods_dir: dir });
                s.pending.insert(id, 40);
            }
        });
    }
}

fn do_search(ui: &App, s: &mut State, append: bool) {
    let offset = if append { s.offset } else { 0 };
    if !append {
        s.selected_slugs.clear();
    }
    let locale = locale_of(s);
    let query = s.query.clone();
    let order = Some(sort_value(s.sort_index).to_string());
    let packs: Vec<String> = s.pack_code.clone().into_iter().collect();
    ui.set_searching(true);
    ui.set_busy(true);
    ui.set_busy_text("Suche in der Galerie …".into());
    ui.set_busy_fraction(0.1);
    if append {
        ui.set_busy_text("Weitere Ideen werden geladen …".into());
    }
    let id = s.send(Cmd::Search {
        locale,
        query,
        offset,
        limit: 24,
        order_by: order,
        packs,
    });
    s.pending.insert(id, 1);
}

fn start_batch(ui: &App, s: &mut State, tray: PathBuf, source: BatchSource) {
    let locale = locale_of(s);
    let cancel = Arc::new(AtomicBool::new(false));
    s.cancel_flag = Some(cancel.clone());
    ui.set_batch_running(true);
    ui.set_busy(true);
    ui.set_busy_text("Stapel-Download wird gestartet …".into());
    ui.set_busy_fraction(0.0);
    ui.set_queue_items(ModelRc::new(VecModel::from(Vec::<QueueItem>::new())));
    let id = s.send(Cmd::Batch {
        source,
        locale,
        tray,
        cancel,
    });
    s.pending.insert(id, 10);
}
