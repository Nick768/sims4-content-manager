//! Tray-Dateien einlesen, gruppieren, validieren.

use serde::{Deserialize, Serialize};
use sims4cm_gallery::protobuf::{decode_message, DynMsg, DynVal};
use sims4cm_gallery::schema;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TrayFile {
    pub name: String,
    pub extension: String,
    pub size: u64,
    pub group: u32,
    pub item_id: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ScannedItem {
    pub key: String,
    pub item_id: String,
    pub item_type: String,
    pub item_type_code: u32,
    pub name: String,
    pub creator: String,
    pub description: String,
    pub remote_id: Option<String>,
    pub files: Vec<TrayFile>,
    pub size_bytes: u64,
    pub modified_at: i64,
    pub thumbnail_file: Option<String>,
    pub has_trayitem: bool,
    pub orphan: bool,
}

/// Parse a tray file name `0xGGGGGGGG!0xID.ext` (also tolerates lowercase/anhaengende Copies).
pub fn parse_file_name(name: &str) -> Option<(u32, u64, String, String)> {
    let (base, ext) = name.rsplit_once('.')?;
    let (g, id) = base.split_once('!')?;
    let g = g.trim_start_matches("0x").trim_start_matches("0X");
    let id = id.trim_start_matches("0x").trim_start_matches("0X");
    let group = u32::from_str_radix(g, 16).ok()?;
    let item_id_num = u64::from_str_radix(id, 16).ok()?;
    Some((
        group,
        item_id_num,
        format!("0x{:016x}", item_id_num),
        ext.to_ascii_lowercase(),
    ))
}

fn dyn_str(m: &DynMsg, name: &str) -> Option<String> {
    m.fields.get(name)?.iter().find_map(|v| match v {
        DynVal::Str(s) => Some(s.clone()),
        _ => None,
    })
}

fn dyn_u64(m: &DynMsg, name: &str) -> Option<u64> {
    m.fields.get(name)?.iter().find_map(|v| v.as_u64())
}

fn guid_from_bytes(b: &[u8]) -> Option<String> {
    if b.len() != 16 {
        return None;
    }
    let h = hex::encode_upper(b);
    Some(format!(
        "{}-{}-{}-{}-{}",
        &h[0..8],
        &h[8..12],
        &h[12..16],
        &h[16..20],
        &h[20..32]
    ))
}

pub fn type_name(code: u64) -> String {
    match code {
        1 => "household",
        2 => "lot",
        3 => "room",
        _ => "object",
    }
    .into()
}

/// Reads `.trayitem`: 8 byte prefix (4 zero + u32 LE length) + protobuf TrayMetadata.
pub fn parse_trayitem(
    bytes: &[u8],
) -> Result<(String, String, String, u32, Option<String>), String> {
    if bytes.len() < 8 {
        return Err("TrayItem ist zu kurz (< 8 Byte)".into());
    }
    let len = u32::from_le_bytes(bytes[4..8].try_into().unwrap()) as usize;
    if len == 0 || bytes.len() < 8 + len {
        return Err(format!(
            "TrayItem-Laenge passt nicht: Header sagt {}, Datei hat {}",
            len,
            bytes.len().saturating_sub(8)
        ));
    }
    let schema = schema::schema();
    let msg = decode_message(schema, "EA.Sims4.Network.TrayMetadata", &bytes[8..8 + len])
        .map_err(|e| format!("TrayItem-Protobuf unlesbar: {e}"))?;
    let item_type = dyn_u64(&msg, "type").unwrap_or(2) as u32;
    let name = dyn_str(&msg, "name").unwrap_or_else(|| "Unbenannt".into());
    let creator = dyn_str(&msg, "creator_name").unwrap_or_default();
    let description = dyn_str(&msg, "description").unwrap_or_default();
    let remote = msg.fields.get("remote_id").and_then(|v| {
        v.iter().find_map(|x| match x {
            DynVal::Bytes(b) => guid_from_bytes(b),
            _ => None,
        })
    });
    Ok((
        type_name(item_type as u64),
        name,
        creator,
        item_type,
        remote,
    ))
}

/// Scan the Tray directory and group files by the `0x...!0xID` item id.
pub fn scan_dir(dir: &Path) -> std::io::Result<Vec<ScannedItem>> {
    let mut groups: BTreeMap<String, Vec<(TrayFile, PathBuf)>> = BTreeMap::new();
    if !dir.exists() {
        return Ok(Vec::new());
    }
    for entry in std::fs::read_dir(dir)? {
        let entry = match entry {
            Ok(e) => e,
            Err(_) => continue,
        };
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let fname = entry.file_name().to_string_lossy().to_string();
        let Some((group, _id, item_id, ext)) = parse_file_name(&fname) else {
            continue;
        };
        let meta = match entry.metadata() {
            Ok(m) => m,
            Err(_) => continue,
        };
        let tf = TrayFile {
            name: fname,
            extension: ext,
            size: meta.len(),
            group,
            item_id: item_id.clone(),
        };
        groups.entry(item_id).or_default().push((tf, path));
    }

    let mut out = Vec::new();
    for (item_id, mut files) in groups {
        files.sort_by(|a, b| a.0.name.cmp(&b.0.name));
        let mut item_type = "object".to_string();
        let mut type_code = 0u32;
        let mut name = "Unbenannt".to_string();
        let mut creator = String::new();
        let mut description = String::new();
        let mut remote_id = None;
        let mut has_trayitem = false;
        let mut modified_at = 0i64;
        let mut thumbnail = None;
        for (tf, path) in &files {
            if let Ok(md) = std::fs::metadata(path) {
                if let Ok(t) = md.modified() {
                    if let Ok(d) = t.duration_since(std::time::UNIX_EPOCH) {
                        modified_at = modified_at.max(d.as_secs() as i64);
                    }
                }
            }
            if tf.extension == "trayitem" {
                has_trayitem = true;
                if let Ok(bytes) = std::fs::read(path) {
                    if let Ok((t, n, c, tc, r)) = parse_trayitem(&bytes) {
                        item_type = t;
                        type_code = tc;
                        name = n;
                        creator = c;
                        remote_id = r;
                        if let Ok((_, _, d, _, _)) = parse_trayitem_desc(&bytes) {
                            description = d;
                        }
                    }
                }
            }
            if thumbnail.is_none()
                && matches!(tf.extension.as_str(), "bpi" | "rmi" | "sgi" | "png")
                && tf.size > 500
            {
                thumbnail = Some(tf.name.clone());
            }
        }
        // Prefer the big image (group 3) if present.
        if let Some((tf, _)) = files
            .iter()
            .find(|(tf, _)| tf.group == 3 && matches!(tf.extension.as_str(), "bpi" | "rmi" | "sgi"))
        {
            thumbnail = Some(tf.name.clone());
        }
        let size_bytes = files.iter().map(|(f, _)| f.size).sum();
        out.push(ScannedItem {
            key: item_id.clone(),
            item_id,
            item_type,
            item_type_code: type_code,
            name,
            creator,
            description,
            remote_id,
            files: files.into_iter().map(|(f, _)| f).collect(),
            size_bytes,
            modified_at,
            thumbnail_file: thumbnail,
            has_trayitem,
            orphan: !has_trayitem,
        });
    }
    Ok(out)
}

fn parse_trayitem_desc(
    bytes: &[u8],
) -> Result<(String, String, String, u32, Option<String>), String> {
    let parsed = parse_trayitem(bytes)?;
    let len = u32::from_le_bytes(bytes[4..8].try_into().unwrap()) as usize;
    let schema = schema::schema();
    let msg = decode_message(schema, "EA.Sims4.Network.TrayMetadata", &bytes[8..8 + len])?;
    Ok((
        parsed.0,
        parsed.1,
        dyn_str(&msg, "description").unwrap_or_default(),
        parsed.3,
        parsed.4,
    ))
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ValidationReport {
    pub ok: bool,
    pub problems: Vec<String>,
}

/// Validate a set of tray files from disk (headers, protobuf, image dimensions).
pub fn validate_files(dir: &Path, files: &[String]) -> ValidationReport {
    let mut problems = Vec::new();
    let schema = schema::schema();
    let mut has_tray = false;
    for f in files {
        let p = dir.join(f);
        let bytes = match std::fs::read(&p) {
            Ok(b) => b,
            Err(e) => {
                problems.push(format!("{f}: nicht lesbar ({e})"));
                continue;
            }
        };
        let ext = p
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        match ext.as_str() {
            "trayitem" => {
                has_tray = true;
                if let Err(e) = parse_trayitem(&bytes) {
                    problems.push(format!("{f}: {e}"));
                }
            }
            "bpi" | "rmi" | "sgi" => match image::load_from_memory(&bytes) {
                Ok(img) => {
                    if ext == "bpi" {
                        let (w, h) = (img.width(), img.height());
                        if !((w == 300 && h == 200) || (w == 591 && h == 394)) {
                            problems.push(format!("{f}: unerwartete Bildgroesse {w}x{h}"));
                        }
                    }
                }
                Err(e) => problems.push(format!("{f}: Bild unlesbar ({e})")),
            },
            "blueprint" | "room" | "householdbinary" => {
                if bytes.len() < 8 {
                    problems.push(format!("{f}: Datendatei zu kurz"));
                } else {
                    let len = u32::from_le_bytes(bytes[4..8].try_into().unwrap()) as usize;
                    if len == 0 || bytes.len() < 8 + len {
                        problems.push(format!(
                            "{f}: Laenge im Header ({len}) passt nicht zur Dateigroesse ({})",
                            bytes.len() - 8
                        ));
                    }
                }
            }
            _ => {}
        }
    }
    if !has_tray {
        problems.push("Keine .trayitem-Datei vorhanden".into());
    }
    let _ = schema;
    ValidationReport {
        ok: problems.is_empty(),
        problems,
    }
}

pub fn sha256_hex(data: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    let mut h = Sha256::new();
    h.update(data);
    hex::encode(h.finalize())
}
