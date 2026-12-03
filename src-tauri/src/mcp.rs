//! Local bridge for the MCP server (`mcp/server.mjs`).
//!
//! The GPU pipeline lives in the webview, so requests are forwarded to the frontend
//! (`src/lib/mcp.ts`) as events and answered through the `mcp_reply` command.
//! Protocol: one JSON line per connection, `{token, tool, args}` -> `{ok, result | error}`.
//! Only bound to 127.0.0.1; port and a random token are written to `mcp.json` in the config folder.

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{channel, Sender};
use std::time::{Duration, Instant};

use parking_lot::Mutex;
use serde::Serialize;
use serde_json::{json, Value};
use tauri::{AppHandle, Emitter, Manager, State};

const MAX_REQUEST: u64 = 4 * 1024 * 1024;
const READY_TIMEOUT: Duration = Duration::from_secs(30);

#[derive(Default)]
pub struct Bridge {
    ready: AtomicBool,
    next: AtomicU64,
    pending: Mutex<HashMap<u64, Sender<Value>>>,
}

#[derive(Serialize, Clone)]
struct McpRequest {
    id: u64,
    tool: String,
    args: Value,
}

/// The frontend is listening for requests.
#[tauri::command]
pub fn mcp_ready(bridge: State<Bridge>) {
    // after a webview reload nobody answers the old requests any more
    bridge.pending.lock().clear();
    bridge.ready.store(true, Ordering::SeqCst);
}

#[tauri::command]
pub fn mcp_reply(bridge: State<Bridge>, id: u64, reply: Value) {
    if let Some(tx) = bridge.pending.lock().remove(&id) {
        let _ = tx.send(reply);
    }
}

pub fn start(app: AppHandle, info_file: PathBuf) -> std::io::Result<()> {
    let listener = TcpListener::bind(("127.0.0.1", 0))?;
    let port = listener.local_addr()?.port();
    let token = format!("{:032x}", rand::random::<u128>());
    let info = json!({ "port": port, "token": token, "pid": std::process::id() });
    std::fs::write(info_file, info.to_string())?;
    std::thread::Builder::new().name("mcp".into()).spawn(move || {
        for stream in listener.incoming().flatten() {
            let (app, token) = (app.clone(), token.clone());
            std::thread::spawn(move || {
                let reply = serve(&app, &token, &stream).unwrap_or_else(|e| json!({ "ok": false, "error": e }));
                let mut stream = stream;
                let _ = stream.write_all(format!("{reply}\n").as_bytes());
            });
        }
    })?;
    Ok(())
}

fn serve(app: &AppHandle, token: &str, stream: &TcpStream) -> Result<Value, String> {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(10)));
    let mut line = String::new();
    BufReader::new(stream.take(MAX_REQUEST)).read_line(&mut line).map_err(|e| e.to_string())?;
    let req: Value = serde_json::from_str(&line).map_err(|e| e.to_string())?;
    if req["token"].as_str() != Some(token) {
        return Err("Ungültiges Token".into());
    }
    let tool = req["tool"].as_str().ok_or("tool fehlt")?.to_string();

    let bridge = app.state::<Bridge>();
    let t0 = Instant::now();
    while !bridge.ready.load(Ordering::SeqCst) {
        if t0.elapsed() > READY_TIMEOUT {
            return Err("ImageStudio ist noch nicht bereit".into());
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    let id = bridge.next.fetch_add(1, Ordering::SeqCst);
    let (tx, rx) = channel();
    bridge.pending.lock().insert(id, tx);
    app.emit("mcp-request", McpRequest { id, tool, args: req["args"].clone() }).map_err(|e| e.to_string())?;
    // ends with an error when the sender is dropped (webview reload); exports may take long
    rx.recv().map_err(|_| "Anfrage abgebrochen (Oberfläche neu geladen)".into())
}
