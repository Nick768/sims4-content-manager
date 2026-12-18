//! HTTP layer with uniform error mapping, retries and diagnostics context.

use crate::endpoints::Endpoints;
use crate::error::{schema_drift, snippet, AppError, ErrorCode};
use std::io::Read;
use std::time::Duration;

#[derive(Debug, Clone)]
pub struct HttpResponse {
    pub status: u16,
    pub content_type: String,
    pub body: Vec<u8>,
    pub url: String,
}

pub struct HttpClient {
    pub endpoints: Endpoints,
    agent: ureq::Agent,
    retries: u32,
    max_body: usize,
}

impl HttpClient {
    pub fn new(endpoints: Endpoints) -> Self {
        let agent = ureq::AgentBuilder::new()
            .timeout_connect(Duration::from_secs(10))
            .timeout_read(Duration::from_secs(30))
            .timeout_write(Duration::from_secs(30))
            .user_agent(&endpoints.user_agent)
            .redirects(5)
            .build();
        HttpClient {
            endpoints,
            agent,
            retries: 3,
            max_body: 256 * 1024 * 1024,
        }
    }

    pub fn with_retries(mut self, retries: u32) -> Self {
        self.retries = retries;
        self
    }

    pub fn with_max_body(mut self, bytes: usize) -> Self {
        self.max_body = bytes;
        self
    }

    fn get_once(
        &self,
        url: &str,
        accept: Option<&str>,
        headers: &[(&str, &str)],
    ) -> Result<HttpResponse, AppError> {
        let mut req = self.agent.get(url).set("Referer", &self.endpoints.referer);
        if let Some(a) = accept {
            req = req.set("Accept", a);
        }
        for (k, v) in headers {
            req = req.set(k, v);
        }
        let result = req.call();
        let resp = match result {
            Ok(r) => r,
            Err(ureq::Error::Status(code, r)) => {
                let status = code;
                let ct = r.content_type().to_string();
                let mut body = Vec::new();
                let _ = r.into_reader().take(64 * 1024).read_to_end(&mut body);
                let snip = snippet(&body);
                let mut e = if status == 404 {
                    AppError::new(
                        ErrorCode::GalleryItemMissing,
                        "Das Objekt wurde bei EA nicht gefunden",
                        "Prüfe den Link bzw. versuche es später nochmal.",
                        format!("HTTP 404 für {url}"),
                    )
                    .retryable(false)
                } else {
                    AppError::new(
                        ErrorCode::NetStatus,
                        "Die Galerie hat mit einem Fehler geantwortet",
                        "Versuche es in ein paar Minuten nochmal.",
                        format!("HTTP {status} für {url}"),
                    )
                    .retryable(status == 429 || status >= 500)
                };
                e = e
                    .with_context("url", url)
                    .with_context("http_status", status)
                    .with_context("content_type", ct)
                    .with_context("response_snippet", snip);
                return Err(e);
            }
            Err(ureq::Error::Transport(t)) => {
                return Err(AppError::new(
                    ErrorCode::NetTransport,
                    "Keine Verbindung zu EA",
                    "Prüfe deine Internetverbindung und versuche es nochmal.",
                    format!("Transportfehler für {url}: {t}"),
                )
                .with_context("url", url)
                .with_context("transport", t.to_string())
                .retryable(true));
            }
        };
        let status = resp.status();
        let ct = resp.content_type().to_string();
        let final_url = resp.get_url().to_string();
        let mut body = Vec::new();
        resp.into_reader()
            .take(self.max_body as u64 + 1)
            .read_to_end(&mut body)
            .map_err(|e| {
                AppError::new(
                    ErrorCode::NetTransport,
                    "Die Antwort von EA wurde abgebrochen",
                    "Versuche es nochmal.",
                    format!("Lesefehler für {url}: {e}"),
                )
                .with_context("url", url)
                .retryable(true)
            })?;
        if body.len() > self.max_body {
            return Err(AppError::new(
                ErrorCode::NetStatus,
                "Die Antwort von EA ist unerwartet groß",
                "Versuche es später nochmal oder aktualisiere das Programm.",
                format!("Antwort größer als {} Bytes für {url}", self.max_body),
            )
            .with_context("url", url));
        }
        Ok(HttpResponse {
            status,
            content_type: ct,
            body,
            url: final_url,
        })
    }

    pub fn get(&self, url: &str) -> Result<HttpResponse, AppError> {
        self.get_with_accept(url, None)
    }

    pub fn get_with_accept(
        &self,
        url: &str,
        accept: Option<&str>,
    ) -> Result<HttpResponse, AppError> {
        self.get_with_headers(url, accept, &[])
    }

    pub fn get_with_headers(
        &self,
        url: &str,
        accept: Option<&str>,
        headers: &[(&str, &str)],
    ) -> Result<HttpResponse, AppError> {
        let mut attempt = 0u32;
        loop {
            match self.get_once(url, accept, headers) {
                Ok(r) => return Ok(r),
                Err(e) => {
                    if attempt >= self.retries || !e.retryable {
                        return Err(e);
                    }
                    let backoff = 300u64 * (1u64 << attempt.min(4));
                    std::thread::sleep(Duration::from_millis(backoff));
                    attempt += 1;
                }
            }
        }
    }

    pub fn get_json(&self, url: &str) -> Result<serde_json::Value, AppError> {
        let resp = self.get_with_accept(url, Some("application/json"))?;
        self.parse_json(url, &resp)
    }

    pub fn parse_json(
        &self,
        url: &str,
        resp: &HttpResponse,
    ) -> Result<serde_json::Value, AppError> {
        match serde_json::from_slice::<serde_json::Value>(&resp.body) {
            Ok(v) => Ok(v),
            Err(e) => Err(AppError::new(
                ErrorCode::NetJson,
                "Die Antwort von EA war kein gültiges JSON",
                "Versuche es nochmal; bleibt es dabei, aktualisiere das Programm.",
                format!("JSON-Fehler für {url}: {e}"),
            )
            .with_context("url", url)
            .with_context("http_status", resp.status)
            .with_context("content_type", resp.content_type.clone())
            .with_context("response_snippet", snippet(&resp.body))),
        }
    }

    /// Helper used by schema validators.
    pub fn drift(
        &self,
        url: &str,
        resp: &HttpResponse,
        schema_path: &str,
        expected: &str,
        actual: &str,
        breaking: bool,
    ) -> AppError {
        schema_drift(
            url,
            schema_path,
            expected,
            actual,
            resp.status,
            &resp.content_type,
            &snippet(&resp.body),
            breaking,
        )
    }
}
