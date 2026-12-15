use crate::protocol::{data_file_path, ClipboardContent, ClipboardItem};
use base64::{engine::general_purpose::STANDARD as B64, Engine as _};
use std::fs;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

const MAX_UNPINNED_ITEMS: usize = 25;
const MAX_IMAGE_DIM: usize = 360;

#[derive(Debug)]
pub struct HistoryStore {
    items: Vec<ClipboardItem>,
    next_id: u64,
    path: PathBuf,
}

impl HistoryStore {
    pub fn load() -> Self {
        let path = data_file_path();
        let items: Vec<ClipboardItem> = fs::read_to_string(&path)
            .ok()
            .and_then(|raw| serde_json::from_str(&raw).ok())
            .unwrap_or_default();

        let next_id = items.iter().map(|i| i.id).max().unwrap_or(0) + 1;
        Self {
            items,
            next_id,
            path,
        }
    }

    pub fn save(&self) {
        if let Some(parent) = self.path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        if let Ok(json) = serde_json::to_string(&self.items) {
            let _ = fs::write(&self.path, json);
        }
    }

    pub fn items(&self) -> &[ClipboardItem] {
        &self.items
    }

    pub fn get(&self, id: u64) -> Option<&ClipboardItem> {
        self.items.iter().find(|i| i.id == id)
    }

    /// Adds a text entry if non-empty. Returns true if history changed.
    pub fn push_text(&mut self, text: String) -> bool {
        if text.trim().is_empty() {
            return false;
        }
        let hash = fnv1a_64(text.as_bytes());
        self.push_entry(hash, ClipboardContent::Text(text))
    }

    /// Adds an image entry (downscaled for lightweight storage/UI). Returns true if history changed.
    pub fn push_image(&mut self, width: usize, height: usize, rgba: &[u8]) -> bool {
        if width == 0 || height == 0 || rgba.len() < width * height * 4 {
            return false;
        }
        let hash = fnv1a_64(rgba) ^ ((width as u64) << 32) ^ (height as u64);

        // Downscale large screenshots so memory & disk stay tiny.
        let (tw, th, thumb) = downscale_rgba(width, height, rgba, MAX_IMAGE_DIM);
        let rgba_base64 = B64.encode(&thumb);

        self.push_entry(
            hash,
            ClipboardContent::Image {
                width: tw,
                height: th,
                rgba_base64,
            },
        )
    }

    fn push_entry(&mut self, hash: u64, content: ClipboardContent) -> bool {
        // Ignore if already the top-most item.
        if let Some(first) = self.items.first() {
            if first.hash == hash {
                return false;
            }
        }

        let now = current_unix_secs();

        // If it already exists further down, promote it (preserving pinned state).
        let mut was_pinned = false;
        if let Some(pos) = self.items.iter().position(|i| i.hash == hash) {
            was_pinned = self.items[pos].pinned;
            self.items.remove(pos);
        }

        let id = self.next_id;
        self.next_id += 1;

        self.items.insert(
            0,
            ClipboardItem {
                id,
                hash,
                content,
                pinned: was_pinned,
                timestamp_secs: now,
            },
        );

        self.enforce_limit();
        self.save();
        true
    }

    pub fn toggle_pin(&mut self, id: u64) -> bool {
        if let Some(item) = self.items.iter_mut().find(|i| i.id == id) {
            item.pinned = !item.pinned;
            self.save();
            true
        } else {
            false
        }
    }

    pub fn delete(&mut self, id: u64) -> bool {
        let len_before = self.items.len();
        self.items.retain(|i| i.id != id);
        if self.items.len() != len_before {
            self.save();
            true
        } else {
            false
        }
    }

    pub fn clear_unpinned(&mut self) {
        self.items.retain(|i| i.pinned);
        self.save();
    }

    fn enforce_limit(&mut self) {
        let mut unpinned_count = 0usize;
        self.items.retain(|item| {
            if item.pinned {
                true
            } else {
                unpinned_count += 1;
                unpinned_count <= MAX_UNPINNED_ITEMS
            }
        });
    }
}

pub fn fnv1a_64(data: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf29ce484222325;
    for &b in data {
        hash ^= b as u64;
        hash = hash.wrapping_mul(0x100000001b3);
    }
    hash
}

fn current_unix_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Pure-Rust nearest-neighbor RGBA downscaler to keep image thumbnails lightweight.
fn downscale_rgba(w: usize, h: usize, src: &[u8], max_dim: usize) -> (usize, usize, Vec<u8>) {
    if w <= max_dim && h <= max_dim {
        return (w, h, src[..w * h * 4].to_vec());
    }
    let scale = (max_dim as f64 / w as f64).min(max_dim as f64 / h as f64);
    let nw = ((w as f64 * scale).round() as usize).max(1);
    let nh = ((h as f64 * scale).round() as usize).max(1);
    let mut dst = Vec::with_capacity(nw * nh * 4);

    for y in 0..nh {
        let sy = (y * h) / nh;
        for x in 0..nw {
            let sx = (x * w) / nw;
            let idx = (sy * w + sx) * 4;
            dst.extend_from_slice(&src[idx..idx + 4]);
        }
    }
    (nw, nh, dst)
}
