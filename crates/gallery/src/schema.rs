//! Runtime protobuf schema built from EA's protobufjs JSON descriptor
//! (`bundle.min.json`). We only need a small subset of protobuf: encode
//! TrayMetadata from JSON and decode/encode FamilyData.

use std::collections::HashMap;
use std::sync::OnceLock;

const SCHEMA_JSON: &str = include_str!("../data/bundle.min.json");

#[derive(Debug, Clone)]
pub struct FieldDef {
    pub name: String,
    pub id: u32,
    pub ty: String,
    pub repeated: bool,
    pub required: bool,
}

#[derive(Debug, Clone)]
pub struct MessageDef {
    pub full_name: String,
    pub fields: Vec<FieldDef>,
    pub by_name: HashMap<String, usize>,
    pub by_id: HashMap<u32, usize>,
}

impl MessageDef {
    pub fn field(&self, name: &str) -> Option<&FieldDef> {
        self.by_name.get(name).map(|&i| &self.fields[i])
    }
}

#[derive(Debug, Clone, Default)]
pub struct EnumDef {
    pub values: HashMap<String, i32>,
}

#[derive(Debug, Clone, Default)]
pub struct Schema {
    pub messages: HashMap<String, MessageDef>,
    pub enums: HashMap<String, EnumDef>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ResolvedType {
    Scalar(String),
    Message(String),
    Enum(String),
}

static SCHEMA: OnceLock<Schema> = OnceLock::new();

pub fn schema() -> &'static Schema {
    SCHEMA.get_or_init(|| {
        let root: serde_json::Value =
            serde_json::from_str(SCHEMA_JSON).expect("embedded protobuf schema is valid JSON");
        let mut s = Schema::default();
        s.walk(&root, &mut Vec::new());
        s
    })
}

pub fn scalar_wire_type(ty: &str) -> Option<WireType> {
    Some(match ty {
        "double" | "fixed64" | "sfixed64" => WireType::I64,
        "float" | "fixed32" | "sfixed32" => WireType::I32,
        "int32" | "int64" | "uint32" | "uint64" | "sint32" | "sint64" | "bool" | "enum" => {
            WireType::Varint
        }
        "string" | "bytes" => WireType::Len,
        _ => return None,
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WireType {
    Varint = 0,
    I64 = 1,
    Len = 2,
    I32 = 5,
}

pub fn is_long_type(ty: &str) -> bool {
    matches!(ty, "sint64" | "uint64" | "int64" | "sfixed64" | "fixed64")
}

pub fn is_int32_type(ty: &str) -> bool {
    matches!(ty, "uint32" | "int32" | "sint32" | "fixed32" | "sfixed32")
}

pub fn is_float_type(ty: &str) -> bool {
    matches!(ty, "float" | "double")
}

impl Schema {
    fn walk(&mut self, node: &serde_json::Value, scope: &mut Vec<String>) {
        if let Some(enums) = node.get("enums").and_then(|v| v.as_object()) {
            for (name, e) in enums {
                let mut path = scope.clone();
                path.push(name.clone());
                let full = path.join(".");
                let mut def = EnumDef::default();
                if let Some(values) = e.get("values").and_then(|v| v.as_object()) {
                    for (vn, vv) in values {
                        if let Some(n) = vv.as_i64() {
                            def.values.insert(vn.clone(), n as i32);
                        }
                    }
                }
                self.enums.insert(full, def);
            }
        }
        if let Some(nested) = node.get("nested").and_then(|v| v.as_object()) {
            for (name, child) in nested {
                scope.push(name.clone());
                // protobufjs JSON puts enums either under "enums" or as a
                // nested node with only "values".
                if let Some(values) = child.get("values").and_then(|v| v.as_object()) {
                    if child.get("fields").is_none() {
                        let full = scope.join(".");
                        let mut def = EnumDef::default();
                        for (vn, vv) in values {
                            if let Some(n) = vv.as_i64() {
                                def.values.insert(vn.clone(), n as i32);
                            }
                        }
                        self.enums.insert(full, def);
                    }
                }
                if child.get("fields").is_some() || child.get("values").is_none() {
                    let full = scope.join(".");
                    if !child.get("values").is_some() {
                        let mut fields = Vec::new();
                        if let Some(fmap) = child.get("fields").and_then(|v| v.as_object()) {
                            for (fname, f) in fmap {
                                let id = f.get("id").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
                                let ty = f
                                    .get("type")
                                    .and_then(|v| v.as_str())
                                    .unwrap_or("")
                                    .to_string();
                                let rule = f.get("rule").and_then(|v| v.as_str()).unwrap_or("");
                                fields.push(FieldDef {
                                    name: fname.clone(),
                                    id,
                                    ty,
                                    repeated: rule == "repeated",
                                    required: rule == "required",
                                });
                            }
                        }
                        if !self.messages.contains_key(&full) {
                            let mut by_name = HashMap::new();
                            let mut by_id = HashMap::new();
                            for (i, fd) in fields.iter().enumerate() {
                                by_name.insert(fd.name.clone(), i);
                                by_id.insert(fd.id, i);
                            }
                            fields.sort_by_key(|f| f.id);
                            // Rebuild maps after sorting.
                            by_name.clear();
                            by_id.clear();
                            for (i, fd) in fields.iter().enumerate() {
                                by_name.insert(fd.name.clone(), i);
                                by_id.insert(fd.id, i);
                            }
                            self.messages.insert(
                                full.clone(),
                                MessageDef {
                                    full_name: full.clone(),
                                    fields,
                                    by_name,
                                    by_id,
                                },
                            );
                        }
                    }
                }
                self.walk(child, scope);
                scope.pop();
            }
        }
    }

    pub fn message(&self, full_name: &str) -> Option<&MessageDef> {
        self.messages.get(full_name)
    }

    /// Resolve a field type name relative to a message scope, following
    /// protobuf scoping rules (innermost scope first).
    pub fn resolve(&self, scope: &str, ty: &str) -> ResolvedType {
        if scalar_wire_type(ty).is_some() {
            return ResolvedType::Scalar(ty.to_string());
        }
        let name = ty.trim_start_matches('.');
        let mut scopes: Vec<&str> = Vec::new();
        let mut s = scope;
        loop {
            scopes.push(s);
            match s.rfind('.') {
                Some(i) => s = &s[..i],
                None => break,
            }
        }
        for sc in scopes {
            let candidate = if sc.is_empty() {
                name.to_string()
            } else {
                format!("{sc}.{name}")
            };
            if self.messages.contains_key(&candidate) {
                return ResolvedType::Message(candidate);
            }
            if self.enums.contains_key(&candidate) {
                return ResolvedType::Enum(candidate);
            }
        }
        if self.messages.contains_key(name) {
            ResolvedType::Message(name.to_string())
        } else if self.enums.contains_key(name) {
            ResolvedType::Enum(name.to_string())
        } else {
            // Unknown type: treat as message named after field type (the data
            // will then fail encoding if it actually carries a value).
            ResolvedType::Message(name.to_string())
        }
    }

    pub fn enum_value(&self, scope: &str, ty: &str, name: &str) -> Option<i32> {
        if let ResolvedType::Enum(full) = self.resolve(scope, ty) {
            self.enums
                .get(&full)
                .and_then(|e| e.values.get(name.split('.').last().unwrap_or(name)))
                .copied()
        } else {
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loads_expected_messages() {
        let s = schema();
        let tray = s
            .message("EA.Sims4.Network.TrayMetadata")
            .expect("TrayMetadata");
        assert_eq!(tray.field("remote_id").unwrap().id, 3);
        assert_eq!(tray.field("metadata").unwrap().ty, "SpecificData");
        assert!(s.message("EA.Sims4.Network.FamilyData").is_some());
        assert!(s
            .message("EA.Sims4.Network.TrayMetadata.SpecificData")
            .is_some());
        assert!(matches!(
            s.resolve("EA.Sims4.Network.TrayMetadata", "SpecificData"),
            ResolvedType::Message(_)
        ));
        assert_eq!(
            s.enum_value(
                "EA.Sims4.Network.TrayMetadata",
                "ExchangeItemTypes",
                "EXCHANGE_BLUEPRINT"
            ),
            Some(2)
        );
    }
}
