//! Store-Katalog, Pack-Status, Update-Check und experimenteller Pack-Download.

use serde::{Deserialize, Serialize};
use sims4cm_core::endpoints::Endpoints;
use sims4cm_core::error::{snippet, AppError, ErrorCode};
use sims4cm_core::game::{is_pack_code, pack_dir, scan_packs};
use sims4cm_core::http::HttpClient;
use sims4cm_core::process::hide_console_window;
use sims4cm_gallery::client::GalleryClient;
use sims4cm_gallery::models::GalleryPackInfo;
use std::collections::HashSet;
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StoreProduct {
    pub slug: String,
    pub title: String,
    pub price: Option<String>,
    pub is_free: bool,
    pub image_url: Option<String>,
    pub pack_code: Option<String>,
    pub store_url: String,
    pub installed: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateInfo {
    pub version: String,
    pub url: String,
    pub notes: String,
    pub published_at: Option<String>,
    pub is_newer: bool,
    /// Direkter Download-Link zum Windows-Release-ZIP (falls ermittelbar).
    pub asset_url: Option<String>,
}

pub fn pack_kind(pack_type: &str) -> &'static str {
    match pack_type.to_ascii_uppercase().as_str() {
        "EP" => "Erweiterungspack",
        "GP" => "Gameplay-Pack",
        "SP" => "Accessoires-Pack",
        "KIT" | "FP" => "Kit",
        "FREE" => "Kostenlos",
        _ => "Pack",
    }
}

/// Lädt den Pack-Katalog über die Galerie-Filterliste (Codes + Namen).
pub fn fetch_pack_catalog(
    http: &HttpClient,
    locale: &str,
) -> Result<Vec<GalleryPackInfo>, AppError> {
    let client = GalleryClient::new(http);
    Ok(client.filters(locale)?.packs)
}

/// Lädt die Store-Seite und liest die eingebetteten Produktdaten (Best-Effort).
pub fn fetch_store_products(
    http: &HttpClient,
    locale: &str,
    installed_codes: &HashSet<String>,
) -> Result<Vec<StoreProduct>, AppError> {
    let filters = fetch_pack_catalog(http, locale).unwrap_or_default();
    let code_by_name: Vec<(String, String)> = filters
        .iter()
        .map(|p| (normalize_name(&p.display_name), p.pack_code.clone()))
        .collect();

    let store_url = "https://www.ea.com/games/the-sims/the-sims-4/store/categories/all-packs";
    let resp = http.get_with_headers(
        store_url,
        Some("text/html"),
        &[("Accept-Language", "de-DE,de;q=0.9,en;q=0.8")],
    )?;
    let html = String::from_utf8_lossy(&resp.body);
    let unescaped = html.replace("\\\"", "\"");
    let mut products = Vec::new();
    let mut seen = HashSet::new();

    // Produktblöcke: "baseItem":{... "slug":"...","title":"...", ... "keyArt":{... "path":"..."}} ... "isFree":true/false
    for chunk in unescaped.split("\"baseItem\":{").skip(1) {
        let block = &chunk[..chunk.len().min(6000)];
        let slug = match extract_json_string(block, "\"slug\":\"") {
            Some(s) if !s.is_empty() && !matches!(s.as_str(), "the-sims-4") => s,
            _ => continue,
        };
        if !seen.insert(slug.clone()) {
            continue;
        }
        let title = extract_json_string(block, "\"title\":\"")
            .map(|s| unescape_json(&s))
            .unwrap_or_else(|| slug.clone());
        if !title.to_lowercase().contains("sims") {
            continue;
        }
        let image_url = extract_json_string(block, "\"path\":\"")
            .filter(|u| u.starts_with("http"))
            .map(|s| unescape_json(&s));
        let is_free = block.contains("\"isFree\":true");
        let price = extract_json_string(block, "\"displayPrice\":\"")
            .map(|s| unescape_json(&s))
            .map(|p| p.replace("\\u00a0", " "));
        let pack_code = match_pack_code(&title, &slug, &code_by_name);
        let installed = pack_code
            .as_ref()
            .map(|c| installed_codes.contains(c))
            .unwrap_or(false);
        products.push(StoreProduct {
            store_url: format!(
                "https://www.ea.com/games/the-sims/the-sims-4/store/packs/{}",
                slug
            ),
            slug,
            title,
            price,
            is_free,
            image_url,
            pack_code,
            installed,
        });
        if products.len() >= 300 {
            break;
        }
    }
    if products.is_empty() {
        // Fallback: Pack-Katalog aus den Galerie-Filtern.
        for p in filters {
            let installed = installed_codes.contains(&p.pack_code);
            let slug = p.pack_code.to_lowercase();
            products.push(StoreProduct {
                store_url: format!(
                    "https://www.ea.com/games/the-sims/the-sims-4/store/packs/{}",
                    slug
                ),
                slug,
                title: p.display_name,
                price: None,
                is_free: p.pack_type.eq_ignore_ascii_case("FREE"),
                image_url: None,
                pack_code: Some(p.pack_code),
                installed,
            });
        }
    }
    Ok(products)
}

fn normalize_name(s: &str) -> String {
    let mut s = s.to_lowercase();
    for brand in [
        "the sims™ 4",
        "the sims 4",
        "the sims",
        "die sims™ 4",
        "die sims 4",
        "die sims",
        "sims 4",
        "sims™ 4",
    ] {
        s = s.replace(brand, "");
    }
    for noise in ['™', '®', '©', '-', '–', '—', ':', '·', '_'] {
        s = s.replace(noise, " ");
    }
    s = s.replace('&', "and");
    s.chars()
        .filter(|c| c.is_alphanumeric())
        .collect::<String>()
}

fn normalize_slug(slug: &str) -> String {
    let s = slug.to_lowercase().replace('-', " ");
    normalize_name(&s)
}

/// Match a store product to a gallery pack code.
///
/// Store titles are localized (e.g. "Die Sims™ 4 Jahreszeiten"), while the EA
/// slug and the gallery catalog are English. Therefore the slug is the primary
/// key; localized titles are only a fallback.
fn match_pack_code(
    title: &str,
    slug: &str,
    code_by_name: &[(String, String)],
) -> Option<String> {
    // Some EA slugs carry the pack code directly (e.g. `...-ep18`).
    for part in slug.split(['-', '_']) {
        let lower = part.to_ascii_lowercase();
        if lower.len() >= 3
            && lower.len() <= 5
            && (lower.starts_with("ep") || lower.starts_with("gp") || lower.starts_with("sp"))
            && lower[2..].chars().all(|c| c.is_ascii_digit())
        {
            let code = lower.to_ascii_uppercase();
            if code_by_name.iter().any(|(_, c)| c == &code) {
                return Some(code);
            }
        }
    }
    // A few packs have unrelated marketing display names in the gallery filter.
    let alias = match slug {
        "the-sims-4-romantic-garden-stuff" => Some("SP06"),
        "the-sims-4-movie-hangout-stuff" => Some("SP05"),
        _ => None,
    };
    if let Some(code) = alias {
        if code_by_name.iter().any(|(_, c)| c == code) {
            return Some(code.to_string());
        }
    }
    let title_norm = normalize_name(title);
    let slug_norm = normalize_slug(slug);
    let mut best: Option<(usize, String)> = None;
    let mut consider = |score: usize, code: &str| {
        if score >= 5 && best.as_ref().map(|(s, _)| score > *s).unwrap_or(true) {
            best = Some((score, code.to_string()));
        }
    };
    for (name, code) in code_by_name {
        if name.is_empty() {
            continue;
        }
        let common = |a: &str, b: &str| {
            if a == b {
                Some(a.len() * 4)
            } else if a.len() >= 5 && b.len() >= 5 && (a.contains(b) || b.contains(a)) {
                Some(a.len().min(b.len()) * 2)
            } else {
                None
            }
        };
        if let Some(score) = common(&title_norm, name) {
            consider(score, code);
        }
        if let Some(score) = common(&slug_norm, name) {
            // Slug matches are more reliable than localized title matches.
            consider(score + 1, code);
        }
    }
    best.map(|(_, c)| c)
}

fn extract_json_string(s: &str, key: &str) -> Option<String> {
    let start = s.find(key)? + key.len();
    let rest = &s[start..];
    let end = rest.find('"')?;
    Some(rest[..end].to_string())
}

fn unescape_json(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            match chars.next() {
                Some('n') => out.push('\n'),
                Some('t') => out.push('\t'),
                Some('"') => out.push('"'),
                Some('\\') => out.push('\\'),
                Some('u') => {
                    let hex: String = chars.by_ref().take(4).collect();
                    if let Ok(v) = u32::from_str_radix(&hex, 16) {
                        if let Some(c) = char::from_u32(v) {
                            out.push(c);
                        }
                    }
                }
                Some(other) => out.push(other),
                None => {}
            }
        } else {
            out.push(c);
        }
    }
    out
}

/// Prüft GitHub Releases über die Web-Weiterleitung von `/releases/latest`.
///
/// Bewusst nicht über die GitHub-API: die unauthentifizierte API ist auf 60
/// Anfragen pro Stunde und IP begrenzt (HTTP 403 „API rate limit exceeded“),
/// was bei mehreren Geräten hinter derselben IP oder häufigen Starts sofort
/// zu Update-Fehlern führt. Die Web-Weiterleitung liefert das Tag ohne Limit.
pub fn check_update(http: &HttpClient, current_version: &str) -> Result<UpdateInfo, AppError> {
    let update_url = &http.endpoints.update_url;
    let resp = match http.get_with_headers(
        update_url,
        Some("text/html,application/xhtml+xml"),
        &[("Accept", "text/html,application/xhtml+xml")],
    ) {
        Ok(r) => r,
        Err(e) if e.context.get("http_status").and_then(|v| v.as_u64()) == Some(404) => {
            // Noch kein Release veröffentlicht – kein Fehler.
            return Ok(UpdateInfo {
                is_newer: false,
                version: current_version.to_string(),
                url: "https://github.com/Nick768/sims4-content-manager/releases".into(),
                notes: String::new(),
                published_at: None,
                asset_url: None,
            });
        }
        Err(e) => return Err(e),
    };
    let tag = release_tag_from_url(&resp.url)
        .or_else(|| release_tag_from_html(&resp.body))
        .ok_or_else(|| {
            AppError::new(
                ErrorCode::Update,
                "Die Update-Antwort enthielt keine Version",
                "Versuche es später nochmal.",
                "GitHub-Release-Seite ohne erkennbaren Tag",
            )
            .with_context("url", update_url.clone())
            .with_context("final_url", resp.url.clone())
            .with_context("response_snippet", snippet(&resp.body))
        })?;
    let version = tag.trim_start_matches('v').to_string();
    if version.is_empty() {
        return Err(AppError::new(
            ErrorCode::Update,
            "Die Update-Antwort enthielt keine Version",
            "Versuche es später nochmal.",
            "GitHub-Release-Tag war leer",
        ));
    }
    let base = repo_base_from_url(&resp.url)
        .or_else(|| repo_base_from_url(update_url))
        .unwrap_or_else(|| "https://github.com/Nick768/sims4-content-manager".to_string());
    let url = if resp.url.contains("/releases/tag/") {
        resp.url.clone()
    } else {
        format!("{}/releases/tag/{}", base, tag)
    };
    // Release-Seite: Changelog, Datum und Asset-Liste (best effort; ein
    // fehlgeschlagener Detail-Abruf darf den Update-Check nicht kippen).
    let mut page_body = resp.body.clone();
    if release_notes_from_html(&page_body).is_none() && url != resp.url {
        if let Ok(page) = http.get_with_headers(
            &url,
            Some("text/html,application/xhtml+xml"),
            &[("Accept", "text/html,application/xhtml+xml")],
        ) {
            page_body = page.body;
        }
    }
    let notes = release_notes_from_html(&page_body).unwrap_or_default();
    let published_at = release_date_from_html(&page_body);
    let asset_url = fetch_release_asset(http, &base, &tag, &version);
    Ok(UpdateInfo {
        is_newer: version_is_newer(&version, current_version),
        version,
        url,
        notes,
        published_at,
        asset_url,
    })
}

fn repo_base_from_url(url: &str) -> Option<String> {
    let idx = url.find("/releases")?;
    let base = &url[..idx];
    if base.starts_with("https://github.com/") {
        Some(base.trim_end_matches('/').to_string())
    } else {
        None
    }
}

fn fetch_release_asset(
    http: &HttpClient,
    repo_base: &str,
    tag: &str,
    version: &str,
) -> Option<String> {
    let assets_url = format!("{}/releases/expanded_assets/{}", repo_base, tag);
    if let Ok(resp) = http.get_with_headers(
        &assets_url,
        Some("text/html,application/xhtml+xml"),
        &[("Accept", "text/html,application/xhtml+xml")],
    ) {
        if let Some(url) = release_zip_from_html(&resp.body) {
            if url.starts_with("http://") || url.starts_with("https://") {
                return Some(url);
            }
            if url.starts_with("/releases/") {
                return Some(format!("{}{}", repo_base, url));
            }
            if url.starts_with('/') {
                return Some(format!("https://github.com{}", url));
            }
            if url.starts_with("http://") || url.starts_with("https://") {
                return Some(url);
            }
            return Some(format!("{}/{}", repo_base, url));
        }
    }
    Some(format!(
        "{}/releases/download/{}/Sims4ContentManager-{}-windows.zip",
        repo_base, tag, version
    ))
}

/// Sucht in der GitHub-Asset-Liste den Windows-Release-ZIP-Link.
fn release_zip_from_html(body: &[u8]) -> Option<String> {
    let text = String::from_utf8_lossy(body);
    let mut offset = 0usize;
    const NEEDLE: &str = "/releases/download/";
    while let Some(pos) = text[offset..].find(NEEDLE) {
        let start = offset + pos;
        let raw = text[start..]
            .split(['"', '\'', '<', ' '])
            .next()
            .unwrap_or("");
        let raw = raw.replace("&amp;", "&");
        let lower = raw.to_ascii_lowercase();
        if lower.ends_with(".zip") {
            return Some(raw);
        }
        offset = start + NEEDLE.len();
    }
    None
}

/// Extrahiert die Release-Notes aus dem HTML der GitHub-Release-Seite.
fn release_notes_from_html(body: &[u8]) -> Option<String> {
    let text = String::from_utf8_lossy(body);
    let marker = "data-test-selector=\"body-content\"";
    if let Some(start) = text.find(marker) {
        if let Some(rel_tag_end) = text[start..].find('>') {
            let after_tag = start + rel_tag_end + 1;
            let rest = &text[after_tag..];
            let end = rest.find("</div>").unwrap_or(rest.len());
            let html = &rest[..end];
            let plain = html_to_text(html);
            let trimmed = plain.trim().to_string();
            if !trimmed.is_empty() {
                return Some(trimmed);
            }
        }
    }
    // Fallback: og:description-Meta-Tag
    let meta_idx = text.find("property=\"og:description\"")?;
    let content_after = &text[meta_idx..];
    let cstart = content_after.find("content=\"")? + "content=\"".len();
    let cend = content_after[cstart..].find('"')? + cstart;
    let fallback = html_to_text(&content_after[cstart..cend]);
    let fb = fallback.trim().to_string();
    if fb.is_empty() { None } else { Some(fb) }
}

fn release_date_from_html(body: &[u8]) -> Option<String> {
    let text = String::from_utf8_lossy(body);
    let idx = text.find("<relative-time")?;
    let rest = &text[idx..];
    let d = rest.find("datetime=\"")? + "datetime=\"".len();
    let end = rest[d..].find('"')? + d;
    let value = rest[d..end].trim();
    if value.is_empty() { None } else { Some(value.to_string()) }
}

fn html_unescape(input: &str) -> String {
    input
        .replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&#x27;", "'")
        .replace("&nbsp;", " ")
}

fn html_to_text(html: &str) -> String {
    let mut out = String::new();
    let mut rest = html;
    let mut last_was_space = false;
    let mut push_text = |segment: &str, out: &mut String, last_was_space: &mut bool| {
        for ch in html_unescape(segment).chars() {
            if ch == '\n' || ch == '\r' {
                if !out.ends_with('\n') {
                    out.push('\n');
                }
                *last_was_space = false;
            } else if ch.is_whitespace() {
                if !*last_was_space && !out.ends_with('\n') {
                    out.push(' ');
                    *last_was_space = true;
                }
            } else {
                out.push(ch);
                *last_was_space = false;
            }
        }
    };
    while let Some(lt) = rest.find('<') {
        push_text(&rest[..lt], &mut out, &mut last_was_space);
        let after = &rest[lt + 1..];
        let Some(gt) = after.find('>') else {
            rest = "";
            break;
        };
        let tag = after[..gt].trim().to_ascii_lowercase();
        let name = tag
            .trim_start_matches('/')
            .split(|c: char| c.is_whitespace() || c == '/')
            .next()
            .unwrap_or("");
        let block = matches!(
            name,
            "p" | "div" | "li" | "ul" | "ol" | "h1" | "h2" | "h3" | "h4" | "br" | "pre" | "code"
        );
        if block {
            if !out.is_empty() && !out.ends_with('\n') {
                out.push('\n');
            }
            if !tag.starts_with('/') && name == "li" {
                if !out.is_empty() && !out.ends_with('\n') {
                    out.push('\n');
                }
                out.push_str("• ");
            }
            last_was_space = false;
        } else if !tag.starts_with('/') && name == "img" {
            // ignore images
        }
        rest = &after[gt + 1..];
    }
    push_text(rest, &mut out, &mut last_was_space);
    // Mehrfache Leerzeilen auf eine reduzieren.
    let mut cleaned = String::new();
    for line in out.lines() {
        let l = line.trim();
        if l.is_empty() && (cleaned.is_empty() || cleaned.ends_with("\n\n")) {
            continue;
        }
        cleaned.push_str(l);
        cleaned.push('\n');
    }
    cleaned.trim().to_string()
}

/// Lädt das Release-ZIP, extrahiert die Programme nach `staging_dir` und
/// prüft, dass eine nutzbare Manager-Programmdatei enthalten ist.
pub fn download_and_stage_update(
    http: &HttpClient,
    info: &UpdateInfo,
    staging_dir: &Path,
) -> Result<(), AppError> {
    let asset_url = info.asset_url.as_deref().ok_or_else(|| {
        AppError::new(
            ErrorCode::Update,
            "Für dieses Release wurde kein Download gefunden",
            "Öffne die Release-Seite im Browser und lade die ZIP manuell herunter.",
            "UpdateInfo enthielt keine asset_url",
        )
        .with_context("version", info.version.clone())
    })?;
    let resp = http
        .get_with_headers(asset_url, Some("application/octet-stream"), &[])
        .map_err(|e| {
            e.with_context("asset_url", asset_url.to_string())
                .with_context("version", info.version.clone())
        })?;
    let _ = fs::remove_dir_all(staging_dir);
    fs::create_dir_all(staging_dir).map_err(|e| {
        AppError::new(
            ErrorCode::Update,
            "Update-Ordner konnte nicht angelegt werden",
            "Prüfe die Schreibrechte im Temp-Ordner.",
            format!("create_dir_all({}): {e}", staging_dir.display()),
        )
    })?;
    let cursor = std::io::Cursor::new(resp.body);
    let mut archive = zip::ZipArchive::new(cursor).map_err(|e| {
        AppError::new(
            ErrorCode::Update,
            "Das Update-ZIP ist beschädigt",
            "Versuche es nochmal.",
            format!("ZipArchive: {e}"),
        )
        .with_context("asset_url", asset_url.to_string())
    })?;
    let mut found_ui = false;
    for i in 0..archive.len() {
        let mut file = archive.by_index(i).map_err(|e| {
            AppError::new(
                ErrorCode::Update,
                "Update-ZIP konnte nicht gelesen werden",
                "Versuche es nochmal.",
                format!("ZipArchive[{i}]: {e}"),
            )
        })?;
        let Some(enclosed) = file.enclosed_name() else {
            continue;
        };
        let Some(name) = enclosed.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        let lower = name.to_ascii_lowercase();
        let target_name = if lower == "sims4contentmanager.exe"
            || lower == "sims4contentmanager"
            || lower == "ui.bin"
        {
            found_ui = true;
            "ui.bin"
        } else if lower == "sims4cm.exe" || lower == "sims4cm" || lower == "cli.bin" {
            "cli.bin"
        } else {
            continue;
        };
        let target = staging_dir.join(target_name);
        let mut out = fs::File::create(&target).map_err(|e| {
            AppError::new(
                ErrorCode::Update,
                "Update-Datei konnte nicht geschrieben werden",
                "Prüfe den freien Speicherplatz.",
                format!("create({}): {e}", target.display()),
            )
        })?;
        std::io::copy(&mut file, &mut out).map_err(|e| {
            AppError::new(
                ErrorCode::Update,
                "Update-Datei konnte nicht geschrieben werden",
                "Prüfe den freien Speicherplatz.",
                format!("copy({}): {e}", target.display()),
            )
        })?;
    }
    if !found_ui {
        return Err(AppError::new(
            ErrorCode::Update,
            "Das Update-ZIP enthält keine passende Programmdatei",
            "Öffne die Release-Seite im Browser.",
            format!("ZIP ohne Manager-Programmdatei: {asset_url}"),
        ));
    }
    Ok(())
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdatePlan {
    pub version: String,
    pub staging_dir: PathBuf,
    pub script_path: PathBuf,
    pub install_dir: PathBuf,
}

/// Bereitet das Selbst-Update vor: ZIP laden/entpacken und ein Skript schreiben,
/// das nach Beenden des aktuellen Prozesses die EXEs austauscht und neu startet.
pub fn prepare_update(
    http: &HttpClient,
    info: &UpdateInfo,
    current_exe: &Path,
    pid: u32,
) -> Result<UpdatePlan, AppError> {
    let install_dir = current_exe
        .parent()
        .map(Path::to_path_buf)
        .ok_or_else(|| {
            AppError::new(
                ErrorCode::Update,
                "Installationsordner nicht gefunden",
                "Starte das Programm aus einem normalen Ordner.",
                format!("current_exe ohne parent: {}", current_exe.display()),
            )
        })?;
    let root = std::env::temp_dir().join(format!("Sims4ContentManager-update-{pid}"));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(&root).map_err(|e| {
        AppError::new(
            ErrorCode::Update,
            "Update-Ordner konnte nicht angelegt werden",
            "Prüfe die Schreibrechte im Temp-Ordner.",
            format!("create_dir_all({}): {e}", root.display()),
        )
    })?;
    let staging_dir = root.join("files");
    download_and_stage_update(http, info, &staging_dir)?;
    let (script_path, script) = if cfg!(windows) {
        (root.join("update.cmd"), windows_update_script(current_exe, &staging_dir, pid))
    } else {
        (root.join("update.sh"), unix_update_script(current_exe, &staging_dir, pid))
    };
    fs::write(&script_path, script).map_err(|e| {
        AppError::new(
            ErrorCode::Update,
            "Update-Skript konnte nicht geschrieben werden",
            "Prüfe die Schreibrechte im Temp-Ordner.",
            format!("write({}): {e}", script_path.display()),
        )
    })?;
    Ok(UpdatePlan {
        version: info.version.clone(),
        staging_dir,
        script_path,
        install_dir,
    })
}

fn batch_escape(path: &Path) -> String {
    path.display().to_string().replace('%', "%%")
}

fn windows_update_script(ui_path: &Path, staging_dir: &Path, pid: u32) -> String {
    let src = batch_escape(staging_dir);
    let ui = batch_escape(ui_path);
    // Auch auf einem Nicht-Windows-Host testbar: Windows-Pfade werden am
    // Backslash getrennt, unabhängig von der Pfadsemantik des Hosts.
    let ui_str = ui_path.to_string_lossy();
    let cli_path = if let Some((dir, _)) = ui_str.rsplit_once('\\') {
        PathBuf::from(format!("{dir}\\sims4cm.exe"))
    } else {
        ui_path.with_file_name("sims4cm.exe")
    };
    let cli = batch_escape(&cli_path);
    format!(
        "@echo off\r\nsetlocal\r\nset \"PID={pid}\"\r\nset \"SRC={src}\"\r\nset \"UI={ui}\"\r\nset \"CLI={cli}\"\r\nset /a WAIT=0\r\n:wait\r\ntasklist /FI \"PID eq %PID%\" 2>nul | find \"%PID%\" >nul\r\nif errorlevel 1 goto replace\r\nset /a WAIT+=1\r\nif %WAIT% GEQ 150 goto replace\r\nping -n 2 127.0.0.1 >nul\r\ngoto wait\r\n:replace\r\nif exist \"%UI%.old\" del /f /q \"%UI%.old\" >nul 2>&1\r\nif exist \"%CLI%.old\" del /f /q \"%CLI%.old\" >nul 2>&1\r\nif exist \"%UI%\" move /y \"%UI%\" \"%UI%.old\" >nul\r\nif exist \"%CLI%\" move /y \"%CLI%\" \"%CLI%.old\" >nul\r\ncopy /y \"%SRC%\\ui.bin\" \"%UI%\" >nul\r\nif errorlevel 1 goto rollback\r\nif exist \"%SRC%\\cli.bin\" copy /y \"%SRC%\\cli.bin\" \"%CLI%\" >nul\r\nstart \"\" \"%UI%\"\r\ndel /f /q \"%UI%.old\" >nul 2>&1\r\ndel /f /q \"%CLI%.old\" >nul 2>&1\r\ngoto cleanup\r\n:rollback\r\nif exist \"%UI%.old\" move /y \"%UI%.old\" \"%UI%\" >nul 2>&1\r\nif exist \"%CLI%.old\" move /y \"%CLI%.old\" \"%CLI%\" >nul 2>&1\r\n:cleanup\r\ndel /f /q \"%SRC%\\*.*\" >nul 2>&1\r\nrmdir \"%SRC%\" >nul 2>&1\r\n(goto) 2>nul & del \"%~f0\"\r\n"
    )
}

fn shell_quote(path: &Path) -> String {
    format!("'{}'", path.display().to_string().replace('\'', "'\\''"))
}

fn unix_update_script(ui_path: &Path, staging_dir: &Path, pid: u32) -> String {
    let install_dir = ui_path.parent().unwrap_or_else(|| Path::new("."));
    let src = shell_quote(staging_dir);
    let ui = shell_quote(ui_path);
    let cli = shell_quote(&install_dir.join("sims4cm"));
    format!(
        "#!/bin/sh\nwhile kill -0 {pid} 2>/dev/null; do sleep 0.2; done\ncp -f {src}/ui.bin {ui} && chmod +x {ui} || exit 1\nif [ -f {src}/cli.bin ]; then cp -f {src}/cli.bin {cli} && chmod +x {cli}; fi\n{ui} >/dev/null 2>&1 &\nrm -rf {src}\nrm -f \"$0\"\n"
    )
}

/// Extrahiert den Release-Tag aus der finalen Redirect-URL
/// (`.../releases/tag/v0.2.0`).
fn release_tag_from_url(url: &str) -> Option<String> {
    let after = url.split("/releases/tag/").nth(1)?;
    let raw = after.split(['?', '#', '/']).next()?.trim();
    if raw.is_empty() || raw.contains('*') || raw.contains('{') {
        return None;
    }
    Some(raw.to_string())
}

/// Fallback, falls die finale URL nicht das Tag enthält: sucht den ersten
/// echten `/releases/tag/<tag>`-Link im HTML.
fn release_tag_from_html(body: &[u8]) -> Option<String> {
    let text = String::from_utf8_lossy(body);
    let mut offset = 0usize;
    const NEEDLE: &str = "/releases/tag/";
    while let Some(pos) = text[offset..].find(NEEDLE) {
        let start = offset + pos + NEEDLE.len();
        let raw = text[start..]
            .split(|c: char| {
                !(c.is_ascii_alphanumeric() || c == '.' || c == '-' || c == '_' || c == '+')
            })
            .next()
            .unwrap_or("");
        let candidate = raw.trim_start_matches('v');
        if candidate
            .chars()
            .next()
            .map(|c| c.is_ascii_digit())
            .unwrap_or(false)
        {
            return Some(raw.to_string());
        }
        offset = start;
    }
    None
}

fn parse_semver(v: &str) -> (u32, u32, u32) {
    let mut it = v.trim().trim_start_matches('v').split('.');
    let a = it.next().and_then(|x| x.parse().ok()).unwrap_or(0);
    let b = it.next().and_then(|x| x.parse().ok()).unwrap_or(0);
    let c = it
        .next()
        .and_then(|x| x.split('-').next())
        .and_then(|x| x.parse().ok())
        .unwrap_or(0);
    (a, b, c)
}

pub fn version_is_newer(candidate: &str, current: &str) -> bool {
    parse_semver(candidate) > parse_semver(current)
}

#[derive(Debug, Clone, Deserialize)]
pub struct PackManifest {
    pub code: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub version: String,
    pub files: Vec<PackManifestFile>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct PackManifestFile {
    pub url: String,
    #[serde(default)]
    pub path: String,
    #[serde(default)]
    pub sha256: Option<String>,
    #[serde(default)]
    pub size: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct PackInstallReport {
    pub code: String,
    pub files: usize,
    pub bytes: u64,
    pub backup_zip: Option<String>,
    pub dest: String,
}

/// Experimenteller Pack-Download: lädt ein Manifest (`data/packs/<CODE>.json` oder URL-Template)
/// und installiert die Dateien nach `<Game>/EP01` usw., mit Backup des vorhandenen Ordners.
pub fn install_pack_from_manifest(
    http: &HttpClient,
    data_dir: &Path,
    game_dir: &Path,
    code: &str,
    manifest_override: Option<&Path>,
) -> Result<PackInstallReport, AppError> {
    let code_upper = code.trim().to_ascii_uppercase();
    let (manifest, manifest_src) =
        load_pack_manifest(http, data_dir, &code_upper, manifest_override)?;
    if !manifest.code.eq_ignore_ascii_case(&code_upper) {
        return Err(AppError::new(
            ErrorCode::Pack,
            "Das Pack-Manifest passt nicht zum Pack",
            "Prüfe die Manifest-Datei.",
            format!("Manifest-Code {} statt {code_upper}", manifest.code),
        ));
    }
    let dest = pack_dir(game_dir, &code_upper);
    let backup_zip = if dest.exists() {
        let backup_dir = data_dir.join("backups");
        let _ = fs::create_dir_all(&backup_dir);
        let zip_path = backup_dir.join(format!("pack-{}-{}.zip", code_upper, now_secs()));
        zip_dir(&dest, &zip_path).map_err(|e| {
            AppError::new(
                ErrorCode::FsTray,
                "Das Backup des Pack-Ordners ist fehlgeschlagen",
                "Prüfe den Schreibzugriff und den freien Speicherplatz.",
                format!("ZIP {}: {e}", zip_path.display()),
            )
        })?;
        Some(zip_path.to_string_lossy().to_string())
    } else {
        None
    };

    let mut report = PackInstallReport {
        code: code_upper.clone(),
        files: 0,
        bytes: 0,
        backup_zip,
        dest: dest.to_string_lossy().to_string(),
    };

    for (idx, f) in manifest.files.iter().enumerate() {
        let url = resolve_manifest_url(&manifest_src, &f.url);
        let bytes = if url.starts_with("http://") || url.starts_with("https://") {
            http.get(&url)?.body
        } else {
            fs::read(url.trim_start_matches("file://")).map_err(|e| {
                AppError::new(
                    ErrorCode::Pack,
                    "Die Pack-Datei konnte nicht gelesen werden",
                    "Prüfe die Manifest-Datei und den Pfad.",
                    format!("{url}: {e}"),
                )
            })?
        };
        if let Some(expect) = &f.sha256 {
            let got = sha256_hex(&bytes);
            if !got.eq_ignore_ascii_case(expect) {
                return Err(AppError::new(
                    ErrorCode::Pack,
                    "Die Pack-Datei ist beschädigt",
                    "Versuche den Download erneut oder wähle ein anderes Manifest.",
                    format!("SHA256 {url}: erwartet {expect}, erhalten {got}"),
                ));
            }
        }
        if let Some(size) = f.size {
            if bytes.len() as u64 != size {
                return Err(AppError::new(
                    ErrorCode::Pack,
                    "Die Pack-Datei hat die falsche Größe",
                    "Versuche den Download erneut.",
                    format!("{url}: erwartet {size}, erhalten {}", bytes.len()),
                ));
            }
        }
        let rel = if f.path.trim().is_empty() {
            PathBuf::from(format!("{code_upper}_{idx}.package"))
        } else {
            PathBuf::from(f.path.trim_start_matches('/'))
        };
        if rel
            .components()
            .any(|c| matches!(c, std::path::Component::ParentDir))
        {
            return Err(AppError::new(
                ErrorCode::Pack,
                "Das Pack-Manifest enthält einen ungültigen Pfad",
                "Prüfe die Manifest-Datei.",
                format!("Pfad-Traversal: {}", rel.display()),
            ));
        }
        let target = dest.join(&rel);
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent).map_err(|e| {
                AppError::new(
                    ErrorCode::FsTray,
                    "Der Pack-Ordner konnte nicht angelegt werden",
                    "Prüfe Schreibrechte und freien Speicher.",
                    format!("{}: {e}", parent.display()),
                )
            })?;
        }
        fs::write(&target, &bytes).map_err(|e| {
            AppError::new(
                ErrorCode::FsTray,
                "Die Pack-Datei konnte nicht geschrieben werden",
                "Prüfe Schreibrechte, freien Speicher und ob das Spiel läuft.",
                format!("{}: {e}", target.display()),
            )
        })?;
        report.files += 1;
        report.bytes += bytes.len() as u64;
    }
    Ok(report)
}

/// Übernimmt ein Pack aus einer vorhandenen EA-Basisinstallation (offizieller,
/// kostenloser Basis-Download) in den Ziel-Spielordner. Die Pack-Deltas liegen
/// dort unter `<Quelle>/Delta/<CODE>`; ein Manifest ist dafür nicht nötig.
pub fn import_pack_from_install(
    source_game_dir: &Path,
    data_dir: &Path,
    game_dir: &Path,
    code: &str,
) -> Result<PackInstallReport, AppError> {
    let code_upper = code.trim().to_ascii_uppercase();
    if !is_pack_code(&code_upper) {
        return Err(AppError::new(
            ErrorCode::Pack,
            "Ungültiger Pack-Code",
            "Verwende einen Code wie EP01, GP01 oder SP01.",
            format!("Pack-Code: {code}"),
        ));
    }
    let candidates = [
        source_game_dir.join("Delta").join(&code_upper),
        source_game_dir.join(&code_upper),
        source_game_dir.join("Game").join("Bin").join("Packs").join(&code_upper),
    ];
    let Some(src) = candidates.iter().find(|p| p.is_dir()) else {
        return Err(AppError::new(
            ErrorCode::Pack,
            format!("Pack {code_upper} wurde in der Quellinstallation nicht gefunden"),
            "Wähle den Spielordner der kostenlosen EA-Basisinstallation (enthält Delta/<CODE>).",
            format!("Quelle: {}", source_game_dir.display()),
        ));
    };
    let dest = pack_dir(game_dir, &code_upper);
    let backup_zip = if dest.exists() {
        let backup_dir = data_dir.join("backups");
        let _ = fs::create_dir_all(&backup_dir);
        let zip_path = backup_dir.join(format!("pack-{}-{}.zip", code_upper, now_secs()));
        zip_dir(&dest, &zip_path).map_err(|e| {
            AppError::new(
                ErrorCode::FsTray,
                "Das Backup des Pack-Ordners ist fehlgeschlagen",
                "Prüfe den Schreibzugriff und den freien Speicherplatz.",
                format!("ZIP {}: {e}", zip_path.display()),
            )
        })?;
        Some(zip_path.to_string_lossy().to_string())
    } else {
        None
    };
    fs::create_dir_all(&dest).map_err(|e| {
        AppError::new(
            ErrorCode::FsTray,
            "Der Pack-Ordner konnte nicht angelegt werden",
            "Prüfe Schreibrechte und freien Speicher.",
            format!("{}: {e}", dest.display()),
        )
    })?;
    let (files, bytes) = copy_tree(src, &dest).map_err(|e| {
        AppError::new(
            ErrorCode::FsTray,
            "Das Pack konnte nicht kopiert werden",
            "Prüfe Schreibrechte, freien Speicher und ob das Spiel läuft.",
            format!("{} -> {}: {e}", src.display(), dest.display()),
        )
    })?;
    Ok(PackInstallReport {
        code: code_upper,
        files,
        bytes,
        backup_zip,
        dest: dest.to_string_lossy().to_string(),
    })
}

/// Übernimmt alle in einer EA-Basisinstallation gefundenen Packs.
pub fn import_all_packs_from_install(
    source_game_dir: &Path,
    data_dir: &Path,
    game_dir: &Path,
) -> Result<Vec<PackInstallReport>, AppError> {
    let codes = scan_packs(source_game_dir);
    if codes.is_empty() {
        return Err(AppError::new(
            ErrorCode::Pack,
            "Keine Packs in der Quellinstallation gefunden",
            "Wähle den Spielordner der kostenlosen EA-Basisinstallation (enthält Delta/<CODE>).",
            format!("Quelle: {}", source_game_dir.display()),
        ));
    }
    let mut out = Vec::new();
    for code in codes {
        out.push(import_pack_from_install(source_game_dir, data_dir, game_dir, &code)?);
    }
    Ok(out)
}

fn copy_tree(src: &Path, dest: &Path) -> std::io::Result<(usize, u64)> {
    let mut files = 0usize;
    let mut bytes = 0u64;
    for entry in fs::read_dir(src)? {
        let entry = entry?;
        let from = entry.path();
        let to = dest.join(entry.file_name());
        if from.is_dir() {
            fs::create_dir_all(&to)?;
            let (f, b) = copy_tree(&from, &to)?;
            files += f;
            bytes += b;
        } else {
            fs::copy(&from, &to)?;
            files += 1;
            bytes += entry.metadata().map(|m| m.len()).unwrap_or(0);
        }
    }
    Ok((files, bytes))
}

fn resolve_manifest_url(src: &str, url: &str) -> String {
    if url.starts_with("http://") || url.starts_with("https://") {
        return url.to_string();
    }
    if src.starts_with("http://") || src.starts_with("https://") {
        if let Some(pos) = src.rfind('/') {
            return format!("{}/{}", &src[..pos], url.trim_start_matches('/'));
        }
    }
    url.to_string()
}

fn load_pack_manifest(
    http: &HttpClient,
    data_dir: &Path,
    code: &str,
    override_path: Option<&Path>,
) -> Result<(PackManifest, String), AppError> {
    let mut candidates: Vec<String> = Vec::new();
    if let Some(p) = override_path {
        candidates.push(p.to_string_lossy().to_string());
    }
    candidates.push(
        data_dir
            .join("packs")
            .join(format!("{code}.json"))
            .to_string_lossy()
            .to_string(),
    );
    candidates.push(format!(
        "https://raw.githubusercontent.com/Nick768/sims4-content-manager/main/data/packs/{code}.json"
    ));
    let mut last_err = None;
    for src in candidates {
        let parsed = if src.starts_with("http://") || src.starts_with("https://") {
            http.get(&src)
                .ok()
                .and_then(|r| serde_json::from_slice::<PackManifest>(&r.body).ok())
        } else {
            fs::read(&src)
                .ok()
                .and_then(|b| serde_json::from_slice::<PackManifest>(&b).ok())
        };
        if let Some(m) = parsed {
            return Ok((m, src));
        }
        last_err = Some(src);
    }
    Err(AppError::new(
        ErrorCode::Pack,
        "Für dieses Pack wurde kein Manifest gefunden",
        "Lege data/packs/<CODE>.json an oder prüfe die Internetverbindung.",
        format!("Kein gültiges Manifest: {:?}", last_err),
    ))
}

fn zip_dir(src: &Path, out: &Path) -> std::io::Result<()> {
    let file = fs::File::create(out)?;
    let mut zip = zip::ZipWriter::new(file);
    let opts: zip::write::SimpleFileOptions = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated);
    fn walk(
        dir: &Path,
        base: &Path,
        zip: &mut zip::ZipWriter<fs::File>,
        opts: zip::write::SimpleFileOptions,
    ) -> std::io::Result<()> {
        for entry in fs::read_dir(dir)? {
            let entry = entry?;
            let path = entry.path();
            let rel = path.strip_prefix(base).unwrap_or(&path);
            if path.is_dir() {
                zip.add_directory(rel.to_string_lossy(), opts)?;
                walk(&path, base, zip, opts)?;
            } else {
                zip.start_file(rel.to_string_lossy(), opts)?;
                let mut f = fs::File::open(&path)?;
                let mut buf = Vec::new();
                f.read_to_end(&mut buf)?;
                zip.write_all(&buf)?;
            }
        }
        Ok(())
    }
    walk(src, src, &mut zip, opts)?;
    zip.finish()?;
    Ok(())
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    let mut h = Sha256::new();
    h.update(bytes);
    hex::encode(h.finalize())
}

fn now_secs() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// Öffnet eine URL im Standardbrowser.
pub fn open_url(url: &str) -> std::io::Result<()> {
    #[cfg(windows)]
    {
        let mut cmd = std::process::Command::new("cmd");
        cmd.args(["/C", "start", "", url]);
        hide_console_window(&mut cmd);
        cmd.spawn()?;
        Ok(())
    }
    #[cfg(target_os = "macos")]
    {
        std::process::Command::new("open").arg(url).spawn()?;
        Ok(())
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        std::process::Command::new("xdg-open").arg(url).spawn()?;
        Ok(())
    }
}

/// Öffnet einen Ordner im Dateimanager.
pub fn open_folder(path: &Path) -> std::io::Result<()> {
    #[cfg(windows)]
    {
        let mut cmd = std::process::Command::new("explorer");
        cmd.arg(path);
        hide_console_window(&mut cmd);
        cmd.spawn()?;
        Ok(())
    }
    #[cfg(target_os = "macos")]
    {
        std::process::Command::new("open").arg(path).spawn()?;
        Ok(())
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        std::process::Command::new("xdg-open").arg(path).spawn()?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn version_comparison() {
        assert!(version_is_newer("1.2.0", "1.1.9"));
        assert!(!version_is_newer("1.2.0", "1.2.0"));
        assert!(!version_is_newer("1.1.9", "1.2.0"));
        assert!(version_is_newer("v2.0.0", "v1.9.9"));
    }

    #[test]
    fn release_tag_extraction() {
        assert_eq!(
            release_tag_from_url("https://github.com/Nick768/sims4-content-manager/releases/tag/v0.2.0"),
            Some("v0.2.0".to_string())
        );
        assert_eq!(release_tag_from_url("https://github.com/Nick768/sims4-content-manager/releases"), None);
        let html = br#"<a href=\"/Nick768/sims4-content-manager/releases/tag/*name\">x</a><a href=\"/Nick768/sims4-content-manager/releases/tag/v0.2.0\">v</a>"#;
        assert_eq!(release_tag_from_html(html), Some("v0.2.0".to_string()));
    }

    #[test]
    fn release_notes_and_asset_parsing() {
        let html = br#"<div data-test-selector="body-content" class="markdown-body"><p>Neu &amp; besser</p><ul><li>Fix A</li><li>Fix B</li></ul></div>"#;
        let notes = release_notes_from_html(html).unwrap();
        assert!(notes.contains("Neu & besser"));
        assert!(notes.contains("• Fix A"));
        assert!(notes.contains("• Fix B"));
        let assets = br#"<a href="/Nick768/sims4-content-manager/releases/download/v0.3.0/Sims4ContentManager-0.3.0-windows.zip">zip</a>"#;
        let href = release_zip_from_html(assets).unwrap();
        assert!(href.ends_with("Sims4ContentManager-0.3.0-windows.zip"));
        let meta = br#"<meta property="og:description" content="Nur ein Fallback">"#;
        assert_eq!(release_notes_from_html(meta).as_deref(), Some("Nur ein Fallback"));
    }

    #[test]
    fn update_helpers_are_safe() {
        let ui = Path::new(r"D:\Portable Apps\Sims 4 Manager\MeinSimsTool.exe");
        let script = windows_update_script(ui, Path::new(r"C:\Temp\update\files"), 4242);
        assert!(script.contains("set \"UI=D:\\Portable Apps\\Sims 4 Manager\\MeinSimsTool.exe\""));
        assert!(script.contains("set \"CLI=D:\\Portable Apps\\Sims 4 Manager\\sims4cm.exe\""));
        assert!(script.contains("copy /y \"%SRC%\\ui.bin\" \"%UI%\""));
        assert!(script.contains("tasklist /FI \"PID eq %PID%\""));
        assert!(script.contains("start \"\" \"%UI%\""));
        assert!(script.contains("move /y"));
        assert!(script.contains("rollback"));
        assert!(!script.contains("Nico"));

        let unix = unix_update_script(
            Path::new("/opt/sims manager/MeinSimsTool"),
            Path::new("/tmp/update files"),
            4242,
        );
        assert!(unix.contains("cp -f '/tmp/update files'/ui.bin '/opt/sims manager/MeinSimsTool'"));
        assert!(unix.contains("'/opt/sims manager/sims4cm'"));
        assert!(unix.contains("'/opt/sims manager/MeinSimsTool' >/dev/null 2>&1 &"));
        assert_eq!(
            repo_base_from_url("https://github.com/Nick768/sims4-content-manager/releases/tag/v0.2.1"),
            Some("https://github.com/Nick768/sims4-content-manager".to_string())
        );
    }

    #[test]
    fn name_normalization_matches_pack() {
        assert_eq!(normalize_name("The Sims™ 4 Get to Work"), "gettowork");
        assert_eq!(normalize_name("Die Sims™ 4 Jahreszeiten"), "jahreszeiten");
        let catalog = vec![
            ("seasons".to_string(), "EP05".to_string()),
            ("starwarsjourneytobatuu".to_string(), "GP09".to_string()),
            ("lovestruck".to_string(), "EP16".to_string()),
            ("catsanddogs".to_string(), "EP04".to_string()),
        ];
        assert_eq!(
            match_pack_code("Die Sims™ 4 Jahreszeiten", "the-sims-4-seasons", &catalog).as_deref(),
            Some("EP05")
        );
        assert_eq!(
            match_pack_code(
                "Die Sims™ 4 Star Wars™: Reise nach Batuu-Gameplay-Pack",
                "the-sims-4-star-wars-journey-to-batuu-game-pack",
                &catalog
            )
            .as_deref(),
            Some("GP09")
        );
        assert_eq!(
            match_pack_code("Die Sims™ 4 Verliebt-Erweiterungspack", "the-sims-4-lovestruck-expansion-pack", &catalog).as_deref(),
            Some("EP16")
        );
        assert_eq!(
            match_pack_code("Die Sims™ 4 Hunde & Katzen", "the-sims-4-cats-and-dogs", &catalog).as_deref(),
            Some("EP04")
        );
        let cat2 = vec![("projectobsessions".into(), "EP18".into())];
        assert_eq!(
            match_pack_code("Die Sims™ 4 Vom Hobby zum Business", "the-sims-4-project-obsessions-ep18", &cat2).as_deref(),
            Some("EP18")
        );
        assert_eq!(pack_kind("ep"), "Erweiterungspack");
    }

    #[test]
    fn manifest_install_writes_files_and_backup() {
        let dir = std::env::temp_dir().join(format!("sims4cm-store-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let game = dir.join("game");
        let data = dir.join("data");
        let dest = pack_dir(&game, "EP99");
        fs::create_dir_all(&dest).unwrap();
        fs::write(dest.join("old.package"), b"old").unwrap();
        let src = dir.join("payload.package");
        fs::write(&src, b"newpackdata").unwrap();
        let manifest = serde_json::json!({
            "code": "EP99", "name": "Test", "files": [{
                "url": src.to_string_lossy(), "path": "Test.package", "sha256": sha256_hex(b"newpackdata")
            }]
        });
        fs::create_dir_all(data.join("packs")).unwrap();
        fs::write(data.join("packs").join("EP99.json"), manifest.to_string()).unwrap();
        let http = HttpClient::new(Endpoints::default());
        let rep = install_pack_from_manifest(&http, &data, &game, "EP99", None).unwrap();
        assert_eq!(rep.files, 1);
        assert!(rep.backup_zip.is_some());
        assert_eq!(fs::read(dest.join("Test.package")).unwrap(), b"newpackdata");
        let _ = fs::remove_dir_all(&dir);
    }
    #[test]
    fn import_pack_from_install_copies_delta_and_makes_backup() {
        let dir = std::env::temp_dir().join(format!("sims4cm-store-import-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let source = dir.join("source");
        let game = dir.join("game");
        let data = dir.join("data");
        fs::create_dir_all(source.join("Delta").join("EP99")).unwrap();
        fs::write(source.join("Delta").join("EP99").join("a.package"), b"new").unwrap();
        let dest = pack_dir(&game, "EP99");
        fs::create_dir_all(&dest).unwrap();
        fs::write(dest.join("old.package"), b"old").unwrap();
        let report = import_pack_from_install(&source, &data, &game, "EP99").unwrap();
        assert_eq!(report.files, 1);
        assert_eq!(report.bytes, 3);
        assert!(report.backup_zip.is_some());
        assert_eq!(fs::read(dest.join("a.package")).unwrap(), b"new");
        assert!(dest.join("old.package").exists());
        let all = import_all_packs_from_install(&source, &data, &game).unwrap();
        assert_eq!(all.len(), 1);
        assert_eq!(all[0].code, "EP99");
        let _ = fs::remove_dir_all(&dir);
    }

}
