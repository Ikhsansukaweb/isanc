use std::collections::HashMap;
use std::sync::Arc;

#[derive(Debug, Clone)]
pub struct SkinEntry {
    pub width: u32,
    pub height: u32,
    pub rgba: Arc<Vec<u8>>,
    pub hash: String,
    pub updated_at_ms: i64,
}

#[derive(Default)]
pub struct SkinStore {
    by_name: HashMap<String, SkinEntry>,
    by_uuid: HashMap<String, SkinEntry>,
    default_steve: Option<SkinEntry>,
}

impl SkinStore {
    pub fn new() -> Self {
        let mut s = Self::default();
        s.default_steve = Some(build_classic_steve_entry());
        s
    }

    pub fn default_steve(&self) -> SkinEntry {
        self.default_steve
            .clone()
            .unwrap_or_else(build_classic_steve_entry)
    }

    /// Insert a player's skin. Handles 64x64, 64x32, 128x128 (downsampled to 64x64),
    /// and rejects Bedrock Persona 256x256 atlases cleanly by falling back to Classic Steve.
    pub fn upsert(
        &mut self,
        username: Option<&str>,
        uuid: Option<&str>,
        width: u32,
        height: u32,
        raw_rgba: &[u8],
        is_persona: bool,
    ) -> String {
        let entry = if is_persona
            || width == 0
            || height == 0
            || raw_rgba.len() < (width as usize * height as usize * 4)
            || width > 128
            || height > 128
        {
            self.default_steve()
        } else if width == 128 && height == 128 {
            let ds = downsample_rgba_2x(raw_rgba, 128, 128);
            let hash = fnv1a_hex(&ds);
            SkinEntry {
                width: 64,
                height: 64,
                rgba: Arc::new(ds),
                hash,
                updated_at_ms: chrono::Utc::now().timestamp_millis(),
            }
        } else if width == 128 && height == 64 {
            let ds = downsample_rgba_2x(raw_rgba, 128, 64);
            let hash = fnv1a_hex(&ds);
            SkinEntry {
                width: 64,
                height: 32,
                rgba: Arc::new(ds),
                hash,
                updated_at_ms: chrono::Utc::now().timestamp_millis(),
            }
        } else if (width == 64 && (height == 64 || height == 32)) || (width <= 64 && height <= 64) {
            let need = (width * height * 4) as usize;
            let buf = raw_rgba[..need].to_vec();
            let hash = fnv1a_hex(&buf);
            SkinEntry {
                width,
                height,
                rgba: Arc::new(buf),
                hash,
                updated_at_ms: chrono::Utc::now().timestamp_millis(),
            }
        } else {
            self.default_steve()
        };

        let hash = entry.hash.clone();
        if let Some(nm) = username {
            let key = nm.trim().to_ascii_lowercase();
            if !key.is_empty() {
                self.by_name.insert(key.clone(), entry.clone());
                let stripped = key.trim_start_matches('.').to_string();
                if !stripped.is_empty() && stripped != key {
                    self.by_name.insert(stripped, entry.clone());
                }
            }
        }
        if let Some(u) = uuid {
            let key = u.trim().to_ascii_lowercase();
            if !key.is_empty() {
                self.by_uuid.insert(key, entry);
            }
        }
        if self.by_name.len() > 256 {
            let keys: Vec<String> = self.by_name.keys().take(64).cloned().collect();
            for k in keys {
                self.by_name.remove(&k);
            }
        }
        hash
    }

    pub fn ensure_bot_default(&mut self, username: &str, uuid: Option<&str>) -> String {
        let key = username.trim().to_ascii_lowercase();
        if let Some(e) = self.by_name.get(&key) {
            return e.hash.clone();
        }
        let steve = self.default_steve();
        let hash = steve.hash.clone();
        if !key.is_empty() {
            self.by_name.insert(key, steve.clone());
        }
        if let Some(u) = uuid {
            let uk = u.trim().to_ascii_lowercase();
            if !uk.is_empty() {
                self.by_uuid.insert(uk, steve);
            }
        }
        hash
    }

    pub fn get(&self, username: Option<&str>, uuid: Option<&str>) -> Option<&SkinEntry> {
        if let Some(u) = uuid {
            let uk = u.trim().to_ascii_lowercase();
            if !uk.is_empty() {
                if let Some(e) = self.by_uuid.get(&uk) {
                    return Some(e);
                }
            }
        }
        if let Some(nm) = username {
            let nk = nm.trim().to_ascii_lowercase();
            if !nk.is_empty() {
                if let Some(e) = self.by_name.get(&nk) {
                    return Some(e);
                }
                let stripped = nk.trim_start_matches('.');
                if !stripped.is_empty() {
                    if let Some(e) = self.by_name.get(stripped) {
                        return Some(e);
                    }
                }
            }
        }
        None
    }

    pub fn get_hash(&self, username: Option<&str>, uuid: Option<&str>) -> String {
        self.get(username, uuid)
            .map(|e| e.hash.clone())
            .unwrap_or_default()
    }
}

fn downsample_rgba_2x(src: &[u8], w: u32, h: u32) -> Vec<u8> {
    let nw = w / 2;
    let nh = h / 2;
    let mut dst = vec![0u8; (nw * nh * 4) as usize];
    for y in 0..nh {
        for x in 0..nw {
            let mut sum = [0u32; 4];
            for dy in 0..2 {
                for dx in 0..2 {
                    let idx = (((y * 2 + dy) * w + (x * 2 + dx)) * 4) as usize;
                    for c in 0..4 {
                        sum[c] += src[idx + c] as u32;
                    }
                }
            }
            let out_idx = ((y * nw + x) * 4) as usize;
            for c in 0..4 {
                dst[out_idx + c] = (sum[c] / 4) as u8;
            }
        }
    }
    dst
}

pub fn fnv1a_hex(data: &[u8]) -> String {
    let mut h: u32 = 0x811c9dc5;
    for &b in data {
        h ^= b as u32;
        h = h.wrapping_mul(0x01000193);
    }
    format!("{:08x}", h)
}

pub fn classic_steve_skin_rgba_64() -> Vec<u8> {
    build_classic_steve_entry().rgba.as_ref().clone()
}

pub fn build_classic_steve_entry() -> SkinEntry {
    let mut px = vec![0u8; 64 * 64 * 4];
    let mut fill = |x0: u32, y0: u32, w: u32, h: u32, rgba: [u8; 4]| {
        for y in y0..(y0 + h).min(64) {
            for x in x0..(x0 + w).min(64) {
                let idx = ((y * 64 + x) * 4) as usize;
                px[idx..idx + 4].copy_from_slice(&rgba);
            }
        }
    };

    let skin = [0xC6, 0x96, 0x74, 0xFF];
    let skin_dark = [0xAD, 0x7A, 0x59, 0xFF];
    let hair = [0x3B, 0x26, 0x16, 0xFF];
    let eye_white = [0xFF, 0xFF, 0xFF, 0xFF];
    let eye_iris = [0x4B, 0x3F, 0x99, 0xFF];
    let mouth = [0x7A, 0x4A, 0x35, 0xFF];
    let shirt = [0x14, 0xA2, 0xB8, 0xFF];
    let shirt_dark = [0x0E, 0x82, 0x95, 0xFF];
    let pants = [0x38, 0x3B, 0x7A, 0xFF];
    let shoe = [0x4D, 0x4D, 0x52, 0xFF];

    // Head base (0..32, 0..16)
    fill(0, 8, 32, 8, skin);
    fill(8, 0, 8, 8, hair); // top
    fill(16, 0, 8, 8, skin_dark); // bottom
    fill(0, 8, 8, 3, hair); // right side hair
    fill(16, 8, 8, 3, hair); // left side hair
    fill(24, 8, 8, 8, hair); // back hair
    // Face (8..16, 8..16)
    fill(8, 8, 8, 2, hair);
    fill(8, 10, 1, 1, hair);
    fill(15, 10, 1, 1, hair);
    fill(9, 12, 1, 1, eye_white);
    fill(10, 12, 1, 1, eye_iris);
    fill(13, 12, 1, 1, eye_iris);
    fill(14, 12, 1, 1, eye_white);
    fill(11, 13, 2, 1, skin_dark); // nose
    fill(10, 14, 4, 2, mouth); // beard/mouth

    // Body (16..40, 16..32)
    fill(16, 16, 24, 16, shirt);
    fill(20, 20, 8, 2, shirt_dark);

    // Right arm (40..56, 16..32) & Left arm (32..48, 48..64)
    fill(40, 16, 16, 8, shirt);
    fill(40, 24, 16, 8, skin);
    fill(32, 48, 16, 8, shirt);
    fill(32, 56, 16, 8, skin);

    // Right leg (0..16, 16..32) & Left leg (16..32, 48..64)
    fill(0, 16, 16, 13, pants);
    fill(0, 29, 16, 3, shoe);
    fill(16, 48, 16, 13, pants);
    fill(16, 61, 16, 3, shoe);

    let hash = fnv1a_hex(&px);
    SkinEntry {
        width: 64,
        height: 64,
        rgba: Arc::new(px),
        hash,
        updated_at_ms: 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steve_and_persona_fallback_work() {
        let mut store = SkinStore::new();
        let steve_hash = store.default_steve().hash;
        assert_eq!(steve_hash.len(), 8);
        // Persona 256x256 must fall back cleanly to Steve 64x64
        let big = vec![0u8; 256 * 256 * 4];
        let h = store.upsert(Some("Bot1"), None, 256, 256, &big, true);
        assert_eq!(h, steve_hash);
        let entry = store.get(Some("bot1"), None).unwrap();
        assert_eq!(entry.width, 64);
        assert_eq!(entry.height, 64);
    }
}
