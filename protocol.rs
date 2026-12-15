use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub enum ClipboardContent {
    Text(String),
    Image {
        width: usize,
        height: usize,
        /// Base64-encoded RGBA8 pixel data (4 bytes per pixel).
        rgba_base64: String,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ClipboardItem {
    pub id: u64,
    pub hash: u64,
    pub content: ClipboardContent,
    pub pinned: bool,
    pub timestamp_secs: u64,
}

#[derive(Debug, Serialize, Deserialize)]
pub enum Request {
    Ping,
    GetHistory,
    SelectItem(u64),
    TogglePin(u64),
    DeleteItem(u64),
    ClearUnpinned,
}

#[derive(Debug, Serialize, Deserialize)]
pub enum Response {
    Pong,
    History(Vec<ClipboardItem>),
    Ok,
    Error(String),
}

pub fn socket_path() -> PathBuf {
    if let Some(runtime_dir) = std::env::var_os("XDG_RUNTIME_DIR") {
        PathBuf::from(runtime_dir).join("winclip.sock")
    } else {
        let uid = std::env::var("UID").unwrap_or_else(|_| "1000".to_string());
        PathBuf::from(format!("/tmp/winclip-{}.sock", uid))
    }
}

pub fn ui_socket_path() -> PathBuf {
    if let Some(runtime_dir) = std::env::var_os("XDG_RUNTIME_DIR") {
        PathBuf::from(runtime_dir).join("winclip-ui.sock")
    } else {
        let uid = std::env::var("UID").unwrap_or_else(|_| "1000".to_string());
        PathBuf::from(format!("/tmp/winclip-ui-{}.sock", uid))
    }
}

pub fn data_file_path() -> PathBuf {
    let base = if let Some(xdg) = std::env::var_os("XDG_DATA_HOME") {
        PathBuf::from(xdg)
    } else if let Some(home) = std::env::var_os("HOME") {
        PathBuf::from(home).join(".local/share")
    } else {
        PathBuf::from("/tmp")
    };
    base.join("winclip").join("history.json")
}
