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
        if UnixStream::connect(&sock).is_ok() {
            return Err("winclip daemon is already running".into());
        }
        let _ = fs::remove_file(&sock);
    }

    let listener = UnixListener::bind(&sock)?;
    let store = Arc::new(Mutex::new(HistoryStore::load()));
    let last_seen_hash = Arc::new(Mutex::new(0u64));

    // Keep ONE persistent Clipboard instance alive in the daemon!
    // On Linux (X11/Wayland), dropping Clipboard loses clipboard ownership.
    let clipboard = Arc::new(Mutex::new(
        Clipboard::new().map_err(|e| format!("failed to open clipboard: {e}"))?,
    ));

    // Spawn clipboard polling thread (low-overhead 300ms poll).
    let poll_store = Arc::clone(&store);
    let poll_hash = Arc::clone(&last_seen_hash);
    let poll_cb = Arc::clone(&clipboard);
    thread::spawn(move || loop {
        {
            let mut cb = poll_cb.lock().unwrap();
            if let Ok(text) = cb.get_text() {
                let h = fnv1a_64(text.as_bytes());
                let mut prev = poll_hash.lock().unwrap();
                if *prev != h {
                    *prev = h;
                    drop(prev);
                    drop(cb);
                    poll_store.lock().unwrap().push_text(text);
                }
            } else if let Ok(img) = cb.get_image() {
                let h = fnv1a_64(&img.bytes)
                    ^ ((img.width as u64) << 32)
                    ^ (img.height as u64);
                let mut prev = poll_hash.lock().unwrap();
                if *prev != h {
                    *prev = h;
                    drop(prev);
                    let w = img.width;
                    let h_px = img.height;
                    let bytes = img.bytes.into_owned();
                    drop(cb);
                    poll_store.lock().unwrap().push_image(w, h_px, &bytes);
                }
            }
        }
        thread::sleep(Duration::from_millis(300));
    });

    // Handle IPC clients.
    for stream in listener.incoming() {
        match stream {
            Ok(stream) => {
                let st = Arc::clone(&store);
                let lh = Arc::clone(&last_seen_hash);
                let cb = Arc::clone(&clipboard);
                thread::spawn(move || handle_client(stream, st, lh, cb));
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
    clipboard: Arc<Mutex<Clipboard>>,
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
                Some(entry) => match set_clipboard(&entry.content, &last_seen_hash, &clipboard) {
                    Ok(()) => {
                        // Spawn delayed Ctrl+V auto-paste on X11 after popup closes & focus returns.
                        thread::spawn(|| {
                            thread::sleep(Duration::from_millis(120));
                            let _ = try_x11_paste();
                        });
                        Response::Ok
                    }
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
    clipboard: &Arc<Mutex<Clipboard>>,
) -> Result<(), String> {
    let mut cb = clipboard.lock().unwrap();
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

/// Sends synthetic Ctrl+V on X11 using pure-Rust x11rb XTEST extension.
fn try_x11_paste() -> Result<(), Box<dyn std::error::Error>> {
    use x11rb::connection::Connection;
    use x11rb::protocol::xproto::{ConnectionExt, KeyButMask};
    use x11rb::protocol::xtest::ConnectionExt as XTestExt;

    let (conn, _) = x11rb::connect(None)?;
    let setup = conn.setup();
    let min_kc = setup.min_keycode;
    let max_kc = setup.max_keycode;
    let mapping = conn.get_keyboard_mapping(min_kc, max_kc - min_kc + 1)?.reply()?;
    let syms_per_kc = mapping.keysyms_per_keycode as usize;

    let mut ctrl_kc: Option<u8> = None;
    let mut v_kc: Option<u8> = None;

    const XK_CONTROL_L: u32 = 0xffe3;
    const XK_V_LOWER: u32 = 0x0076;

    for (i, chunk) in mapping.keysyms.chunks(syms_per_kc).enumerate() {
        let kc = min_kc + i as u8;
        if chunk.contains(&XK_CONTROL_L) && ctrl_kc.is_none() {
            ctrl_kc = Some(kc);
        }
        if chunk.contains(&XK_V_LOWER) && v_kc.is_none() {
            v_kc = Some(kc);
        }
    }

    if let (Some(ctrl), Some(v)) = (ctrl_kc, v_kc) {
        let _ = KeyButMask::CONTROL;
        conn.xtest_fake_input(2, ctrl, 0, x11rb::NONE, 0, 0, 0)?; // KeyPress Ctrl
        conn.xtest_fake_input(2, v, 0, x11rb::NONE, 0, 0, 0)?;    // KeyPress V
        conn.xtest_fake_input(3, v, 0, x11rb::NONE, 0, 0, 0)?;    // KeyRelease V
        conn.xtest_fake_input(3, ctrl, 0, x11rb::NONE, 0, 0, 0)?; // KeyRelease Ctrl
        conn.flush()?;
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
