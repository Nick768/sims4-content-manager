//! EA Gallery API client: search, item details and legacy tray metadata.

use crate::models::{GalleryFilters, GalleryItemDetail, GallerySummary, SearchResult};
use sims4cm_core::endpoints::Endpoints;
use sims4cm_core::error::{schema_drift, snippet, AppError, ErrorCode};
use sims4cm_core::http::{HttpClient, HttpResponse};

pub struct GalleryClient<'a> {
    http: &'a HttpClient,
}

impl<'a> GalleryClient<'a> {
    pub fn new(http: &'a HttpClient) -> Self {
        Self { http }
    }

    pub fn endpoints(&self) -> &Endpoints {
        &self.http.endpoints
    }

    pub fn search(
        &self,
        query: &str,
        locale: &str,
        page: Option<u32>,
    ) -> Result<SearchResult, AppError> {
        let mut url = format!(
            "{}?locale={}&search={}",
            self.endpoints().list_url,
            encode_query(locale),
            encode_query(query.trim())
        );
        if let Some(p) = page {
            url.push_str(&format!("&page={p}"));
        }
        let resp = self.http.get_with_headers(
            &url,
            Some("application/json"),
            &[
                ("Origin", "https://www.ea.com"),
                ("Accept-Language", "de-DE,de;q=0.9,en;q=0.8"),
            ],
        )?;
        let value = self.parse_json(&url, &resp)?;
        let data = value.get("data").ok_or_else(|| {
            schema_drift(
                &url,
                "$.data",
                "object",
                "missing",
                resp.status,
                &resp.content_type,
                &snippet(&resp.body),
                true,
            )
        })?;
        let mut items = Vec::new();
        if let Some(arr) = data.get("items").and_then(|v| v.as_array()) {
            for item in arr {
                match serde_json::from_value::<GallerySummary>(item.clone()) {
                    Ok(summary) if !summary.slug.is_empty() => items.push(summary),
                    _ => {
                        return Err(schema_drift(
                            &url,
                            "$.data.items[]",
                            "item with slug/name/type",
                            &snippet(item.to_string().as_bytes()),
                            resp.status,
                            &resp.content_type,
                            &snippet(&resp.body),
                            true,
                        ));
                    }
                }
            }
        } else if data.get("items").is_some() {
            return Err(schema_drift(
                &url,
                "$.data.items",
                "array",
                &snippet(data.get("items").unwrap().to_string().as_bytes()),
                resp.status,
                &resp.content_type,
                &snippet(&resp.body),
                true,
            ));
        }
        Ok(SearchResult {
            items,
            has_next: data
                .get("hasNext")
                .and_then(|v| v.as_bool())
                .unwrap_or(false),
        })
    }

    /// Suche mit Offset/Limit (die API unterstützt offset & limit; page wird ignoriert).
    pub fn search_page(
        &self,
        query: &str,
        locale: &str,
        offset: usize,
        limit: usize,
    ) -> Result<SearchResult, AppError> {
        self.search_filtered(query, locale, offset, limit, None, &[])
    }

    /// Suche mit Offset/Limit, Sortierung und Pack-Filter (EA Query-Parameter
    /// `orderBy=favorites:desc|downloads:desc|date:desc`, `packs=CODE`).
    pub fn search_filtered(
        &self,
        query: &str,
        locale: &str,
        offset: usize,
        limit: usize,
        order_by: Option<&str>,
        packs: &[String],
    ) -> Result<SearchResult, AppError> {
        let mut url = format!(
            "{}?locale={}&offset={}&limit={}",
            self.endpoints().list_url,
            encode_query(locale),
            offset,
            limit.clamp(1, 50)
        );
        if !query.trim().is_empty() {
            url.push_str("&search=");
            url.push_str(&encode_query(query.trim()));
        }
        if let Some(order) = order_by.filter(|s| !s.trim().is_empty()) {
            url.push_str("&orderBy=");
            url.push_str(&encode_query(order.trim()));
        }
        for pack in packs.iter().filter(|p| !p.trim().is_empty()) {
            url.push_str("&packs=");
            url.push_str(&encode_query(pack.trim()));
        }
        let resp = self.http.get_with_headers(
            &url,
            Some("application/json"),
            &[
                ("Origin", "https://www.ea.com"),
                ("Accept-Language", "de-DE,de;q=0.9,en;q=0.8"),
            ],
        )?;
        let value = self.parse_json(&url, &resp)?;
        let data = value.get("data").ok_or_else(|| {
            schema_drift(
                &url,
                "$.data",
                "object",
                "missing",
                resp.status,
                &resp.content_type,
                &snippet(&resp.body),
                true,
            )
        })?;
        let mut items = Vec::new();
        if let Some(arr) = data.get("items").and_then(|v| v.as_array()) {
            for item in arr {
                match serde_json::from_value::<GallerySummary>(item.clone()) {
                    Ok(summary) if !summary.slug.is_empty() => items.push(summary),
                    _ => {
                        return Err(schema_drift(
                            &url,
                            "$.data.items[]",
                            "item with slug/name/type",
                            &snippet(item.to_string().as_bytes()),
                            resp.status,
                            &resp.content_type,
                            &snippet(&resp.body),
                            true,
                        ));
                    }
                }
            }
        } else if data.get("items").is_some() {
            return Err(schema_drift(
                &url,
                "$.data.items",
                "array",
                &snippet(data.get("items").unwrap().to_string().as_bytes()),
                resp.status,
                &resp.content_type,
                &snippet(&resp.body),
                true,
            ));
        }
        Ok(SearchResult {
            items,
            has_next: data
                .get("hasNext")
                .and_then(|v| v.as_bool())
                .unwrap_or(false),
        })
    }

    /// Filterdaten (Kategorien, Sortierungen, Packs) für die UI.
    pub fn filters(&self, locale: &str) -> Result<GalleryFilters, AppError> {
        let url = format!(
            "{}?locale={}",
            self.endpoints().filters_url,
            encode_query(locale)
        );
        let resp = self.http.get_with_headers(
            &url,
            Some("application/json"),
            &[
                ("Origin", "https://www.ea.com"),
                ("Accept-Language", "de-DE,de;q=0.9,en;q=0.8"),
            ],
        )?;
        let value = self.parse_json(&url, &resp)?;
        let data = value.get("data").ok_or_else(|| {
            schema_drift(
                &url,
                "$.data",
                "object",
                "missing",
                resp.status,
                &resp.content_type,
                &snippet(&resp.body),
                true,
            )
        })?;
        serde_json::from_value::<GalleryFilters>(data.clone()).map_err(|e| {
            schema_drift(
                &url,
                "$.data",
                "GalleryFilters",
                &e.to_string(),
                resp.status,
                &resp.content_type,
                &snippet(&resp.body),
                true,
            )
        })
    }

    pub fn item_detail(&self, slug: &str) -> Result<GalleryItemDetail, AppError> {
        let url = self
            .endpoints()
            .item_url
            .replace("{SLUG}", &encode_query(slug));
        let resp = self.http.get_with_headers(
            &url,
            Some("application/json"),
            &[
                ("Origin", "https://www.ea.com"),
                ("Accept-Language", "de-DE,de;q=0.9,en;q=0.8"),
            ],
        )?;
        let value = self.parse_json(&url, &resp)?;
        let data = value.get("data").ok_or_else(|| {
            schema_drift(
                &url,
                "$.data",
                "object",
                "missing",
                resp.status,
                &resp.content_type,
                &snippet(&resp.body),
                true,
            )
        })?;
        let detail: GalleryItemDetail = serde_json::from_value(data.clone()).map_err(|e| {
            schema_drift(
                &url,
                "$.data",
                "GalleryItemDetail",
                &e.to_string(),
                resp.status,
                &resp.content_type,
                &snippet(&resp.body),
                true,
            )
        })?;
        if detail.slug.is_empty() && detail.name.is_empty() {
            return Err(schema_drift(
                &url,
                "$.data.slug",
                "non-empty slug",
                "empty",
                resp.status,
                &resp.content_type,
                &snippet(&resp.body),
                true,
            ));
        }
        Ok(detail)
    }

    /// Lädt die Legacy-Tray-Metadaten (das JSON, das die Galerie-API liefert).
    pub fn legacy_metadata(&self, slug: &str) -> Result<serde_json::Value, AppError> {
        let url = self
            .endpoints()
            .tray_item_url
            .replace("{UUID}", &encode_query(slug));
        let resp = self.http.get_with_headers(
            &url,
            Some("application/json"),
            &[("Accept-Language", "en-US,en;q=0.9")],
        )?;
        let value = self.parse_json(&url, &resp)?;
        let obj = value.as_object().ok_or_else(|| {
            schema_drift(
                &url,
                "$",
                "object",
                &snippet(&resp.body),
                resp.status,
                &resp.content_type,
                &snippet(&resp.body),
                true,
            )
        })?;
        if obj.get("error").is_some() || obj.get("name").is_none() {
            return Err(AppError::new(
                ErrorCode::LegacyMetadata,
                "Das Objekt ist in der Galerie versteckt oder wurde entfernt",
                "Die Detailseite ist eventuell noch erreichbar, aber die Legacy-Metadaten fehlen. Versuche ein anderes Objekt.",
                format!("Legacy-Antwort ohne nutzdaten: {}", snippet(&resp.body)),
            )
            .with_context("url", url)
            .with_context("response_snippet", snippet(&resp.body)));
        }
        Ok(value)
    }

    fn parse_json(
        &self,
        url: &str,
        resp: &HttpResponse,
    ) -> Result<serde_json::Value, AppError> {
        match serde_json::from_slice::<serde_json::Value>(&resp.body) {
            Ok(v) => Ok(v),
            Err(e) => Err(AppError::new(
                ErrorCode::GallerySchema,
                "Die Galerie hat unerwartet geantwortet",
                "Versuche es später nochmal oder aktualisiere das Programm.",
                format!("JSON-Fehler: {e}"),
            )
            .with_context("url", url)
            .with_context("http_status", resp.status)
            .with_context("content_type", resp.content_type.clone())
            .with_context("response_snippet", snippet(&resp.body))),
        }
    }
}

/// Percent-encoding für Query- und Pfadsegmente (wie encodeURIComponent).
pub fn encode_query(s: &str) -> String {
    let mut out = String::with_capacity(s.len() * 3);
    for b in s.as_bytes() {
        let c = *b as char;
        if c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | '!' | '~' | '*' | '\'' | '(' | ')') {
            out.push(c);
        } else {
            out.push_str(&format!("%{:02X}", b));
        }
    }
    out
}
