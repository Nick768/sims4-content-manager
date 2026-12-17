use sims4cm_core::endpoints::Endpoints;
use sims4cm_core::http::HttpClient;
use sims4cm_gallery::{fetch, schema};

fn main() {
    let http = HttpClient::new(Endpoints::default());
    let schema = schema::schema();
    for slug in std::env::args().skip(1) {
        match fetch::download_item(&http, schema, &slug) {
            Ok(item) => {
                println!(
                    "OK type={} title={:?} author={:?} files={} missing_imgs={}",
                    item.item_type,
                    item.title,
                    item.author,
                    item.files.len(),
                    item.missing_images
                );
                for f in &item.files {
                    println!("  {} {} bytes", f.name, f.data.len());
                }
                let dir = std::path::PathBuf::from("/tmp/dl_test")
                    .join(&item.slug.replace(|c: char| !c.is_ascii_alphanumeric(), "_"));
                std::fs::create_dir_all(&dir).unwrap();
                for f in &item.files {
                    std::fs::write(dir.join(&f.name), &f.data).unwrap();
                }
                println!("  saved to {}", dir.display());
            }
            Err(e) => println!("ERR {}: {}", e.code.as_str(), e.report_text()),
        }
    }
}
