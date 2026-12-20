//! Live-Canary: prüft die genutzten EA-Schnittstellen auf Vertrags-/Formatdrift.
//! Exit-Codes: 0 ok, 10 Drift (breaking), 11 Netzfehler, 12 Format/Invariante.

use crate::client::GalleryClient;
use crate::tray::{folder, uuid2guid};
use serde::{Deserialize, Serialize};
use sims4cm_core::http::HttpClient;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CanaryCheck {
    pub endpoint: String,
    /// "ok" | "drift" | "network" | "format"
    pub status: String,
    pub breaking: bool,
    pub http_status: Option<u16>,
    pub content_type: Option<String>,
    pub schema_path: Option<String>,
    pub expected: Option<String>,
    pub actual: Option<String>,
    pub snippet: Option<String>,
    pub elapsed_ms: u64,
    pub message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CanaryReport {
    pub timestamp: i64,
    pub locale: String,
    pub overall: String,
    pub exit_code: i32,
    pub checks: Vec<CanaryCheck>,
    pub summary: String,
}

impl CanaryReport {
    pub fn ok(&self) -> bool {
        self.exit_code == 0
    }

    pub fn drift_messages(&self) -> Vec<String> {
        self.checks
            .iter()
            .filter(|c| c.status == "drift")
            .map(|c| {
                format!(
                    "DRIFT [{}] {}: {} (Pfad {})",
                    if c.breaking { "breaking" } else { "info" },
                    c.endpoint,
                    c.message,
                    c.schema_path.clone().unwrap_or_else(|| "$".into())
                )
            })
            .collect()
    }
}

fn now_ts() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

fn check(
    endpoint: &str,
    start: Instant,
    status: &str,
    breaking: bool,
    message: String,
) -> CanaryCheck {
    CanaryCheck {
        endpoint: endpoint.to_string(),
        status: status.to_string(),
        breaking,
        http_status: None,
        content_type: None,
        schema_path: None,
        expected: None,
        actual: None,
        snippet: None,
        elapsed_ms: start.elapsed().as_millis() as u64,
        message,
    }
}

fn missing_fields(value: &serde_json::Value, path: &str, fields: &[&str]) -> Option<String> {
    let obj = value.as_object()?;
    for f in fields {
        if !obj.contains_key(*f) {
            return Some(format!("{path}.{f}"));
        }
    }
    None
}

/// Führt die Canary-Prüfungen aus (live). Ein Test-Slug wird aus der Suche gewählt,
/// damit der Canary nicht an einem gelöschten Galerie-Eintrag scheitert.
pub fn run_canary(http: &HttpClient, locale: &str) -> CanaryReport {
    let mut checks = Vec::new();
    let client = GalleryClient::new(http);

    // 1. Suche + Pflichtfelder
    let search_start = Instant::now();
    let search = client.search_filtered("christmas", locale, 0, 5, Some("downloads:desc"), &[]);
    let mut test_slug: Option<String> = None;
    match &search {
        Ok(res) => {
            let mut c = check(
                "list-items",
                search_start,
                "ok",
                false,
                format!("Suche liefert {} Einträge", res.items.len()),
            );
            if res.items.is_empty() {
                c.status = "drift".into();
                c.breaking = true;
                c.schema_path = Some("$.data.items".into());
                c.expected = Some("nicht leer für Testsuche 'christmas'".into());
                c.actual = Some("leer".into());
                c.message = "Testsuche liefert keine Einträge".into();
            } else {
                test_slug = Some(res.items[0].slug.clone());
                let first = &res.items[0];
                if first.slug.is_empty() || first.name.is_empty() || first.item_type.is_empty() {
                    c.status = "drift".into();
                    c.breaking = true;
                    c.schema_path = Some("$.data.items[0]".into());
                    c.expected = Some("slug,name,type nicht leer".into());
                    c.actual = Some("leeres Pflichtfeld".into());
                    c.message = "Pflichtfeld in Suchtreffer leer".into();
                }
            }
            checks.push(c);
        }
        Err(e) => {
            let mut c = check(
                "list-items",
                search_start,
                if e.code == "E-NET-001" || e.code == "E-NET-002" {
                    "network"
                } else {
                    "drift"
                },
                false,
                e.summary(),
            );
            c.http_status = e
                .context
                .get("http_status")
                .and_then(|v| v.as_u64())
                .map(|n| n as u16);
            c.content_type = e
                .context
                .get("content_type")
                .and_then(|v| v.as_str())
                .map(String::from);
            c.schema_path = e
                .context
                .get("schema_path")
                .and_then(|v| v.as_str())
                .map(String::from);
            c.snippet = e
                .context
                .get("response_snippet")
                .and_then(|v| v.as_str())
                .map(String::from);
            checks.push(c);
        }
    }

    // 2. Filter
    let filter_start = Instant::now();
    match client.filters(locale) {
        Ok(filters) => {
            let mut c = check(
                "filters",
                filter_start,
                "ok",
                false,
                format!(
                    "{} Kategorien, {} Sortierungen, {} Packs",
                    filters.categories.len(),
                    filters.sort_options.len(),
                    filters.packs.len()
                ),
            );
            if filters.packs.is_empty() {
                c.status = "drift".into();
                c.breaking = true;
                c.schema_path = Some("$.packs".into());
                c.expected = Some("nicht leere Pack-Liste".into());
                c.actual = Some("leer".into());
                c.message = "Pack-Filterliste ist leer".into();
            }
            checks.push(c);
        }
        Err(e) => checks.push(check("filters", filter_start, "drift", false, e.summary())),
    }

    // 3. Detail + 4. Legacy-Metadaten + 5. Payload + 6. Thumbnails
    if let Some(slug) = test_slug {
        let detail_start = Instant::now();
        match client.item_detail(&slug) {
            Ok(detail) => {
                let value = serde_json::to_value(&detail).unwrap_or_default();
                let missing = missing_fields(
                    &value,
                    "$",
                    &["slug", "name", "type", "requiredPacks", "images", "creator"],
                );
                let mut c = check(
                    "item-detail",
                    detail_start,
                    "ok",
                    false,
                    format!(
                        "{} – {} Bilder, {} benötigte Packs",
                        detail.slug,
                        detail.images.len(),
                        detail.required_packs.len()
                    ),
                );
                if let Some(p) = missing {
                    c.status = "drift".into();
                    c.breaking = true;
                    c.schema_path = Some(p);
                    c.expected = Some("Pflichtfeld vorhanden".into());
                    c.actual = Some("fehlt".into());
                    c.message = "Pflichtfeld im Detail fehlt".into();
                }
                checks.push(c);
            }
            Err(e) => checks.push(check(
                "item-detail",
                detail_start,
                "drift",
                false,
                e.summary(),
            )),
        }

        let legacy_start = Instant::now();
        match crate::fetch::legacy_metadata_or_fallback(&client, &slug) {
            Ok((value, used_fallback)) => {
                let missing =
                    missing_fields(&value, "$", &["remoteId", "type", "name", "metadata"]);
                let message = if used_fallback {
                    "Legacy-API nicht erreichbar; Tray-Metadaten über Drop-Detail-Fallback gebaut"
                } else {
                    "Alte Tray-Metadaten enthalten die Pflichtfelder"
                };
                let mut c = check("tray-item", legacy_start, "ok", false, message.into());
                if let Some(p) = missing {
                    c.status = "drift".into();
                    c.breaking = true;
                    c.schema_path = Some(p);
                    c.expected = Some("Pflichtfeld vorhanden".into());
                    c.actual = Some("fehlt".into());
                    c.message = "Pflichtfeld in Tray-Metadaten fehlt".into();
                } else if let Err(e) = crate::tray::prepare_tray(crate::schema::schema(), &value) {
                    c.status = "drift".into();
                    c.breaking = true;
                    c.schema_path = Some("$ (TrayMetadata)".into());
                    c.expected = Some("TrayMetadata lässt sich encodieren".into());
                    c.actual = Some(e.summary());
                    c.message = if used_fallback {
                        "Fallback-Tray-Metadaten lassen sich nicht encodieren".into()
                    } else {
                        "Tray-Metadaten lassen sich nicht encodieren".into()
                    };
                }
                checks.push(c);
            }
            Err(e) => checks.push(check(
                "tray-item",
                legacy_start,
                "drift",
                false,
                e.summary(),
            )),
        }

        if let Ok(guid) = uuid2guid(&slug) {
            let f = folder(&guid);
            // 5. Payload-CDN
            let payload_start = Instant::now();
            let url = http.endpoints.data_url(&f, &guid);
            match http.get_with_headers(&url, None, &[]) {
                Ok(resp) => {
                    let mut c = check(
                        "payload-cdn",
                        payload_start,
                        "ok",
                        false,
                        format!("200, {} Bytes", resp.body.len()),
                    );
                    c.http_status = Some(resp.status);
                    c.content_type = Some(resp.content_type.clone());
                    if resp.body.len() < 9 {
                        c.status = "format".into();
                        c.breaking = true;
                        c.schema_path = Some("$".into());
                        c.expected = Some(">= 8 Byte Header".into());
                        c.actual = Some(format!("{} Bytes", resp.body.len()));
                        c.message = "Payload zu kurz".into();
                    } else {
                        // Format: 4 Byte Präfix, u32 LE Länge ab Offset 4, Nutzdaten, ggf. Suffix.
                        let header_len = u32::from_le_bytes([
                            resp.body[4],
                            resp.body[5],
                            resp.body[6],
                            resp.body[7],
                        ]) as usize;
                        let body_len = resp.body.len() - 8;
                        if header_len == 0 || header_len > body_len {
                            c.status = "format".into();
                            c.breaking = true;
                            c.schema_path = Some("$".into());
                            c.expected = Some(format!("1 <= Länge <= Nutzlänge ({body_len})"));
                            c.actual = Some(format!("Header sagt {header_len}"));
                            c.message = "Payload-Header-Länge passt nicht".into();
                        }
                    }
                    checks.push(c);
                }
                Err(e) => checks.push(check(
                    "payload-cdn",
                    payload_start,
                    "network",
                    false,
                    e.summary(),
                )),
            }

            // 6. Thumbnail-CDN: das erste Bild aus den Detaildaten wäre besser, hier die
            // kanonische URL prüfen und nur bei 404/Format meckern.
            let image_start = Instant::now();
            let img_url = http.endpoints.image_url(1, &f, &guid, 0);
            match http.get_with_headers(&img_url, Some("image/jpeg"), &[]) {
                Ok(resp) => {
                    let is_jpeg = resp.body.starts_with(&[0xFF, 0xD8]);
                    let mut c = check(
                        "thumbnail-cdn",
                        image_start,
                        "ok",
                        false,
                        format!("200, {} Bytes, JPEG={is_jpeg}", resp.body.len()),
                    );
                    c.http_status = Some(resp.status);
                    c.content_type = Some(resp.content_type.clone());
                    if !is_jpeg {
                        c.status = "format".into();
                        c.breaking = false;
                        c.schema_path = Some("$".into());
                        c.expected = Some("JPEG-Magic FF D8".into());
                        c.actual = Some(format!(
                            "erste Bytes {:02X?}",
                            &resp.body[..resp.body.len().min(4)]
                        ));
                        c.message = "Thumbnail ist kein JPEG".into();
                    }
                    checks.push(c);
                }
                Err(e) => {
                    if e.code == "E-NET-002" {
                        let mut c =
                            check("thumbnail-cdn", image_start, "drift", false, e.summary());
                        c.http_status = e
                            .context
                            .get("http_status")
                            .and_then(|v| v.as_u64())
                            .map(|n| n as u16);
                        c.breaking = false;
                        checks.push(c);
                    } else {
                        checks.push(check(
                            "thumbnail-cdn",
                            image_start,
                            "network",
                            false,
                            e.summary(),
                        ));
                    }
                }
            }
        }
    }

    let mut exit_code = 0;
    if checks.iter().any(|c| c.status == "drift" && c.breaking) {
        exit_code = 10;
    } else if checks.iter().any(|c| c.status == "network") {
        exit_code = 11;
    } else if checks
        .iter()
        .any(|c| c.status == "format" || c.status == "drift")
    {
        exit_code = 12;
    }
    let overall = match exit_code {
        0 => "ok",
        10 => "drift",
        11 => "network",
        _ => "format",
    };
    let ok_count = checks.iter().filter(|c| c.status == "ok").count();
    let summary = format!(
        "Canary {}: {}/{} Prüfungen ok, Exit {}",
        overall,
        ok_count,
        checks.len(),
        exit_code
    );
    CanaryReport {
        timestamp: now_ts(),
        locale: locale.to_string(),
        overall: overall.to_string(),
        exit_code,
        checks,
        summary,
    }
}

/// Offline-Vertragsprüfung eines JSON-Fixtures gegen Pflichtfelder.
pub fn validate_contract(value: &serde_json::Value, required: &[&str]) -> Vec<String> {
    let mut out = Vec::new();
    if let serde_json::Value::Object(map) = value {
        for f in required {
            if !map.contains_key(*f) {
                out.push(f.to_string());
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_fields_reports_path() {
        let v = serde_json::json!({"slug": "x", "name": "y"});
        assert_eq!(
            missing_fields(&v, "$", &["slug", "name", "type"]),
            Some("$.type".into())
        );
        assert_eq!(missing_fields(&v, "$", &["slug", "name"]), None);
    }

    #[test]
    fn contract_validator_lists_missing() {
        let v = serde_json::json!({"slug": "x"});
        let missing = validate_contract(&v, &["slug", "type"]);
        assert_eq!(missing, vec!["type".to_string()]);
    }
}
