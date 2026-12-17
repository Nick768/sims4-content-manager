//! Serde models for the EA Gallery API responses.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GallerySummary {
    #[serde(default)]
    pub slug: String,
    #[serde(default)]
    pub name: String,
    #[serde(rename = "type", default)]
    pub item_type: String,
    #[serde(default)]
    pub thumbnail_url: Option<String>,
    #[serde(default)]
    pub downloads_count: u64,
    #[serde(default)]
    pub favourites_count: u64,
    #[serde(default)]
    pub creator_id: String,
    #[serde(default)]
    pub creator_name: String,
    #[serde(default)]
    pub creator_avatar_url: Option<String>,
}

impl GallerySummary {
    pub fn type_label(&self) -> &'static str {
        type_label(&self.item_type)
    }
}

pub fn type_label(t: &str) -> &'static str {
    match t {
        "household" => "Haushalt",
        "lot" => "Grundstück",
        "room" => "Raum",
        _ => "Objekt",
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GalleryCreator {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub username: String,
    #[serde(rename = "avatarUrl", default)]
    pub avatar_url: Option<String>,
    #[serde(rename = "creationsCount", default)]
    pub creations_count: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RequiredPack {
    #[serde(rename = "packCode", default)]
    pub pack_code: String,
    #[serde(rename = "addonSlug", default)]
    pub addon_slug: Option<String>,
    #[serde(rename = "displayName", default)]
    pub display_name: String,
    #[serde(rename = "imageUrl", default)]
    pub image_url: Option<String>,
    #[serde(rename = "packType", default)]
    pub pack_type: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GalleryItemDetail {
    #[serde(default)]
    pub slug: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(rename = "type", default)]
    pub item_type: String,
    #[serde(default)]
    pub comments_count: u64,
    #[serde(default)]
    pub downloads_count: u64,
    #[serde(default)]
    pub creator: Option<GalleryCreator>,
    #[serde(default)]
    pub images: Vec<String>,
    #[serde(default)]
    pub type_details: Option<serde_json::Value>,
    #[serde(default)]
    pub favourites_count: u64,
    #[serde(default)]
    pub required_packs: Vec<RequiredPack>,
}

impl GalleryItemDetail {
    pub fn type_label(&self) -> &'static str {
        type_label(&self.item_type)
    }
}

#[derive(Debug, Clone)]
pub struct SearchResult {
    pub items: Vec<GallerySummary>,
    pub has_next: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GalleryFilterOption {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GalleryPackInfo {
    #[serde(default)]
    pub pack_code: String,
    #[serde(default)]
    pub display_name: String,
    #[serde(default)]
    pub pack_type: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GalleryFilters {
    #[serde(default)]
    pub categories: Vec<GalleryFilterOption>,
    #[serde(default)]
    pub sort_options: Vec<GalleryFilterOption>,
    #[serde(default)]
    pub packs: Vec<GalleryPackInfo>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum GalleryLink {
    Item(String),
    Creator(String),
    Hashtag(String),
    Search(String),
}

/// Erkennt Galerie-Links (Item, Ersteller, Hashtag) oder einen nackten Slug.
pub fn parse_gallery_input(input: &str) -> Result<GalleryLink, String> {
    let raw = input.trim();
    if raw.is_empty() {
        return Err("Bitte einen Link oder eine Galerie-ID eingeben.".into());
    }
    if raw.starts_with("http://") || raw.starts_with("https://") {
        let without_scheme = raw.splitn(2, "://").nth(1).unwrap_or(raw);
        let path_and_query = without_scheme.split_once('/').map(|x| x.1).unwrap_or("");
        let (path, query) = path_and_query
            .split_once('?')
            .unwrap_or((path_and_query, ""));
        let lower = path.to_ascii_lowercase();
        if let Some(pos) = lower.find("/gallery/item/") {
            let seg = &path[pos + "/gallery/item/".len()..];
            let seg = seg.split(['/', '#']).next().unwrap_or("");
            let slug = percent_decode(seg);
            if slug.is_empty() {
                return Err("Der Galerie-Link enthält keine Objekt-ID.".into());
            }
            return Ok(GalleryLink::Item(slug));
        }
        if let Some(pos) = lower.find("/gallery/hashtag/") {
            let seg = &path[pos + "/gallery/hashtag/".len()..];
            let tag = percent_decode(seg.split(['/', '#']).next().unwrap_or(""));
            if !tag.is_empty() {
                return Ok(GalleryLink::Hashtag(tag));
            }
        }
        if let Some(pos) = lower
            .find("/gallery/user/")
            .or_else(|| lower.find("/gallery/creator/"))
        {
            let off = if lower[pos..].starts_with("/gallery/user/") {
                "/gallery/user/".len()
            } else {
                "/gallery/creator/".len()
            };
            let seg = &path[pos + off..];
            let who = percent_decode(seg.split(['/', '#']).next().unwrap_or(""));
            if !who.is_empty() {
                return Ok(GalleryLink::Creator(who));
            }
        }
        for kv in query.split('&') {
            let (k, v) = kv.split_once('=').unwrap_or((kv, ""));
            let kl = k.to_ascii_lowercase();
            let v = percent_decode(v);
            if !v.is_empty() && (kl == "item" || kl == "slug" || kl == "id") {
                return Ok(GalleryLink::Item(v));
            }
            if !v.is_empty() && kl == "hashtag" {
                return Ok(GalleryLink::Hashtag(v));
            }
        }
        // Search link with ?search=
        for kv in query.split('&') {
            let (k, v) = kv.split_once('=').unwrap_or((kv, ""));
            if k.eq_ignore_ascii_case("search") && !v.is_empty() {
                return Ok(GalleryLink::Search(percent_decode(v)));
            }
        }
        return Err("Diesen Link erkenne ich nicht. Unterstützt werden Links zu einem Galerie-Objekt, einer Hashtag-Seite oder einem Ersteller.".into());
    }
    // Naked slug: base64 (may include + / =) or GUID.
    let looks_slug = raw.len() >= 8
        && raw
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "+/=_-".contains(c));
    if looks_slug {
        Ok(GalleryLink::Item(raw.to_string()))
    } else if raw.starts_with('#') && raw.len() > 1 {
        Ok(GalleryLink::Hashtag(raw[1..].to_string()))
    } else {
        Ok(GalleryLink::Search(raw.to_string()))
    }
}

fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let (Some(a), Some(b)) = (hexval(bytes[i + 1]), hexval(bytes[i + 2])) {
                out.push(a * 16 + b);
                i += 3;
                continue;
            }
        }
        if bytes[i] == b'+' {
            out.push(b' ');
        } else {
            out.push(bytes[i]);
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).to_string()
}

fn hexval(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_gallery_links() {
        assert!(
            matches!(parse_gallery_input("https://www.ea.com/de/games/the-sims/the-sims-4/gallery/item/aQMmuKtSQgqAptgX6kOgoQ%3D%3D").unwrap(), GalleryLink::Item(s) if s == "aQMmuKtSQgqAptgX6kOgoQ==")
        );
        assert!(
            matches!(parse_gallery_input("https://www.ea.com/games/the-sims/the-sims-4/gallery/item/kg6jZCJjTaa86uCUk%2Bmy4Q%3D%3D").unwrap(), GalleryLink::Item(s) if s == "kg6jZCJjTaa86uCUk+my4Q==")
        );
        assert!(
            matches!(parse_gallery_input("https://www.ea.com/de/games/the-sims/the-sims-4/gallery/hashtag/weihnachten").unwrap(), GalleryLink::Hashtag(s) if s == "weihnachten")
        );
        assert!(
            matches!(parse_gallery_input("https://www.ea.com/de/games/the-sims/the-sims-4/gallery/user/abc123").unwrap(), GalleryLink::Creator(s) if s == "abc123")
        );
        assert!(
            matches!(parse_gallery_input("#cozy").unwrap(), GalleryLink::Hashtag(s) if s == "cozy")
        );
        assert!(
            matches!(parse_gallery_input("aQMmuKtSQgqAptgX6kOgoQ==").unwrap(), GalleryLink::Item(s) if s == "aQMmuKtSQgqAptgX6kOgoQ==")
        );
        assert!(
            matches!(parse_gallery_input("Christmas Cafe").unwrap(), GalleryLink::Search(s) if s == "Christmas Cafe")
        );
        assert!(parse_gallery_input("https://example.com/foo").is_err());
    }
}
