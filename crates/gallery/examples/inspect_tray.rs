use sims4cm_gallery::{protobuf, schema};
fn main() {
    let schema = schema::schema();
    for path in std::env::args().skip(1) {
        let b = std::fs::read(&path).unwrap();
        let len = u32::from_le_bytes(b[4..8].try_into().unwrap()) as usize;
        match protobuf::decode_message(schema, "EA.Sims4.Network.TrayMetadata", &b[8..8 + len]) {
            Ok(m) => println!("=== {}\n{:#?}", path, m),
            Err(e) => println!("ERR {}: {}", path, e),
        }
    }
}
