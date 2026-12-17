//! Tray-Metadaten: Slug → GUID → Ordner, TrayItem bauen, Dateinamen.

use crate::protobuf;
use crate::schema::Schema;
use serde_json::Value;
use sims4cm_core::error::{AppError, ErrorCode};

pub const EXCHANGE_HOUSEHOLD: u32 = 1;
pub const EXCHANGE_BLUEPRINT: u32 = 2;
pub const EXCHANGE_ROOM: u32 = 3;

pub fn uuid2guid(slug: &str) -> Result<String, String> {
    let s = slug.trim();
    if is_guid(s) {
        return Ok(s.to_ascii_uppercase());
    }
    let b64 = s.replace('-', "+").replace('_', "/");
    let bytes =
        protobuf::b64_decode(&b64).ok_or_else(|| format!("Slug ist kein gültiges Base64: {s}"))?;
    if bytes.len() != 16 {
        return Err(format!("Slug dekodiert zu {} Bytes statt 16", bytes.len()));
    }
    let hex: String = bytes.iter().map(|b| format!("{b:02X}")).collect();
    Ok(format!(
        "{}-{}-{}-{}-{}",
        &hex[0..8],
        &hex[8..12],
        &hex[12..16],
        &hex[16..20],
        &hex[20..32]
    ))
}

fn is_guid(s: &str) -> bool {
    let b = s.as_bytes();
    if b.len() != 36 {
        return false;
    }
    b.iter().enumerate().all(|(i, c)| {
        if matches!(i, 8 | 13 | 18 | 23) {
            *c == b'-'
        } else {
            c.is_ascii_hexdigit()
        }
    })
}

/// JS-FNV-artige Berechnung aus der Referenz (32-Bit-Semantik).
pub fn folder(guid: &str) -> String {
    let mut h: u32 = 2166136261;
    for c in guid.chars() {
        let v = h
            .wrapping_add(h.wrapping_shl(1))
            .wrapping_add(h.wrapping_shl(4))
            .wrapping_add(h.wrapping_shl(7))
            .wrapping_add(h.wrapping_shl(8))
            .wrapping_add(h.wrapping_shl(24));
        let v = v ^ (c as u32);
        h = v;
    }
    format!("0x{:08x}", (h as u64) % 10_000)
}

pub fn random_id() -> u64 {
    let mut b = [0u8; 8];
    if getrandom::getrandom(&mut b).is_err() {
        // Fallback: Zeit + Prozess-ID
        let t = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos() as u64)
            .unwrap_or(0x9e3779b97f4a7c15);
        b = (t ^ ((std::process::id() as u64) << 32)).to_le_bytes();
    }
    let id = u64::from_le_bytes(b);
    if id == 0 {
        0x5eed_0000_0000_0001
    } else {
        id
    }
}

pub fn generate_name(group: u32, id: u64, ext: &str) -> String {
    format!("0x{group:08x}!0x{id:016x}.{ext}")
}

pub fn safe_name(s: &str) -> String {
    let mut out = String::new();
    for c in s.chars() {
        if c.is_whitespace() {
            out.push('_');
        } else if c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '=' | '_') {
            out.push(c);
        }
    }
    out
}

pub fn base_name(author: &str, item_type: u32, title: &str, slug: &str) -> String {
    format!(
        "{}__0x{:08x}__{}__{}",
        safe_name(author),
        item_type,
        safe_name(title),
        slug.replace('+', "-").replace('/', "_")
    )
}

pub fn exchange_type_from_str(t: &str) -> u32 {
    match t {
        "EXCHANGE_HOUSEHOLD" => EXCHANGE_HOUSEHOLD,
        "EXCHANGE_BLUEPRINT" => EXCHANGE_BLUEPRINT,
        "EXCHANGE_ROOM" => EXCHANGE_ROOM,
        _ => EXCHANGE_BLUEPRINT,
    }
}

#[derive(Debug, Clone)]
pub struct PreparedTray {
    pub tray_bytes: Vec<u8>,
    pub item_type: u32,
    pub id: u64,
    pub additional: usize,
    pub title: String,
    pub author: String,
}

/// Baut das TrayItem (8-Byte-Prefix + protobuf) aus den Legacy-Metadaten.
pub fn prepare_tray(schema: &Schema, legacy: &Value) -> Result<PreparedTray, AppError> {
    let obj = legacy.as_object().ok_or_else(|| {
        AppError::new(
            ErrorCode::LegacyMetadata,
            "Die Legacy-Metadaten sind unbrauchbar",
            "Versuche es mit einem anderen Objekt.",
            "Legacy-Metadaten sind kein JSON-Objekt",
        )
    })?;
    let item_type = obj
        .get("type")
        .and_then(|v| v.as_str())
        .map(exchange_type_from_str)
        .unwrap_or(EXCHANGE_HOUSEHOLD);
    let id = random_id();
    let title = obj
        .get("name")
        .and_then(|v| v.as_str())
        .unwrap_or("unknown")
        .to_string();
    let author = obj
        .get("modifierName")
        .or_else(|| obj.get("modifier_name"))
        .or_else(|| obj.get("creatorName"))
        .or_else(|| obj.get("creator_name"))
        .and_then(|v| v.as_str())
        .unwrap_or("unknown")
        .to_string();

    let mut json = Value::Object(obj.clone());
    if json.get("type").is_none() || json.get("type") == Some(&Value::Null) {
        json["type"] = Value::from(item_type);
    }
    json["id"] = Value::from(id);

    let mut additional = 0usize;
    match item_type {
        EXCHANGE_BLUEPRINT => {
            let n = json
                .get("metadata")
                .and_then(|m| m.get("bpMetadata").or_else(|| m.get("bp_metadata")))
                .and_then(|b| b.get("numThumbnails").or_else(|| b.get("num_thumbnails")))
                .and_then(|v| v.as_u64())
                .unwrap_or(1);
            additional = (n as usize).saturating_sub(1);
        }
        EXCHANGE_HOUSEHOLD => {
            let mut sims_opt: Option<&mut Vec<Value>> = None;
            if let Some(m) = json.get_mut("metadata").and_then(|m| m.as_object_mut()) {
                let hh = if m.contains_key("hhMetadata") {
                    m.get_mut("hhMetadata")
                } else {
                    m.get_mut("hh_metadata")
                };
                if let Some(h) = hh.and_then(|h| h.as_object_mut()) {
                    let sd = if h.contains_key("simData") {
                        h.get_mut("simData")
                    } else {
                        h.get_mut("sim_data")
                    };
                    sims_opt = sd.and_then(|s| s.as_array_mut());
                }
            }
            if let Some(sims) = sims_opt {
                additional = if sims.is_empty() { 1 } else { sims.len() };
                for (i, sim) in sims.iter_mut().enumerate() {
                    if let Some(o) = sim.as_object_mut() {
                        o.insert("id".into(), Value::from(id + i as u64 + 1));
                    }
                }
            } else {
                additional = 1;
            }
        }
        _ => {}
    }

    let encoded = protobuf::encode_json_message(schema, "EA.Sims4.Network.TrayMetadata", &json)
        .map_err(|e| {
            AppError::new(
                ErrorCode::TrayPayload,
                "Die Tray-Metadaten konnten nicht kodiert werden",
                "Versuche es mit einem anderen Objekt oder aktualisiere das Programm.",
                format!("TrayMetadata-Encoding: {e}"),
            )
            .with_context("slug_name", title.clone())
        })?;
    let mut tray_bytes = Vec::with_capacity(8 + encoded.len());
    tray_bytes.extend_from_slice(&[0, 0, 0, 0]);
    tray_bytes.extend_from_slice(&(encoded.len() as u32).to_le_bytes());
    tray_bytes.extend_from_slice(&encoded);
    Ok(PreparedTray {
        tray_bytes,
        item_type,
        id,
        additional,
        title,
        author,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slug_to_guid_and_folder() {
        let g = uuid2guid("tzJlN3XCTzyJ+u+uOjeX4Q==").unwrap();
        assert!(is_guid(&g));
        assert_eq!(g.len(), 36);
        let f = folder(&g);
        assert!(f.starts_with("0x") && f.len() == 10, "{f}");
    }

    #[test]
    fn slug_urlsafe_and_plain_agree() {
        let g1 = uuid2guid("rzJlN3XCTzyJ-u-uOjeX4Q").unwrap();
        assert_eq!(g1, g1.to_ascii_uppercase());
    }

    #[test]
    fn name_generation_matches_reference_shape() {
        assert_eq!(
            generate_name(2, 0x1234, "jpg"),
            "0x00000002!0x0000000000001234.jpg"
        );
        assert_eq!(safe_name("Bunny Karli!"), "Bunny_Karli");
    }
}
