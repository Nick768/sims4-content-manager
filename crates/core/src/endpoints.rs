use serde::{Deserialize, Serialize};
use std::path::Path;

/// Alle EA-/Update-Endpunkte an einem Ort – als JSON überschreibbar.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Endpoints {
    pub list_url: String,
    pub filters_url: String,
    pub item_url: String,
    pub tray_item_url: String,
    pub data_item_url: String,
    pub image_url: String,
    pub update_url: String,
    pub user_agent: String,
    pub referer: String,
}

impl Default for Endpoints {
    fn default() -> Self {
        Self {
            list_url: "https://drop-api.ea.com/ugx/the-sims-4/list-items".into(),
            filters_url: "https://drop-api.ea.com/ugx/the-sims-4/filters".into(),
            item_url: "https://drop-api.ea.com/ugx/the-sims-4/item/{SLUG}".into(),
            tray_item_url: "https://thesims-api.ea.com/api/gallery/v1/sims/{UUID}".into(),
            data_item_url:
                "http://sims4cdn.ea.com/content-prod.ts4/prod/{FOLDER}/{GUID}.dat".into(),
            image_url:
                "https://athena.thesims.com/v2/images/{TYPE}/{FOLDER}/{GUID}/{INDEX}.jpg".into(),
            update_url: "https://api.github.com/repos/Nick768/sims4-content-manager/releases/latest"
                .into(),
            user_agent: "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/130 Safari/537.36".into(),
            referer: "https://www.ea.com/".into(),
        }
    }
}

fn merge(base: &mut serde_json::Value, over: &serde_json::Value) {
    match (base, over) {
        (serde_json::Value::Object(b), serde_json::Value::Object(o)) => {
            for (k, v) in o {
                match b.get_mut(k) {
                    Some(existing) => merge(existing, v),
                    None => {
                        b.insert(k.clone(), v.clone());
                    }
                }
            }
        }
        (b, o) => *b = o.clone(),
    }
}

impl Endpoints {
    /// Lädt `data/endpoints.json`, falls vorhanden (nur Overrides), sonst Defaults.
    pub fn load(data_dir: &Path) -> Self {
        let mut value = serde_json::to_value(Self::default()).unwrap_or_default();
        let path = data_dir.join("endpoints.json");
        if let Ok(text) = std::fs::read_to_string(path) {
            if let Ok(over) = serde_json::from_str::<serde_json::Value>(&text) {
                merge(&mut value, &over);
            }
        }
        serde_json::from_value(value).unwrap_or_default()
    }

    pub fn data_url(&self, folder: &str, guid: &str) -> String {
        self.data_item_url
            .replace("{FOLDER}", folder)
            .replace("{GUID}", guid)
    }

    pub fn image_url(&self, type_index: u32, folder: &str, guid: &str, index: usize) -> String {
        self.image_url
            .replace("{TYPE}", &type_index.to_string())
            .replace("{FOLDER}", folder)
            .replace("{GUID}", guid)
            .replace("{INDEX}", &format!("{index:02}"))
    }
}
