use crate::protocol::{socket_path, ClipboardContent, Request, Response};
use crate::store::{fnv1a_64, HistoryStore};
use arboard::{Clipboard, ImageData};
use base64::{engine::general_purpose::STANDARD as B64, Engine as _};
use std::borrow::Cow;
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

pub fn run_daemon() -> Result<(), Box<dyn std::error::Error>> {
    let sock = socket_path();
    if sock.exists() {
        // Check if another daemon is already alive.
        if UnixStream::connect(&sock).is_ok() {
            return Err("winclip daemon is already running".into());
        }
        let _ = fs::remove_file(&sock);
    }

    let listener = UnixListener::bind(&sock)?;
    let store = Arc::new(Mutex::new(HistoryStore::load()));
    let last_seen_hash = Arc::new(Mutex::new(0u64));

    // Spawn clipboard polling thread (low-overhead 300ms poll).
    let poll_store = Arc::clone(&store);
    let poll_hash = Arc::clone(&last_seen_hash);
    thread::spawn(move || {
        let mut clipboard = match Clipboard::new() {
            Ok(cb) => cb,
            Err(e) => {
                eprintln!("winclip daemon: failed to open clipboard: {e}");
                return;
            }
        };

        loop {
            if let Ok(text) = clipboard.get_text() {
                let h = fnv1a_64(text.as_bytes());
                let mut prev = poll_hash.lock().unwrap();
                if *prev != h {
                    *prev = h;
                    drop(prev);
                    poll_store.lock().unwrap().push_text(text);
                }
            } else if let Ok(img) = clipboard.get_image() {
                let h = fnv1a_64(&img.bytes)
                    ^ ((img.width as u64) << 32)
                    ^ (img.height as u64);
                let mut prev = poll_hash.lock().unwrap();
                if *prev != h {
                    *prev = h;
                    drop(prev);
                    poll_store
                        .lock()
                        .unwrap()
                        .push_image(img.width, img.height, &img.bytes);
                }
            }
            thread::sleep(Duration::from_millis(300));
        }
    });

    // Handle IPC clients.
    for stream in listener.incoming() {
        match stream {
            Ok(stream) => {
                let st = Arc::clone(&store);
                let lh = Arc::clone(&last_seen_hash);
                thread::spawn(move || handle_client(stream, st, lh));
            }
            Err(e) => eprintln!("winclip daemon: accept error: {e}"),
        }
    }

    Ok(())
}

fn handle_client(
    mut stream: UnixStream,
    store: Arc<Mutex<HistoryStore>>,
    last_seen_hash: Arc<Mutex<u64>>,
) {
    let mut reader = BufReader::new(match stream.try_clone() {
        Ok(s) => s,
        Err(_) => return,
    });
    let mut line = String::new();
    if reader.read_line(&mut line).is_err() || line.trim().is_empty() {
        return;
    }

    let req: Request = match serde_json::from_str(&line) {
        Ok(r) => r,
        Err(e) => {
            send_response(&mut stream, &Response::Error(e.to_string()));
            return;
        }
    };

    let resp = match req {
        Request::Ping => Response::Pong,
        Request::GetHistory => {
            let guard = store.lock().unwrap();
            Response::History(guard.items().to_vec())
        }
        Request::TogglePin(id) => {
            let mut guard = store.lock().unwrap();
            if guard.toggle_pin(id) {
                Response::Ok
            } else {
                Response::Error("Item not found".into())
            }
        }
        Request::DeleteItem(id) => {
            let mut guard = store.lock().unwrap();
            if guard.delete(id) {
                Response::Ok
            } else {
                Response::Error("Item not found".into())
            }
        }
        Request::ClearUnpinned => {
            store.lock().unwrap().clear_unpinned();
            Response::Ok
        }
        Request::SelectItem(id) => {
            let item = store.lock().unwrap().get(id).cloned();
            match item {
                Some(entry) => match set_clipboard(&entry.content, &last_seen_hash) {
                    Ok(()) => Response::Ok,
                    Err(e) => Response::Error(e),
                },
                None => Response::Error("Item not found".into()),
            }
        }
    };

    send_response(&mut stream, &resp);
}

fn set_clipboard(
    content: &ClipboardContent,
    last_seen_hash: &Arc<Mutex<u64>>,
) -> Result<(), String> {
    let mut cb = Clipboard::new().map_err(|e| e.to_string())?;
    match content {
        ClipboardContent::Text(text) => {
            *last_seen_hash.lock().unwrap() = fnv1a_64(text.as_bytes());
            cb.set_text(text.clone()).map_err(|e| e.to_string())?;
        }
        ClipboardContent::Image {
            width,
            height,
            rgba_base64,
        } => {
            let bytes = B64.decode(rgba_base64).map_err(|e| e.to_string())?;
            let h = fnv1a_64(&bytes) ^ ((*width as u64) << 32) ^ (*height as u64);
            *last_seen_hash.lock().unwrap() = h;
            cb.set_image(ImageData {
                width: *width,
                height: *height,
                bytes: Cow::Owned(bytes),
            })
            .map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}

fn send_response(stream: &mut UnixStream, resp: &Response) {
    if let Ok(mut json) = serde_json::to_string(resp) {
        json.push('\n');
        let _ = stream.write_all(json.as_bytes());
        let _ = stream.flush();
    }
}

pub fn send_request(req: &Request) -> Result<Response, String> {
    let sock = socket_path();
    let mut stream = UnixStream::connect(&sock)
        .map_err(|_| "Cannot connect to winclip daemon. Start it with: winclip daemon".to_string())?;
    let mut json = serde_json::to_string(req).map_err(|e| e.to_string())?;
    json.push('\n');
    stream.write_all(json.as_bytes()).map_err(|e| e.to_string())?;
    stream.flush().map_err(|e| e.to_string())?;

    let mut reader = BufReader::new(stream);
    let mut line = String::new();
    reader.read_line(&mut line).map_err(|e| e.to_string())?;
    serde_json::from_str(&line).map_err(|e| e.to_string())
}
