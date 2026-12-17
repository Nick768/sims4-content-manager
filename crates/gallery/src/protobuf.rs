//! Dependency-free dynamic protobuf codec driven by `schema::Schema`.
//!
//! Two directions:
//! - JSON (EA legacy gallery API, camelCase) -> protobuf (TrayMetadata, like
//!   protobufjs `parseMessageObj` + `encode` in the reference script).
//! - Generic decode -> tree -> re-encode (FamilyData sim id remapping).

use crate::schema::{
    is_float_type, is_int32_type, is_long_type, scalar_wire_type, ResolvedType, Schema, WireType,
};
use serde_json::{Map, Value};
use std::collections::BTreeMap;

// ---------- wire primitives ----------

fn write_varint(out: &mut Vec<u8>, mut v: u64) {
    loop {
        if v < 0x80 {
            out.push(v as u8);
            break;
        }
        out.push((v as u8 & 0x7f) | 0x80);
        v >>= 7;
    }
}

fn zigzag32(v: i32) -> u64 {
    ((v << 1) ^ (v >> 31)) as u32 as u64
}
fn zigzag64(v: i64) -> u64 {
    ((v << 1) ^ (v >> 63)) as u64
}
fn unzigzag32(v: u32) -> i32 {
    ((v >> 1) as i32) ^ -((v & 1) as i32)
}
fn unzigzag64(v: u64) -> i64 {
    ((v >> 1) as i64) ^ -((v & 1) as i64)
}

fn write_tag(out: &mut Vec<u8>, id: u32, wt: WireType) {
    write_varint(out, ((id as u64) << 3) | wt as u64);
}

fn write_len_delimited(out: &mut Vec<u8>, id: u32, data: &[u8]) {
    write_tag(out, id, WireType::Len);
    write_varint(out, data.len() as u64);
    out.extend_from_slice(data);
}

struct Reader<'a> {
    b: &'a [u8],
    p: usize,
}

impl<'a> Reader<'a> {
    fn new(b: &'a [u8]) -> Self {
        Reader { b, p: 0 }
    }
    fn eof(&self) -> bool {
        self.p >= self.b.len()
    }
    fn varint(&mut self) -> Result<u64, String> {
        let mut v = 0u64;
        let mut shift = 0u32;
        loop {
            if self.p >= self.b.len() {
                return Err("unexpected end of varint".into());
            }
            let byte = self.b[self.p];
            self.p += 1;
            if shift < 64 {
                v |= ((byte & 0x7f) as u64) << shift;
            }
            if byte & 0x80 == 0 {
                return Ok(v);
            }
            shift += 7;
            if shift > 70 {
                return Err("varint too long".into());
            }
        }
    }
    fn bytes(&mut self, n: usize) -> Result<&'a [u8], String> {
        if self.p + n > self.b.len() {
            return Err("unexpected end of input".into());
        }
        let s = &self.b[self.p..self.p + n];
        self.p += n;
        Ok(s)
    }
    fn len_delimited(&mut self) -> Result<&'a [u8], String> {
        let len = self.varint()? as usize;
        self.bytes(len)
    }
    fn skip(&mut self, wt: u8) -> Result<(), String> {
        match wt {
            0 => {
                self.varint()?;
            }
            1 => {
                self.bytes(8)?;
            }
            2 => {
                self.len_delimited()?;
            }
            5 => {
                self.bytes(4)?;
            }
            _ => return Err(format!("unsupported wire type {wt}")),
        }
        Ok(())
    }
}

pub(crate) fn b64_decode(s: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(s.len() * 3 / 4);
    let mut buf = 0u32;
    let mut bits = 0u32;
    for c in s.bytes() {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            b'=' => break,
            b'\r' | b'\n' | b' ' | b'\t' => continue,
            _ => return None,
        };
        buf = (buf << 6) | v as u32;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((buf >> bits) as u8);
            buf &= (1 << bits) - 1;
        }
    }
    Some(out)
}

// ---------- JSON -> protobuf ----------

fn camel_to_snake(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 4);
    for c in s.chars() {
        if c.is_ascii_uppercase() {
            out.push('_');
            out.push(c.to_ascii_lowercase());
        } else {
            out.push(c);
        }
    }
    out
}

fn long_from_value(v: &Value) -> Value {
    match v {
        Value::Null => Value::from(0u64),
        Value::Number(n) => {
            if let Some(u) = n.as_u64() {
                Value::from(u)
            } else if let Some(i) = n.as_i64() {
                Value::from(i)
            } else if let Some(f) = n.as_f64() {
                Value::from(f as i64)
            } else {
                Value::from(0u64)
            }
        }
        Value::String(s) => {
            if let Ok(u) = s.parse::<u64>() {
                Value::from(u)
            } else if let Ok(i) = s.parse::<i64>() {
                Value::from(i)
            } else {
                Value::from(0u64)
            }
        }
        _ => Value::from(0u64),
    }
}

fn coerce_scalar(schema: &Schema, scope: &str, ty: &str, v: &Value) -> Value {
    match schema.resolve(scope, ty) {
        ResolvedType::Enum(_) => {
            if let Some(name) = v.as_str() {
                if let Some(n) = schema.enum_value(scope, ty, name) {
                    return Value::from(n);
                }
                // Numeric string?
                if let Ok(n) = name.parse::<i64>() {
                    return Value::from(n);
                }
                return Value::Null;
            }
            match v {
                Value::Number(n) => Value::from(n.as_i64().unwrap_or(0)),
                _ => Value::Null,
            }
        }
        ResolvedType::Scalar(t) => {
            if is_long_type(&t) {
                long_from_value(v)
            } else if t == "bool" {
                Value::Bool(v.as_bool().unwrap_or(false))
            } else if is_int32_type(&t) {
                match v {
                    Value::Number(n) => Value::from(n.as_i64().unwrap_or(0) as i64),
                    Value::String(s) => Value::from(s.parse::<i64>().unwrap_or(0)),
                    Value::Bool(b) => Value::from(*b as i64),
                    _ => Value::from(0),
                }
            } else if is_float_type(&t) {
                match v {
                    Value::Number(n) => Value::from(n.as_f64().unwrap_or(0.0)),
                    Value::String(s) => Value::from(s.parse::<f64>().unwrap_or(0.0)),
                    _ => Value::from(0.0),
                }
            } else {
                v.clone()
            }
        }
        ResolvedType::Message(_) => v.clone(),
    }
}

/// Mirrors the reference `parseMessageObj` (defaults, camelCase mapping, enum
/// names, WebTraitTracker ResourceKey fix).
fn parse_like_js(schema: &Schema, msg_full: &str, obj: &Map<String, Value>) -> Value {
    let Some(msg) = schema.message(msg_full) else {
        return Value::Object(obj.clone());
    };
    let mut parsed = Map::new();
    for (key, val) in obj {
        let snake = camel_to_snake(key);
        let field = if msg.field(key).is_some() {
            msg.field(key).unwrap()
        } else if let Some(f) = msg.field(&snake) {
            f
        } else {
            continue;
        };
        let fname = field.name.clone();
        let scope = msg_full;
        let resolved = schema.resolve(scope, &field.ty);
        // Map protobufjs field.type aliases: enum fields resolve to Enum.
        if let Some(arr) = val.as_array() {
            let items: Vec<Value> = arr
                .iter()
                .map(|item| match (&resolved, item) {
                    (ResolvedType::Message(sub), Value::Object(o)) => parse_like_js(schema, sub, o),
                    _ => coerce_scalar(schema, scope, &field.ty, item),
                })
                .collect();
            parsed.insert(fname, Value::Array(items));
        } else if let Value::Object(o) = val {
            match &resolved {
                ResolvedType::Message(sub) => {
                    parsed.insert(fname, parse_like_js(schema, sub, o));
                }
                _ => {
                    parsed.insert(fname, Value::Object(o.clone()));
                }
            }
        } else if val.is_null() {
            // protobufjs skips null unless type has default; handled below.
        } else {
            let cv = coerce_scalar(schema, scope, &field.ty, val);
            if !cv.is_null() {
                parsed.insert(fname, cv);
            }
        }
    }

    if msg_full.contains("WebTraitTracker") {
        for f in ["icon_key", "cas_selected_icon_key", "icon", "icon_high_res"] {
            let Some(field) = msg.field(f) else { continue };
            let needs = !matches!(parsed.get(f), Some(Value::Object(_)));
            if needs {
                let mut rk = Map::new();
                rk.insert("type".into(), Value::from(0));
                rk.insert("group".into(), Value::from(0));
                rk.insert("instance".into(), Value::from(0u64));
                parsed.insert(f.into(), Value::Object(rk));
            } else if let Some(Value::Object(rk)) = parsed.get_mut(f) {
                if !rk.get("instance").map(|v| is_long_json(v)).unwrap_or(false) {
                    rk.insert("instance".into(), Value::from(0u64));
                }
                rk.entry("type".to_string()).or_insert(Value::from(0));
                rk.entry("group".to_string()).or_insert(Value::from(0));
            }
            let _ = field;
        }
    }

    // Defaults for fields not present (same rules as the JS parser).
    for f in &msg.fields {
        if parsed.get(&f.name).map(|v| !v.is_null()).unwrap_or(false) {
            continue;
        }
        let resolved = schema.resolve(msg_full, &f.ty);
        if f.repeated {
            parsed.insert(f.name.clone(), Value::Array(vec![]));
        } else if let ResolvedType::Scalar(t) = &resolved {
            if is_long_type(t) {
                parsed.insert(f.name.clone(), Value::from(0u64));
            } else if is_int32_type(t) {
                parsed.insert(f.name.clone(), Value::from(0));
            } else if is_float_type(t) {
                parsed.insert(f.name.clone(), Value::from(0.0));
            } else if t == "bool" {
                parsed.insert(f.name.clone(), Value::Bool(false));
            }
        }
    }
    Value::Object(parsed)
}

fn is_long_json(v: &Value) -> bool {
    match v {
        Value::Number(n) => n.is_u64() || n.is_i64(),
        Value::String(s) => s.parse::<u64>().is_ok() || s.parse::<i64>().is_ok(),
        _ => false,
    }
}

fn as_u64(v: &Value) -> u64 {
    match v {
        Value::Number(n) => {
            if let Some(u) = n.as_u64() {
                u
            } else if let Some(i) = n.as_i64() {
                i as u64
            } else if let Some(f) = n.as_f64() {
                f as i64 as u64
            } else {
                0
            }
        }
        Value::String(s) => s.parse::<u64>().unwrap_or(0),
        Value::Bool(b) => *b as u64,
        _ => 0,
    }
}

fn as_i64(v: &Value) -> i64 {
    match v {
        Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                i
            } else if let Some(u) = n.as_u64() {
                u as i64
            } else if let Some(f) = n.as_f64() {
                f as i64
            } else {
                0
            }
        }
        Value::String(s) => s.parse::<i64>().unwrap_or(0),
        Value::Bool(b) => *b as i64,
        _ => 0,
    }
}

fn as_f64(v: &Value) -> f64 {
    match v {
        Value::Number(n) => n.as_f64().unwrap_or(0.0),
        Value::String(s) => s.parse::<f64>().unwrap_or(0.0),
        _ => 0.0,
    }
}

fn encode_scalar(
    schema: &Schema,
    scope: &str,
    ty: &str,
    id: u32,
    v: &Value,
    out: &mut Vec<u8>,
) -> Result<(), String> {
    match schema.resolve(scope, ty) {
        ResolvedType::Enum(_) => {
            let n = if let Some(s) = v.as_str() {
                schema
                    .enum_value(scope, ty, s)
                    .ok_or_else(|| format!("unknown enum value {s} for {ty}"))?
            } else {
                as_i64(v) as i32
            };
            write_tag(out, id, WireType::Varint);
            write_varint(out, n as i64 as u64);
            Ok(())
        }
        ResolvedType::Message(full) => {
            let encoded = match v {
                Value::Object(o) => {
                    encode_parsed_message(schema, &full, &Value::Object(o.clone()))?
                }
                Value::Null => Vec::new(),
                // protobufjs encodes an empty array for a singular message field as an empty message.
                Value::Array(_) => Vec::new(),
                _ => return Err(format!("expected object for {full}")),
            };
            write_len_delimited(out, id, &encoded);
            Ok(())
        }
        ResolvedType::Scalar(t) => {
            match t.as_str() {
                "bool" => {
                    write_tag(out, id, WireType::Varint);
                    write_varint(out, if v.as_bool().unwrap_or(false) { 1 } else { 0 });
                }
                "uint32" | "uint64" => {
                    write_tag(out, id, WireType::Varint);
                    write_varint(out, as_u64(v));
                }
                "int32" | "int64" => {
                    write_tag(out, id, WireType::Varint);
                    write_varint(out, as_i64(v) as u64);
                }
                "sint32" => {
                    write_tag(out, id, WireType::Varint);
                    write_varint(out, zigzag32(as_i64(v) as i32));
                }
                "sint64" => {
                    write_tag(out, id, WireType::Varint);
                    write_varint(out, zigzag64(as_i64(v)));
                }
                "fixed64" => {
                    write_tag(out, id, WireType::I64);
                    out.extend_from_slice(&as_u64(v).to_le_bytes());
                }
                "sfixed64" => {
                    write_tag(out, id, WireType::I64);
                    out.extend_from_slice(&as_i64(v).to_le_bytes());
                }
                "double" => {
                    write_tag(out, id, WireType::I64);
                    out.extend_from_slice(&as_f64(v).to_le_bytes());
                }
                "fixed32" => {
                    write_tag(out, id, WireType::I32);
                    out.extend_from_slice(&(as_u64(v) as u32).to_le_bytes());
                }
                "sfixed32" => {
                    write_tag(out, id, WireType::I32);
                    out.extend_from_slice(&(as_i64(v) as i32).to_le_bytes());
                }
                "float" => {
                    write_tag(out, id, WireType::I32);
                    out.extend_from_slice(&(as_f64(v) as f32).to_le_bytes());
                }
                "string" => {
                    let s = match v {
                        Value::String(s) => s.clone(),
                        other => other.to_string(),
                    };
                    write_len_delimited(out, id, s.as_bytes());
                }
                "bytes" => {
                    let data: Vec<u8> = match v {
                        Value::String(s) => b64_decode(s).unwrap_or_else(|| s.as_bytes().to_vec()),
                        Value::Array(a) => a.iter().map(|x| as_u64(x) as u8).collect(),
                        _ => Vec::new(),
                    };
                    write_len_delimited(out, id, &data);
                }
                other => return Err(format!("unsupported scalar type {other}")),
            }
            Ok(())
        }
    }
}

fn encode_parsed_message(
    schema: &Schema,
    msg_full: &str,
    value: &Value,
) -> Result<Vec<u8>, String> {
    let Some(msg) = schema.message(msg_full) else {
        return Err(format!("unknown message {msg_full}"));
    };
    let Some(obj) = value.as_object() else {
        return Ok(Vec::new());
    };
    let mut out = Vec::new();
    for f in &msg.fields {
        let Some(v) = obj.get(&f.name) else { continue };
        if v.is_null() {
            continue;
        }
        if f.repeated {
            if let Some(arr) = v.as_array() {
                for item in arr {
                    encode_scalar(schema, msg_full, &f.ty, f.id, item, &mut out)?;
                }
            }
        } else {
            // Protobuf-Defaultwerte nicht schreiben (wie protobufjs/pbjs).
            let is_default = match v {
                Value::Null => true,
                Value::Bool(b) => !*b,
                Value::Number(n) => n.as_f64().unwrap_or(0.0) == 0.0,
                Value::String(s) => s.is_empty(),
                Value::Array(a) => {
                    a.is_empty()
                        && !matches!(schema.resolve(msg_full, &f.ty), ResolvedType::Message(_))
                }
                _ => false,
            };
            if !is_default {
                encode_scalar(schema, msg_full, &f.ty, f.id, v, &mut out)?;
            }
        }
    }
    Ok(out)
}

/// Encode a top-level message from EA legacy JSON (camelCase, unknown fields
/// ignored, defaults filled like the reference script).
pub fn encode_json_message(
    schema: &Schema,
    msg_full: &str,
    json: &Value,
) -> Result<Vec<u8>, String> {
    let Some(obj) = json.as_object() else {
        return Err("top-level JSON is not an object".into());
    };
    let parsed = parse_like_js(schema, msg_full, obj);
    encode_parsed_message(schema, msg_full, &parsed)
}

// ---------- dynamic decode / encode (FamilyData) ----------

#[derive(Debug, Clone)]
pub enum DynVal {
    U64(u64),
    I64(i64),
    F32(f32),
    F64(f64),
    Bool(bool),
    Str(String),
    Bytes(Vec<u8>),
    Msg(DynMsg),
}

impl DynVal {
    pub fn as_u64(&self) -> Option<u64> {
        match self {
            DynVal::U64(v) => Some(*v),
            DynVal::I64(v) => Some(*v as u64),
            DynVal::Bool(b) => Some(*b as u64),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct DynMsg {
    pub full_name: String,
    pub fields: BTreeMap<String, Vec<DynVal>>,
}

impl DynMsg {
    pub fn get_msg(&self, name: &str) -> Option<&DynMsg> {
        self.fields.get(name).and_then(|v| {
            v.iter().find_map(|x| match x {
                DynVal::Msg(m) => Some(m),
                _ => None,
            })
        })
    }
    pub fn get_msg_mut(&mut self, name: &str) -> Option<&mut DynMsg> {
        self.fields.get_mut(name).and_then(|v| {
            v.iter_mut().find_map(|x| match x {
                DynVal::Msg(m) => Some(m),
                _ => None,
            })
        })
    }
    pub fn set_u64(&mut self, name: &str, val: u64) {
        self.fields.insert(name.into(), vec![DynVal::U64(val)]);
    }
    pub fn remove(&mut self, name: &str) {
        self.fields.remove(name);
    }
}

fn decode_scalar_val(
    schema: &Schema,
    scope: &str,
    ty: &str,
    wt: u8,
    r: &mut Reader,
) -> Result<DynVal, String> {
    match schema.resolve(scope, ty) {
        ResolvedType::Message(full) => {
            if wt != 2 {
                return Err(format!("expected length-delimited for message {full}"));
            }
            let bytes = r.len_delimited()?;
            Ok(DynVal::Msg(decode_message(schema, &full, bytes)?))
        }
        ResolvedType::Enum(_) => {
            if wt != 0 {
                return Err("expected varint for enum".into());
            }
            Ok(DynVal::I64(r.varint()? as i64))
        }
        ResolvedType::Scalar(t) => match t.as_str() {
            "bool" => Ok(DynVal::Bool(r.varint()? != 0)),
            "uint32" | "uint64" | "fixed32" | "fixed64" => match wt {
                0 => Ok(DynVal::U64(r.varint()?)),
                5 => Ok(DynVal::U64(
                    u32::from_le_bytes(r.bytes(4)?.try_into().unwrap()) as u64,
                )),
                1 => Ok(DynVal::U64(u64::from_le_bytes(
                    r.bytes(8)?.try_into().unwrap(),
                ))),
                _ => Err("bad wire type for uint".into()),
            },
            "int32" | "int64" | "sfixed32" | "sfixed64" => match wt {
                0 => {
                    let raw = r.varint()? as i64;
                    if t == "int32" {
                        Ok(DynVal::I64(raw as i32 as i64))
                    } else {
                        Ok(DynVal::I64(raw))
                    }
                }
                5 => Ok(DynVal::I64(
                    i32::from_le_bytes(r.bytes(4)?.try_into().unwrap()) as i64,
                )),
                1 => Ok(DynVal::I64(i64::from_le_bytes(
                    r.bytes(8)?.try_into().unwrap(),
                ))),
                _ => Err("bad wire type for int".into()),
            },
            "sint32" => Ok(DynVal::I64(unzigzag32(r.varint()? as u32) as i64)),
            "sint64" => Ok(DynVal::I64(unzigzag64(r.varint()?))),
            "float" => Ok(DynVal::F32(f32::from_le_bytes(
                r.bytes(4)?.try_into().unwrap(),
            ))),
            "double" => Ok(DynVal::F64(f64::from_le_bytes(
                r.bytes(8)?.try_into().unwrap(),
            ))),
            "string" => Ok(DynVal::Str(
                String::from_utf8_lossy(r.len_delimited()?).into_owned(),
            )),
            "bytes" => Ok(DynVal::Bytes(r.len_delimited()?.to_vec())),
            other => Err(format!("unsupported scalar {other}")),
        },
    }
}

pub fn decode_message(schema: &Schema, msg_full: &str, bytes: &[u8]) -> Result<DynMsg, String> {
    let Some(msg) = schema.message(msg_full) else {
        return Err(format!("unknown message {msg_full}"));
    };
    let mut out = DynMsg {
        full_name: msg_full.to_string(),
        fields: BTreeMap::new(),
    };
    let mut r = Reader::new(bytes);
    while !r.eof() {
        let tag = r.varint()?;
        let id = (tag >> 3) as u32;
        let wt = (tag & 7) as u8;
        if id == 0 {
            return Err("invalid field id 0".into());
        }
        let Some(&idx) = msg.by_id.get(&id) else {
            r.skip(wt)?;
            continue;
        };
        let f = &msg.fields[idx];
        let resolved = schema.resolve(msg_full, &f.ty);
        let packable = matches!(resolved, ResolvedType::Scalar(ref t) if scalar_wire_type(t) != Some(WireType::Len));
        if f.repeated && wt == 2 && packable {
            // packed repeated scalars
            let chunk = r.len_delimited()?;
            let mut sub = Reader::new(chunk);
            let inner_wt = match scalar_wire_type(&f.ty) {
                Some(WireType::Varint) => 0,
                Some(WireType::I32) => 5,
                Some(WireType::I64) => 1,
                _ => 0,
            };
            while !sub.eof() {
                let v = decode_scalar_val(schema, msg_full, &f.ty, inner_wt, &mut sub)?;
                out.fields.entry(f.name.clone()).or_default().push(v);
            }
        } else {
            let v = decode_scalar_val(schema, msg_full, &f.ty, wt, &mut r)?;
            out.fields.entry(f.name.clone()).or_default().push(v);
        }
    }
    Ok(out)
}

fn encode_dyn_val(
    schema: &Schema,
    scope: &str,
    ty: &str,
    id: u32,
    v: &DynVal,
    out: &mut Vec<u8>,
) -> Result<(), String> {
    let put_varint = |out: &mut Vec<u8>, val: u64| {
        write_tag(out, id, WireType::Varint);
        write_varint(out, val);
    };
    match schema.resolve(scope, ty) {
        ResolvedType::Message(full) => match v {
            DynVal::Msg(m) => {
                let encoded = encode_dyn_message(schema, m)?;
                write_len_delimited(out, id, &encoded);
            }
            _ => return Err(format!("expected message for {full}")),
        },
        ResolvedType::Enum(_) => {
            let n = match v {
                DynVal::I64(n) => *n,
                DynVal::U64(n) => *n as i64,
                _ => 0,
            };
            put_varint(out, n as u64);
        }
        ResolvedType::Scalar(t) => match t.as_str() {
            "bool" => put_varint(
                out,
                match v {
                    DynVal::Bool(b) => *b as u64,
                    DynVal::U64(n) => (*n != 0) as u64,
                    DynVal::I64(n) => (*n != 0) as u64,
                    _ => 0,
                },
            ),
            "uint32" | "uint64" => put_varint(out, v.as_u64().unwrap_or(0)),
            "int32" | "int64" => {
                let n = match v {
                    DynVal::I64(n) => *n,
                    DynVal::U64(n) => *n as i64,
                    _ => 0,
                };
                put_varint(out, n as u64);
            }
            "sint32" => {
                let n = match v {
                    DynVal::I64(n) => *n as i32,
                    DynVal::U64(n) => *n as i32,
                    _ => 0,
                };
                put_varint(out, zigzag32(n));
            }
            "sint64" => {
                let n = match v {
                    DynVal::I64(n) => *n,
                    DynVal::U64(n) => *n as i64,
                    _ => 0,
                };
                put_varint(out, zigzag64(n));
            }
            "fixed64" => {
                write_tag(out, id, WireType::I64);
                out.extend_from_slice(&v.as_u64().unwrap_or(0).to_le_bytes());
            }
            "sfixed64" => {
                write_tag(out, id, WireType::I64);
                let n = match v {
                    DynVal::I64(n) => *n,
                    DynVal::U64(n) => *n as i64,
                    _ => 0,
                };
                out.extend_from_slice(&n.to_le_bytes());
            }
            "double" => {
                write_tag(out, id, WireType::I64);
                let n = match v {
                    DynVal::F64(f) => *f,
                    DynVal::F32(f) => *f as f64,
                    _ => 0.0,
                };
                out.extend_from_slice(&n.to_le_bytes());
            }
            "fixed32" => {
                write_tag(out, id, WireType::I32);
                out.extend_from_slice(&(v.as_u64().unwrap_or(0) as u32).to_le_bytes());
            }
            "sfixed32" => {
                write_tag(out, id, WireType::I32);
                let n = match v {
                    DynVal::I64(n) => *n as i32,
                    DynVal::U64(n) => *n as i32,
                    _ => 0,
                };
                out.extend_from_slice(&n.to_le_bytes());
            }
            "float" => {
                write_tag(out, id, WireType::I32);
                let n = match v {
                    DynVal::F32(f) => *f,
                    DynVal::F64(f) => *f as f32,
                    _ => 0.0,
                };
                out.extend_from_slice(&n.to_le_bytes());
            }
            "string" => {
                let s = match v {
                    DynVal::Str(s) => s.as_bytes().to_vec(),
                    DynVal::Bytes(b) => b.clone(),
                    _ => Vec::new(),
                };
                write_len_delimited(out, id, &s);
            }
            "bytes" => {
                let b = match v {
                    DynVal::Bytes(b) => b.clone(),
                    DynVal::Str(s) => s.as_bytes().to_vec(),
                    _ => Vec::new(),
                };
                write_len_delimited(out, id, &b);
            }
            other => return Err(format!("unsupported scalar {other}")),
        },
    }
    Ok(())
}

pub fn encode_dyn_message(schema: &Schema, msg: &DynMsg) -> Result<Vec<u8>, String> {
    let Some(def) = schema.message(&msg.full_name) else {
        return Err(format!("unknown message {}", msg.full_name));
    };
    let mut out = Vec::new();
    for f in &def.fields {
        let Some(vals) = msg.fields.get(&f.name) else {
            continue;
        };
        for v in vals {
            encode_dyn_val(schema, &def.full_name, &f.ty, f.id, v, &mut out)?;
        }
    }
    Ok(out)
}

/// Remap sim ids in a household payload exactly like the reference script:
/// bytes[0..4] prefix, u32 LE length at 4, FamilyData, suffix.
pub fn remap_household_payload(
    schema: &Schema,
    payload: &[u8],
    new_id: u64,
) -> Result<Vec<u8>, String> {
    if payload.len() < 8 {
        return Ok(payload.to_vec());
    }
    let len = u32::from_le_bytes(payload[4..8].try_into().unwrap()) as usize;
    if payload.len() < 8 + len {
        return Ok(payload.to_vec());
    }
    let Ok(mut msg) = decode_message(schema, "EA.Sims4.Network.FamilyData", &payload[8..8 + len])
    else {
        return Ok(payload.to_vec());
    };
    let Some(account) = msg.get_msg_mut("family_account") else {
        return Ok(payload.to_vec());
    };
    let Some(sims_val) = account.fields.get_mut("sim") else {
        return Ok(payload.to_vec());
    };
    let mut id_map: BTreeMap<u64, u64> = BTreeMap::new();
    let mut old_ids: Vec<u64> = Vec::new();
    for (i, v) in sims_val.iter().enumerate() {
        if let DynVal::Msg(sim) = v {
            if let Some(old) = sim
                .fields
                .get("sim_id")
                .and_then(|x| x.first())
                .and_then(|x| x.as_u64())
            {
                old_ids.push(old);
                id_map.insert(old, new_id + i as u64 + 1);
            } else {
                old_ids.push(0);
            }
        }
    }
    for (idx, v) in sims_val.iter_mut().enumerate() {
        if let DynVal::Msg(sim) = v {
            if let Some(&new) = id_map.get(&old_ids[idx]) {
                sim.set_u64("sim_id", new);
            }
            // significant_other: present-and-mapped -> remap; otherwise remove
            let so = sim
                .fields
                .get("significant_other")
                .and_then(|x| x.first())
                .and_then(|x| x.as_u64());
            match so.and_then(|o| id_map.get(&o).copied()) {
                Some(new_so) => sim.set_u64("significant_other", new_so),
                None => sim.remove("significant_other"),
            }
            if let Some(attrs) = sim.get_msg_mut("attributes") {
                if let Some(gen) = attrs.get_msg_mut("genealogy_tracker") {
                    if let Some(rels) = gen.fields.get_mut("family_relations") {
                        for r in rels.iter_mut() {
                            if let DynVal::Msg(rel) = r {
                                if let Some(old) = rel
                                    .fields
                                    .get("sim_id")
                                    .and_then(|x| x.first())
                                    .and_then(|x| x.as_u64())
                                {
                                    if let Some(&new) = id_map.get(&old) {
                                        rel.set_u64("sim_id", new);
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    let edited = encode_dyn_message(schema, &msg)?;
    let mut out = Vec::with_capacity(8 + edited.len() + payload.len() - 8 - len);
    out.extend_from_slice(&payload[0..4]);
    out.extend_from_slice(&(edited.len() as u32).to_le_bytes());
    out.extend_from_slice(&edited);
    out.extend_from_slice(&payload[8 + len..]);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::schema::schema;

    #[test]
    fn tray_metadata_encode_matches_fixture_shape() {
        let s = schema();
        let json: Value = serde_json::from_str(
            r#"{
                "type": "EXCHANGE_BLUEPRINT",
                "remoteId": "csZO/uMcRsOZhcG8ulHRyA==",
                "name": "Coffee & Arts",
                "creatorName": "Mikemont2",
                "favorites": 10,
                "downloads": 20,
                "metadata": {
                    "bpMetadata": {"sizeX": 30, "sizeZ": 20, "numThumbnails": 4},
                    "payloadsize": 123,
                    "version": 1
                }
            }"#,
        )
        .unwrap();
        let bytes = encode_json_message(s, "EA.Sims4.Network.TrayMetadata", &json).unwrap();
        assert!(!bytes.is_empty());
        let msg = decode_message(s, "EA.Sims4.Network.TrayMetadata", &bytes).unwrap();
        assert_eq!(
            msg.fields.get("name").unwrap().first().unwrap().as_u64(),
            None
        );
        match msg.fields.get("name").unwrap().first().unwrap() {
            DynVal::Str(v) => assert_eq!(v, "Coffee & Arts"),
            _ => panic!("name not str"),
        }
        assert_eq!(msg.fields.get("type").unwrap()[0].as_u64(), Some(2));
        // remote_id decodes back to the original 16 bytes
        match msg.fields.get("remote_id").unwrap().first().unwrap() {
            DynVal::Bytes(b) => {
                assert_eq!(b.len(), 16);
            }
            _ => panic!("remote_id not bytes"),
        }
        // repeated defaults present as zero-length (not encoded)
        let bp = msg
            .get_msg("metadata")
            .unwrap()
            .get_msg("bp_metadata")
            .unwrap();
        assert_eq!(bp.fields.get("size_x").unwrap()[0].as_u64(), Some(30));
    }

    #[test]
    fn family_data_remap() {
        let s = schema();
        // Build a minimal FamilyData with two sims and relations.
        let mut sim1 = DynMsg {
            full_name: "EA.Sims4.Network.SimData".into(),
            ..Default::default()
        };
        // Find the actual message type used by AccountFamilyData.sim.
        let acct = s
            .message("EA.Sims4.Network.AccountFamilyData")
            .expect("AccountFamilyData");
        let sim_type = acct.field("sim").unwrap().ty.clone();
        let sim_full = match s.resolve("EA.Sims4.Network.AccountFamilyData", &sim_type) {
            ResolvedType::Message(m) => m,
            _ => panic!("sim not message"),
        };
        sim1.full_name = sim_full;
        sim1.set_u64("sim_id", 100);
        let mut sim2 = sim1.clone();
        sim2.set_u64("sim_id", 101);
        sim2.set_u64("significant_other", 100);

        let mut account = DynMsg {
            full_name: "EA.Sims4.Network.AccountFamilyData".into(),
            ..Default::default()
        };
        account
            .fields
            .insert("sim".into(), vec![DynVal::Msg(sim1), DynVal::Msg(sim2)]);
        let mut family = DynMsg {
            full_name: "EA.Sims4.Network.FamilyData".into(),
            ..Default::default()
        };
        family
            .fields
            .insert("family_account".into(), vec![DynVal::Msg(account)]);
        let encoded = encode_dyn_message(s, &family).unwrap();
        let mut payload = vec![1, 0, 0, 0];
        payload.extend_from_slice(&(encoded.len() as u32).to_le_bytes());
        payload.extend_from_slice(&encoded);
        payload.extend_from_slice(&[0xde, 0xad]); // suffix
        let out = remap_household_payload(s, &payload, 5000).unwrap();
        let len2 = u32::from_le_bytes(out[4..8].try_into().unwrap()) as usize;
        let msg = decode_message(s, "EA.Sims4.Network.FamilyData", &out[8..8 + len2]).unwrap();
        let sims = &msg
            .get_msg("family_account")
            .unwrap()
            .fields
            .get("sim")
            .unwrap();
        let ids: Vec<Option<u64>> = sims
            .iter()
            .map(|v| match v {
                DynVal::Msg(m) => m.fields.get("sim_id").unwrap()[0].as_u64(),
                _ => None,
            })
            .collect();
        assert_eq!(ids, vec![Some(5001), Some(5002)]);
        match sims[1] {
            DynVal::Msg(ref m) => {
                assert_eq!(
                    m.fields.get("significant_other").unwrap()[0].as_u64(),
                    Some(5001)
                )
            }
            _ => panic!(),
        }
        assert_eq!(&out[out.len() - 2..], &[0xde, 0xad]);
    }

    #[test]
    fn base64_variants() {
        assert_eq!(b64_decode("csZO/uMcRsOZhcG8ulHRyA==").unwrap().len(), 16);
        assert_eq!(b64_decode("csZO_uMcRsOZhcG8ulHRyA==").unwrap().len(), 16);
        assert_eq!(b64_decode("YQ==").unwrap(), b"a");
        assert!(b64_decode("!!!").is_none());
    }
}
