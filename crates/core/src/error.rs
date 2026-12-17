use serde::Serialize;
use std::fmt;
use std::time::{SystemTime, UNIX_EPOCH};

/// Stabile Fehlercode-Präfixe. Jeder Fehler hat genau einen Code.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ErrorCode {
    NetTransport,
    NetStatus,
    NetJson,
    GallerySchema,
    GalleryItemMissing,
    LegacyMetadata,
    TrayFormat,
    TrayPayload,
    FsTray,
    Store,
    Pack,
    Internal,
    Update,
}

impl ErrorCode {
    pub fn as_str(self) -> &'static str {
        match self {
            ErrorCode::NetTransport => "E-NET-001",
            ErrorCode::NetStatus => "E-NET-002",
            ErrorCode::NetJson => "E-NET-003",
            ErrorCode::GallerySchema => "E-GAL-001",
            ErrorCode::GalleryItemMissing => "E-GAL-002",
            ErrorCode::LegacyMetadata => "E-GAL-003",
            ErrorCode::TrayFormat => "E-TRAY-001",
            ErrorCode::TrayPayload => "E-TRAY-002",
            ErrorCode::FsTray => "E-FS-001",
            ErrorCode::Store => "E-STORE-001",
            ErrorCode::Pack => "E-PACK-001",
            ErrorCode::Internal => "E-INT-001",
            ErrorCode::Update => "E-UPD-001",
        }
    }
}

/// Typisierter Fehler mit Oma-Text, technischem Kontext und Report-ID.
#[derive(Debug, Clone, Serialize)]
pub struct AppError {
    pub code: String,
    pub title: String,
    pub user_action: String,
    pub detail: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hint: Option<String>,
    pub retryable: bool,
    pub context: serde_json::Value,
    pub report_id: String,
}

fn rand_hex4() -> String {
    let mut b = [0u8; 2];
    let _ = getrandom::getrandom(&mut b);
    format!("{:02x}{:02x}", b[0], b[1])
}

pub fn report_id() -> String {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    format!("{}-{}", secs, rand_hex4())
}

impl AppError {
    pub fn new(
        code: ErrorCode,
        title: impl Into<String>,
        user_action: impl Into<String>,
        detail: impl Into<String>,
    ) -> Self {
        Self {
            code: code.as_str().to_string(),
            title: title.into(),
            user_action: user_action.into(),
            detail: detail.into(),
            hint: None,
            retryable: false,
            context: serde_json::Value::Object(Default::default()),
            report_id: report_id(),
        }
    }

    pub fn with_context(mut self, key: &str, value: impl Into<serde_json::Value>) -> Self {
        if let serde_json::Value::Object(ref mut m) = self.context {
            m.insert(key.to_string(), value.into());
        }
        self
    }

    pub fn with_hint(mut self, hint: impl Into<String>) -> Self {
        self.hint = Some(hint.into());
        self
    }

    pub fn retryable(mut self, v: bool) -> Self {
        self.retryable = v;
        self
    }

    /// Kurzer Kontext für Log/Debug.
    pub fn summary(&self) -> String {
        format!(
            "[{}] {} – {} (report {})",
            self.code, self.title, self.detail, self.report_id
        )
    }

    /// Vollständiger, kopierbarer Bericht für Bugreports / Diagnose-UI.
    pub fn report_text(&self) -> String {
        let mut s = String::new();
        s.push_str(&format!("Fehlerbericht {}\n", self.report_id));
        s.push_str(&format!("Code: {}\n", self.code));
        s.push_str(&format!("Titel: {}\n", self.title));
        s.push_str(&format!("Was tun: {}\n", self.user_action));
        s.push_str(&format!("Details: {}\n", self.detail));
        if let Some(h) = &self.hint {
            s.push_str(&format!("Hinweis: {}\n", h));
        }
        s.push_str(&format!("Wiederholbar: {}\n", self.retryable));
        if let Ok(ctx) = serde_json::to_string_pretty(&self.context) {
            s.push_str("Kontext:\n");
            s.push_str(&ctx);
            s.push('\n');
        }
        s
    }
}

impl fmt::Display for AppError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "[{}] {} – {} (report {})",
            self.code, self.title, self.detail, self.report_id
        )
    }
}

impl std::error::Error for AppError {}

/// Hilfsfunktion für Drift-Meldungen: Feld fehlt/falscher Typ an JSON-Pfad.
pub fn schema_drift(
    endpoint: &str,
    schema_path: &str,
    expected: &str,
    actual: &str,
    status: u16,
    content_type: &str,
    snippet: &str,
    breaking: bool,
) -> AppError {
    let title = if breaking {
        "Die Galerie antwortet anders als erwartet"
    } else {
        "Die Galerie hat neue Felder"
    };
    let e = AppError::new(
        ErrorCode::GallerySchema,
        title,
        "Bitte aktualisiere das Programm oder versuche es später nochmal.",
        format!(
            "EA-API-Drift{}: erwartet {expected} an {schema_path}, gefunden {actual}",
            if breaking { " [breaking]" } else { " [info]" }
        ),
    )
    .with_context("endpoint", endpoint)
    .with_context("schema_path", schema_path)
    .with_context("expected", expected)
    .with_context("actual", actual)
    .with_context("http_status", status)
    .with_context("content_type", content_type)
    .with_context("response_snippet", snippet)
    .with_context("drift", if breaking { "breaking" } else { "info" })
    .retryable(false)
    .with_hint(
        "Endpunkt-Konfiguration data/endpoints.json prüfen oder neues Release installieren.",
    );
    e
}

pub fn snippet(bytes: &[u8]) -> String {
    let max = 400;
    let s = String::from_utf8_lossy(&bytes[..bytes.len().min(max)]);
    if bytes.len() > max {
        format!("{s}… ({} Bytes)", bytes.len())
    } else {
        s.into_owned()
    }
}
