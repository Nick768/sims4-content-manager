//! Herunterladen eines Galerie-Objekts: TrayItem, Daten und Thumbnails.

use crate::client::GalleryClient;
use crate::protobuf;
use crate::schema::Schema;
use crate::tray::{
    self, generate_name, PreparedTray, EXCHANGE_BLUEPRINT, EXCHANGE_HOUSEHOLD, EXCHANGE_ROOM,
};
use image::imageops::FilterType;
use sims4cm_core::error::{snippet, AppError, ErrorCode};
use sims4cm_core::http::HttpClient;

pub const BIG_W: u32 = 591;
pub const BIG_H: u32 = 394;
pub const SMALL_W: u32 = 300;
pub const SMALL_H: u32 = 200;

#[derive(Debug, Clone)]
pub struct DownloadedFile {
    pub name: String,
    pub data: Vec<u8>,
}

#[derive(Debug, Clone)]
pub struct DownloadedItem {
    pub slug: String,
    pub title: String,
    pub author: String,
    pub item_type: u32,
    pub files: Vec<DownloadedFile>,
    pub missing_images: usize,
}

fn extensions(item_type: u32) -> (&'static str, &'static str, &'static str) {
    match item_type {
        EXCHANGE_HOUSEHOLD => ("householdbinary", "hhi", "sgi"),
        EXCHANGE_ROOM => ("room", "rmi", ""),
        EXCHANGE_BLUEPRINT | _ => ("blueprint", "bpi", "bpi"),
    }
}

/// Lädt die Legacy-Tray-Metadaten; fällt bei Fehlern auf die Drop-Detail-API
/// zurück und baut daraus ein minimales TrayMetadata. Gibt zurück, ob der
/// Fallback verwendet wurde.
pub fn legacy_metadata_or_fallback(
    client: &GalleryClient,
    slug: &str,
) -> Result<(serde_json::Value, bool), AppError> {
    match client.legacy_metadata(slug) {
        Ok(value) => Ok((value, false)),
        Err(legacy_err) => {
            // Die alte Tray-Metadaten-API ist bei EA zeitweise komplett
            // ausgefallen (HTTP 503). Die Drop-API-Detaildaten enthalten
            // genug Angaben, um ein minimales TrayMetadata zu bauen.
            let detail = client.item_detail(slug).map_err(|detail_err| {
                legacy_err
                    .with_context("fallback_error", detail_err.summary())
                    .with_context("slug", slug.to_string())
            })?;
            let detail_value = serde_json::to_value(&detail).map_err(|e| {
                AppError::new(
                    ErrorCode::LegacyMetadata,
                    "Die Galerie-Details konnten nicht gelesen werden",
                    "Versuche es mit einem anderen Objekt.",
                    format!("Detail-Serialisierung: {e}"),
                )
                .with_context("slug", slug.to_string())
            })?;
            Ok((tray::legacy_from_detail(&detail_value, slug), true))
        }
    }
}

/// Lädt ein komplettes Galerie-Objekt in den Speicher (ohne Schreiben).
pub fn download_item(
    http: &HttpClient,
    schema: &Schema,
    slug: &str,
) -> Result<DownloadedItem, AppError> {
    let slug = slug.trim();
    if slug.is_empty() {
        return Err(AppError::new(
            ErrorCode::GalleryItemMissing,
            "Kein Galerie-Objekt angegeben",
            "Gib einen Galerie-Link oder Slug an.",
            "leerer Slug",
        ));
    }
    let guid = tray::uuid2guid(slug).map_err(|e| {
        AppError::new(
            ErrorCode::TrayFormat,
            "Der Galerie-Link ist ungültig",
            "Prüfe den Link: Er sollte eine Galerie-ID (Slug) enthalten.",
            format!("Slug-Umwandlung: {e}"),
        )
        .with_context("slug", slug.to_string())
    })?;
    let folder = tray::folder(&guid);
    let client = GalleryClient::new(http);
    let (legacy, _used_fallback) = legacy_metadata_or_fallback(&client, slug)?;
    let prepared: PreparedTray = tray::prepare_tray(schema, &legacy)?;
    let (data_ext, img_extra_0, img_extra_1) = extensions(prepared.item_type);

    let mut files = Vec::new();
    files.push(DownloadedFile {
        name: generate_name(prepared.item_type, prepared.id, "trayitem"),
        data: prepared.tray_bytes.clone(),
    });

    // Datendatei
    let data_url = http.endpoints.data_url(&folder, &guid);
    let data_resp = http.get(&data_url).map_err(|e| {
        e.with_context("data_url", data_url.clone())
            .with_context("guid", guid.clone())
            .with_context("folder", folder.clone())
    })?;
    let data = if prepared.item_type == EXCHANGE_HOUSEHOLD {
        protobuf::remap_household_payload(schema, &data_resp.body, prepared.id)
            .unwrap_or_else(|_| data_resp.body.clone())
    } else {
        data_resp.body.clone()
    };
    if data.is_empty() {
        return Err(AppError::new(
            ErrorCode::TrayPayload,
            "Die Datendatei aus der Galerie war leer",
            "Versuche es nochmal oder wähle ein anderes Objekt.",
            "leere Datendatei",
        )
        .with_context("data_url", data_url.clone())
        .with_context("response_snippet", snippet(&data_resp.body)));
    }
    files.push(DownloadedFile {
        name: generate_name(0, prepared.id, data_ext),
        data,
    });

    // Bilder
    let mut imgs: Vec<Vec<u8>> = Vec::new();
    let mut missing = 0usize;
    for i in 0..=(prepared.additional) {
        let url = http
            .endpoints
            .image_url(prepared.item_type - 1, &folder, &guid, i);
        let resp = match http.get_with_accept(&url, Some("image/jpeg,image/*;q=0.8,*/*;q=0.5")) {
            Ok(r) => r,
            Err(_) => {
                missing += 1;
                continue;
            }
        };
        match make_thumbs(&resp.body, prepared.item_type, i) {
            Some((small, big)) => {
                if let Some(s) = small {
                    imgs.push(s);
                }
                imgs.push(big);
            }
            None => {
                missing += 1;
            }
        }
    }
    for (pos, data) in imgs.into_iter().enumerate() {
        let mut group: u32 = if pos == 0 { 2 } else { 3 };
        let extension = if pos < 2 { img_extra_0 } else { img_extra_1 };
        let mut new_id = prepared.id;
        if pos >= 2 {
            let j = pos - 1;
            group = group.wrapping_add((1u32 << (4 * prepared.item_type)).wrapping_mul(j as u32));
            if prepared.item_type == EXCHANGE_HOUSEHOLD {
                new_id = new_id.wrapping_add(j as u64);
            }
        }
        if !extension.is_empty() {
            files.push(DownloadedFile {
                name: generate_name(group, new_id, extension),
                data,
            });
        }
    }

    Ok(DownloadedItem {
        slug: slug.to_string(),
        title: prepared.title,
        author: prepared.author,
        item_type: prepared.item_type,
        files,
        missing_images: missing,
    })
}

/// Erzeugt (small, big)-JPEGs wie die ffmpeg-Referenz.
pub fn make_thumbs(buf: &[u8], item_type: u32, i: usize) -> Option<(Option<Vec<u8>>, Vec<u8>)> {
    let img = image::load_from_memory(buf).ok()?.to_rgb8();
    let (iw, ih) = (img.width() as i64, img.height() as i64);
    if iw <= 0 || ih <= 0 {
        return None;
    }
    let (width, height) =
        if item_type == EXCHANGE_BLUEPRINT || (item_type == EXCHANGE_HOUSEHOLD && i > 0) {
            (
                ((ih as f64) * BIG_W as f64 / BIG_H as f64).round() as i64,
                ih,
            )
        } else {
            (BIG_W as i64, BIG_H as i64)
        };
    let x = (((iw - width) as f64) / 2.0).round().max(0.0) as u32;
    let y = (((ih - height) as f64) / 2.0).round().max(0.0) as u32;
    if x as i64 >= iw || y as i64 >= ih {
        return None;
    }
    let cw = width.min(iw - x as i64).max(1) as u32;
    let ch = height.min(ih - y as i64).max(1) as u32;
    let cropped = image::imageops::crop_imm(&img, x, y, cw, ch).to_image();
    let big = image::imageops::resize(&cropped, BIG_W, BIG_H, FilterType::CatmullRom);
    let big_bytes = encode_jpeg(&big)?;
    let small = if i == 0 {
        let s = image::imageops::resize(&cropped, SMALL_W, SMALL_H, FilterType::CatmullRom);
        Some(encode_jpeg(&s)?)
    } else {
        None
    };
    Some((small, big_bytes))
}

fn encode_jpeg(img: &image::RgbImage) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    let mut enc = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 92);
    enc.encode_image(img).ok()?;
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use sims4cm_core::endpoints::Endpoints;
    use std::io::{Read, Write};
    use std::net::{SocketAddr, TcpListener};
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Mutex};
    use std::thread::JoinHandle;
    use std::time::Duration;

    const SLUG: &str = "TEd2YWs+R1WKGfwOMnnajA==";

    fn test_jpeg() -> Vec<u8> {
        let img = image::RgbImage::from_fn(64, 64, |x, y| {
            image::Rgb([(x % 256) as u8, (y % 256) as u8, 128])
        });
        let mut out = Vec::new();
        let mut enc = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 90);
        enc.encode_image(&img).unwrap();
        out
    }

    struct MockServer {
        addr: SocketAddr,
        requests: Arc<Mutex<Vec<String>>>,
        stop: Arc<AtomicBool>,
        handle: Option<JoinHandle<()>>,
    }

    impl MockServer {
        fn start(detail_ok: bool) -> Self {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let addr = listener.local_addr().unwrap();
            listener.set_nonblocking(true).unwrap();
            let requests = Arc::new(Mutex::new(Vec::new()));
            let stop = Arc::new(AtomicBool::new(false));
            let requests_thread = Arc::clone(&requests);
            let stop_thread = Arc::clone(&stop);
            let jpeg = test_jpeg();
            let detail = serde_json::json!({
                "data": {
                    "slug": SLUG,
                    "name": "Weihnachtshaus",
                    "type": "lot",
                    "creator": {"id": "1020188036695", "username": "Rosabella310"},
                    "downloadsCount": 1,
                    "favouritesCount": 2,
                    "images": ["a"],
                    "requiredPacks": [],
                    "typeDetails": {
                        "lotType": {"id": "28614"},
                        "sizeX": 50,
                        "sizeZ": 40,
                        "priceValue": 37434,
                        "bedroomsCount": 2,
                        "bathsCount": 1
                    }
                }
            })
            .to_string()
            .into_bytes();
            let handle = std::thread::spawn(move || {
                while !stop_thread.load(Ordering::Relaxed) {
                    let (mut stream, _) = match listener.accept() {
                        Ok(v) => v,
                        Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                            std::thread::sleep(Duration::from_millis(5));
                            continue;
                        }
                        Err(_) => break,
                    };
                    let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
                    let mut buf = [0u8; 4096];
                    let n = stream.read(&mut buf).unwrap_or(0);
                    let request = String::from_utf8_lossy(&buf[..n]);
                    let line = request.lines().next().unwrap_or("").to_string();
                    let path = line.split_whitespace().nth(1).unwrap_or("/").to_string();
                    requests_thread.lock().unwrap().push(path.clone());
                    let (status, content_type, body): (u16, &str, Vec<u8>) =
                        if path.starts_with("/legacy/") {
                            (503, "text/plain", b"service unavailable".to_vec())
                        } else if path.starts_with("/detail/") {
                            if detail_ok {
                                (200, "application/json", detail.clone())
                            } else {
                                (503, "text/plain", b"detail unavailable".to_vec())
                            }
                        } else if path.starts_with("/data/") {
                            (200, "application/octet-stream", b"DATA".to_vec())
                        } else if path.starts_with("/img/") {
                            (200, "image/jpeg", jpeg.clone())
                        } else {
                            (404, "text/plain", b"not found".to_vec())
                        };
                    let reason = match status {
                        200 => "OK",
                        404 => "Not Found",
                        _ => "Service Unavailable",
                    };
                    let head = format!(
                        "HTTP/1.1 {status} {reason}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        body.len()
                    );
                    let _ = stream.write_all(head.as_bytes());
                    let _ = stream.write_all(&body);
                    let _ = stream.flush();
                }
            });
            Self {
                addr,
                requests,
                stop,
                handle: Some(handle),
            }
        }

        fn endpoints(&self) -> Endpoints {
            let base = format!("http://{}", self.addr);
            Endpoints {
                list_url: format!("{base}/list"),
                filters_url: format!("{base}/filters"),
                item_url: format!("{base}/detail/{{SLUG}}"),
                tray_item_url: format!("{base}/legacy/{{UUID}}"),
                data_item_url: format!("{base}/data/{{FOLDER}}/{{GUID}}.dat"),
                image_url: format!("{base}/img/{{TYPE}}/{{FOLDER}}/{{GUID}}/{{INDEX}}.jpg"),
                update_url: format!("{base}/update"),
                ..Endpoints::default()
            }
        }
    }

    impl Drop for MockServer {
        fn drop(&mut self) {
            self.stop.store(true, Ordering::Relaxed);
            if let Some(h) = self.handle.take() {
                let _ = h.join();
            }
        }
    }

    #[test]
    fn legacy_503_falls_back_to_detail_and_downloads_files() {
        let server = MockServer::start(true);
        let http = HttpClient::new(server.endpoints()).with_retries(0);
        let item = download_item(&http, crate::schema::schema(), SLUG).expect("fallback download");
        assert_eq!(item.slug, SLUG);
        assert_eq!(item.title, "Weihnachtshaus");
        assert_eq!(item.author, "Rosabella310");
        assert_eq!(item.item_type, EXCHANGE_BLUEPRINT);
        assert_eq!(item.missing_images, 0);
        assert_eq!(item.files.len(), 4, "trayitem + data + 2 thumbnails");
        assert!(item.files[0].name.ends_with(".trayitem"));
        assert!(item.files[1].name.ends_with(".blueprint"));
        assert_eq!(item.files[1].data, b"DATA");
        for f in &item.files[2..] {
            assert!(f.name.ends_with(".bpi"));
            assert!(f.data.starts_with(&[0xFF, 0xD8]));
        }
        let requests = server.requests.lock().unwrap().clone();
        assert_eq!(
            requests.iter().filter(|p| p.starts_with("/legacy/")).count(),
            1
        );
        assert_eq!(
            requests.iter().filter(|p| p.starts_with("/detail/")).count(),
            1
        );
        assert_eq!(
            requests.iter().filter(|p| p.starts_with("/data/")).count(),
            1
        );
        assert_eq!(
            requests.iter().filter(|p| p.starts_with("/img/")).count(),
            1
        );
    }

    #[test]
    fn legacy_and_detail_failure_reports_both_causes() {
        let server = MockServer::start(false);
        let http = HttpClient::new(server.endpoints()).with_retries(0);
        let err = download_item(&http, crate::schema::schema(), SLUG).unwrap_err();
        assert_eq!(err.code, "E-NET-002");
        assert!(
            err.context.get("fallback_error").is_some(),
            "Fallback-Ursache fehlt: {err:?}"
        );
        assert_eq!(
            err.context.get("slug").and_then(|v| v.as_str()),
            Some(SLUG)
        );
    }

    #[test]
    fn thumbs_from_generated_jpeg() {
        let img = image::RgbImage::from_fn(800, 600, |x, y| {
            image::Rgb([(x % 256) as u8, (y % 256) as u8, 128])
        });
        let mut buf = Vec::new();
        let mut enc = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut buf, 90);
        enc.encode_image(&img).unwrap();
        let (small, big) = make_thumbs(&buf, EXCHANGE_BLUEPRINT, 0).unwrap();
        assert!(small.is_some());
        let big_img = image::load_from_memory(&big).unwrap();
        assert_eq!((big_img.width(), big_img.height()), (BIG_W, BIG_H));
        let small_img = image::load_from_memory(&small.unwrap()).unwrap();
        assert_eq!((small_img.width(), small_img.height()), (SMALL_W, SMALL_H));
    }
}
