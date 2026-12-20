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
    match t.to_ascii_lowercase().as_str() {
        "exchange_household" | "household" => EXCHANGE_HOUSEHOLD,
        "exchange_blueprint" | "lot" | "blueprint" => EXCHANGE_BLUEPRINT,
        "exchange_room" | "room" => EXCHANGE_ROOM,
        _ => EXCHANGE_BLUEPRINT,
    }
}

fn exchange_type_from_value(v: &Value) -> Option<u32> {
    if let Some(n) = v.as_u64() {
        return match n {
            1 => Some(EXCHANGE_HOUSEHOLD),
            2 => Some(EXCHANGE_BLUEPRINT),
            3 => Some(EXCHANGE_ROOM),
            _ => None,
        };
    }
    v.as_str().map(exchange_type_from_str)
}

fn num_value(v: Option<&Value>) -> Option<u64> {
    match v? {
        Value::Number(n) => n.as_u64(),
        Value::String(s) => s.trim().parse::<u64>().ok(),
        _ => None,
    }
}

/// Baut aus den Drop-API-Detaildaten ein minimales Legacy-Metadaten-JSON,
/// falls die alte `thesims-api.ea.com`-Schnittstelle nicht erreichbar ist.
/// Alle Felder sind optional; fehlende Werte werden weggelassen.
pub fn legacy_from_detail(detail: &serde_json::Value, slug: &str) -> Value {
    let item_type = match detail.get("type").and_then(|v| v.as_str()) {
        Some("household") => EXCHANGE_HOUSEHOLD,
        Some("room") => EXCHANGE_ROOM,
        _ => EXCHANGE_BLUEPRINT,
    };
    let mut root = serde_json::Map::new();
    root.insert("type".into(), Value::from(item_type));
    root.insert("remoteId".into(), Value::from(slug));
    root.insert(
        "name".into(),
        Value::from(detail.get("name").and_then(|v| v.as_str()).unwrap_or("unknown")),
    );
    if let Some(desc) = detail.get("description").and_then(|v| v.as_str()) {
        root.insert("description".into(), Value::from(desc));
    }
    if let Some(creator) = detail.get("creator") {
        if let Some(name) = creator.get("username").and_then(|v| v.as_str()) {
            root.insert("creatorName".into(), Value::from(name));
            root.insert("modifierName".into(), Value::from(name));
        }
        if let Some(id) = creator.get("id").and_then(|v| v.as_str()) {
            if !id.is_empty() {
                root.insert("creatorId".into(), Value::from(id));
            }
        }
    }
    if let Some(n) = num_value(detail.get("downloadsCount")) {
        root.insert("downloads".into(), Value::from(n));
    }
    if let Some(n) = num_value(detail.get("favouritesCount")) {
        root.insert("favorites".into(), Value::from(n));
    }
    let td = detail.get("typeDetails").cloned().unwrap_or(Value::Null);
    let mut metadata = serde_json::Map::new();
    match item_type {
        EXCHANGE_HOUSEHOLD => {
            let members = td
                .get("members")
                .and_then(|v| v.as_array())
                .cloned()
                .unwrap_or_default();
            let mut sims = Vec::new();
            for m in &members {
                let mut sim = serde_json::Map::new();
                if let Some(v) = m.get("firstName").and_then(|v| v.as_str()) {
                    sim.insert("first_name".into(), Value::from(v));
                }
                if let Some(v) = m.get("lastName").and_then(|v| v.as_str()) {
                    sim.insert("last_name".into(), Value::from(v));
                }
                if let Some(v) = num_value(m.get("age")) {
                    sim.insert("age".into(), Value::from(v));
                }
                sims.push(Value::Object(sim));
            }
            let mut hh = serde_json::Map::new();
            hh.insert("family_size".into(), Value::from(sims.len().max(1) as u64));
            if !sims.is_empty() {
                hh.insert("sim_data".into(), Value::Array(sims));
            }
            metadata.insert("hh_metadata".into(), Value::Object(hh));
        }
        EXCHANGE_ROOM => {
            let mut ro = serde_json::Map::new();
            if let Some(id) = num_value(td.get("roomType").and_then(|v| v.get("id"))) {
                ro.insert("room_type".into(), Value::from(id));
            }
            for (src, dst) in [
                ("sizeX", "size_x"),
                ("sizeZ", "size_z"),
                ("priceValue", "price_value"),
            ] {
                if let Some(n) = num_value(td.get(src)) {
                    ro.insert(dst.into(), Value::from(n));
                }
            }
            metadata.insert("ro_metadata".into(), Value::Object(ro));
        }
        _ => {
            let mut bp = serde_json::Map::new();
            if let Some(id) = num_value(td.get("lotType").and_then(|v| v.get("id"))) {
                bp.insert("venue_type".into(), Value::from(id));
            }
            for (src, dst) in [
                ("sizeX", "size_x"),
                ("sizeZ", "size_z"),
                ("priceValue", "price_value"),
                ("bedroomsCount", "num_bedrooms"),
                ("bathsCount", "num_bathrooms"),
            ] {
                if let Some(n) = num_value(td.get(src)) {
                    bp.insert(dst.into(), Value::from(n));
                }
            }
            let thumbs = detail
                .get("images")
                .and_then(|v| v.as_array())
                .map(|a| a.len())
                .unwrap_or(1)
                .max(1);
            bp.insert("num_thumbnails".into(), Value::from(thumbs as u64));
            metadata.insert("bp_metadata".into(), Value::Object(bp));
        }
    }
    if !metadata.is_empty() {
        root.insert("metadata".into(), Value::Object(metadata));
    }
    Value::Object(root)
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
        .and_then(exchange_type_from_value)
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

    #[test]
    fn fallback_detail_builds_tray_metadata_for_all_types() {
        let s = crate::schema::schema();
        let cases = [
            (
                serde_json::json!({
                    "type": "lot",
                    "name": "Weihnachtshaus",
                    "creator": {"id": "1020188036695", "username": "Rosabella310"},
                    "downloadsCount": 1,
                    "favouritesCount": 2,
                    "images": ["a", "b", "c"],
                    "typeDetails": {"lotType": {"id": "28614"}, "sizeX": 50, "sizeZ": 40, "priceValue": 37434, "bedroomsCount": 2, "bathsCount": 1}
                }),
                EXCHANGE_BLUEPRINT,
            ),
            (
                serde_json::json!({
                    "type": "room",
                    "name": "Schlafzimmer",
                    "images": ["a", "b"],
                    "typeDetails": {"roomType": {"id": "270"}, "sizeX": 7, "sizeZ": 2, "priceValue": 5502}
                }),
                EXCHANGE_ROOM,
            ),
            (
                serde_json::json!({
                    "type": "household",
                    "name": "Weihnachten",
                    "images": ["a", "b"],
                    "typeDetails": {"members": [{"firstName": "Margot", "lastName": "Stein", "age": 8}, {"firstName": "Max", "lastName": "Stein", "age": 8}]}
                }),
                EXCHANGE_HOUSEHOLD,
            ),
        ];
        for (detail, expected) in cases {
            let legacy = legacy_from_detail(&detail, "TEd2YWs+R1WKGfwOMnnajA==");
            let prepared = prepare_tray(s, &legacy).expect("fallback tray metadata encodes");
            assert_eq!(prepared.item_type, expected);
            assert!(prepared.tray_bytes.len() > 8);
            if expected == EXCHANGE_BLUEPRINT {
                assert_eq!(prepared.additional, 2);
            }
            if expected == EXCHANGE_HOUSEHOLD {
                assert_eq!(prepared.additional, 2);
            }
        }
    }
}
