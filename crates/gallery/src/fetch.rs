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
    let legacy = match client.legacy_metadata(slug) {
        Ok(value) => value,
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
            tray::legacy_from_detail(&detail_value, slug)
        }
    };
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
