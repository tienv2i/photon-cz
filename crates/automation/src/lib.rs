//! Headless automation, JSON-lines RPC protocol, and live loopback control server (`L4`, zero GUI).
//!
//! Both CLI (`--attach`) and GUI windows share the exact same [`Session`] via [`SharedSession`]
//! and [`LiveControlServer`]. CLI never touches GUI widgets directly: it sends commands to the
//! Engine Core, and the attached GUI re-renders whenever the engine's revision changes.

use std::io::{BufRead, BufReader, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use photon_painter_engine::{CommandInvocation, CommandSource, EngineError, Session, UiState};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

pub mod instance;
pub use instance::{
    InstanceGuard, InstanceInfo, default_instance_file, probe_live_instance, read_instance_file,
    remove_instance_file_if_owned, write_instance_file,
};

/// Shared thread-safe handle to an engine [`Session`].
pub type SharedSession = Arc<Mutex<Session>>;

/// JSON-lines RPC request envelope.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RpcRequest {
    pub id: Value,
    pub method: String,
    #[serde(default)]
    pub params: Value,
}

/// JSON-lines RPC response envelope.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RpcResponse {
    pub id: Value,
    pub ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub result: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

impl RpcResponse {
    pub fn success(id: Value, result: Value) -> Self {
        Self { id, ok: true, result: Some(result), error: None }
    }

    pub fn failure(id: Value, message: impl Into<String>) -> Self {
        Self { id, ok: false, result: None, error: Some(message.into()) }
    }
}

/// Automation errors at the RPC / runner boundary.
#[derive(Debug, thiserror::Error)]
pub enum AutomationError {
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("invalid JSON: {0}")]
    Json(#[from] serde_json::Error),
    #[error(transparent)]
    Engine(#[from] EngineError),
    #[error("{0}")]
    Other(String),
}

/// Headless engine host driving a [`SharedSession`].
#[derive(Clone)]
pub struct HeadlessRunner {
    session: SharedSession,
}

impl Default for HeadlessRunner {
    fn default() -> Self {
        Self::new()
    }
}

impl HeadlessRunner {
    pub fn new() -> Self {
        Self { session: Arc::new(Mutex::new(Session::new())) }
    }

    pub fn from_shared(session: SharedSession) -> Self {
        Self { session }
    }

    pub fn shared(&self) -> SharedSession {
        Arc::clone(&self.session)
    }

    /// Dispatches one parsed [`RpcRequest`] against the engine session.
    pub fn handle_request(&self, req: RpcRequest) -> RpcResponse {
        let id = req.id.clone();
        let mut guard = match self.session.lock() {
            Ok(g) => g,
            Err(poisoned) => poisoned.into_inner(),
        };
        match dispatch_on_session(&mut guard, &req.method, &req.params) {
            Ok(val) => RpcResponse::success(id, val),
            Err(msg) => RpcResponse::failure(id, msg),
        }
    }

    /// Processes a single JSON-lines request string and returns a serialized response line.
    pub fn handle_line(&self, line: &str) -> String {
        let response = match serde_json::from_str::<RpcRequest>(line) {
            Ok(req) => self.handle_request(req),
            Err(e) => RpcResponse::failure(Value::Null, format!("invalid request JSON: {e}")),
        };
        serde_json::to_string(&response)
            .unwrap_or_else(|_| r#"{"id":null,"ok":false,"error":"failed to serialize response"}"#.to_string())
    }

    /// Runs a JSON-lines RPC loop reading from `reader` and writing responses to `writer`.
    pub fn serve<R: BufRead, W: Write>(&self, reader: R, mut writer: W) -> Result<(), AutomationError> {
        for line in reader.lines() {
            let line = line?;
            let trimmed = line.trim();
            if trimmed.is_empty() {
                continue;
            }
            let out = self.handle_line(trimmed);
            writeln!(writer, "{out}")?;
            writer.flush()?;
        }
        Ok(())
    }
}

fn dispatch_on_session(session: &mut Session, method: &str, params: &Value) -> Result<Value, String> {
    match method {
        "command.list" => serde_json::to_value(session.command_infos()).map_err(|e| e.to_string()),
        "command.run" => run_single(session, params),
        "command.batch" => run_batch(session, params),
        "ui.snapshot" => session
            .slot::<UiState>()
            .map_err(|e| e.to_string())
            .and_then(|ui| serde_json::to_value(ui).map_err(|e| e.to_string())),
        "journal.export" => serde_json::to_value(session.journal()).map_err(|e| e.to_string()),
        "debug.logs" => serde_json::to_value(session.debug_logs()).map_err(|e| e.to_string()),
        other => Err(format!("unknown RPC method: {other}")),
    }
}

fn run_single(session: &mut Session, params: &Value) -> Result<Value, String> {
    #[derive(Deserialize)]
    struct Params {
        command: String,
        #[serde(default)]
        params: Value,
    }
    let parsed: Params = serde_json::from_value(params.clone()).map_err(|e| e.to_string())?;
    let out = session
        .execute_from(CommandSource::Rpc, CommandInvocation::new(parsed.command, parsed.params))
        .map_err(|e| e.to_string())?;
    serde_json::to_value(out).map_err(|e| e.to_string())
}

fn run_batch(session: &mut Session, params: &Value) -> Result<Value, String> {
    #[derive(Deserialize)]
    struct Params {
        commands: Vec<CommandInvocation>,
    }
    let parsed: Params = serde_json::from_value(params.clone()).map_err(|e| e.to_string())?;
    let outs = session.execute_batch_from(CommandSource::Rpc, &parsed.commands).map_err(|e| e.to_string())?;
    serde_json::to_value(outs).map_err(|e| e.to_string())
}

/// Callback invoked when an RPC call mutates the shared engine session.
pub type NotifyFn = Arc<dyn Fn(u64) + Send + Sync>;

/// Callback invoked when an external launcher forwards file paths via `window.openFiles`.
pub type OpenFilesFn = Arc<dyn Fn(Vec<String>) + Send + Sync>;

/// Callback invoked when a `ui.pointer.*` command arrives, waking the GUI host without forcing a full `refresh_snapshot()`.
pub type PointerWakeFn = Arc<dyn Fn() + Send + Sync>;

/// Loopback TCP JSON-lines control server allowing CLI to drive a live GUI session through Engine Core.
pub struct LiveControlServer {
    addr: SocketAddr,
    stop: Arc<AtomicBool>,
    handle: Option<thread::JoinHandle<()>>,
}

impl LiveControlServer {
    /// Binds to `127.0.0.1:<port>` (pass `0` for an ephemeral port) and starts serving RPC clients.
    pub fn start(port: u16, session: SharedSession, on_change: NotifyFn) -> Result<Self, AutomationError> {
        Self::start_with_handlers(port, session, on_change, None, None)
    }

    /// Binds to `127.0.0.1:<port>` and forwards `window.openFiles` RPC requests to `on_open_files`.
    pub fn start_with_open_handler(
        port: u16,
        session: SharedSession,
        on_change: NotifyFn,
        on_open_files: Option<OpenFilesFn>,
    ) -> Result<Self, AutomationError> {
        Self::start_with_handlers(port, session, on_change, on_open_files, None)
    }

    /// Binds to `127.0.0.1:<port>` with optional `window.openFiles` and `ui.pointer.*` wake handlers.
    pub fn start_with_handlers(
        port: u16,
        session: SharedSession,
        on_change: NotifyFn,
        on_open_files: Option<OpenFilesFn>,
        on_pointer_wake: Option<PointerWakeFn>,
    ) -> Result<Self, AutomationError> {
        let listener = TcpListener::bind(("127.0.0.1", port))?;
        listener.set_nonblocking(true)?;
        let addr = listener.local_addr()?;
        let stop = Arc::new(AtomicBool::new(false));
        let stop_flag = Arc::clone(&stop);

        let handle = thread::spawn(move || {
            let runner = HeadlessRunner::from_shared(session);
            while !stop_flag.load(Ordering::Relaxed) {
                match listener.accept() {
                    Ok((stream, _)) => {
                        let r = runner.clone();
                        let notify = Arc::clone(&on_change);
                        let open_cb = on_open_files.clone();
                        let ptr_cb = on_pointer_wake.clone();
                        let stop_client = Arc::clone(&stop_flag);
                        thread::spawn(move || handle_tcp_client(stream, r, notify, open_cb, ptr_cb, stop_client));
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(15));
                    }
                    Err(_) => break,
                }
            }
        });

        Ok(Self { addr, stop, handle: Some(handle) })
    }

    pub const fn addr(&self) -> SocketAddr {
        self.addr
    }
}

impl Drop for LiveControlServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

fn try_handle_open_files_line(trimmed: &str, open_cb: &Option<OpenFilesFn>) -> Option<String> {
    let cb = open_cb.as_ref()?;
    let req: RpcRequest = serde_json::from_str(trimmed).ok()?;
    if req.method != "window.openFiles" {
        return None;
    }
    #[derive(Deserialize)]
    struct Params {
        #[serde(default)]
        paths: Vec<String>,
    }
    let resp = match serde_json::from_value::<Params>(req.params) {
        Ok(parsed) => {
            let count = parsed.paths.len();
            cb(parsed.paths);
            RpcResponse::success(req.id, json!({ "accepted": count }))
        }
        Err(e) => RpcResponse::failure(req.id, e.to_string()),
    };
    serde_json::to_string(&resp).ok()
}

fn is_pointer_command_line(trimmed: &str) -> bool {
    let Ok(req) = serde_json::from_str::<RpcRequest>(trimmed) else {
        return false;
    };
    if req.method == "command.run" {
        return req.params.get("command").and_then(Value::as_str).is_some_and(|c| c.starts_with("ui.pointer."));
    }
    if req.method == "command.batch" {
        return req.params.get("commands").and_then(Value::as_array).is_some_and(|arr| {
            arr.iter().any(|item| {
                item.get("id")
                    .or_else(|| item.get("command"))
                    .and_then(Value::as_str)
                    .is_some_and(|c| c.starts_with("ui.pointer."))
            })
        });
    }
    false
}

fn handle_tcp_client(
    stream: TcpStream,
    runner: HeadlessRunner,
    notify: NotifyFn,
    open_cb: Option<OpenFilesFn>,
    pointer_wake: Option<PointerWakeFn>,
    stop: Arc<AtomicBool>,
) {
    let _ = stream.set_nonblocking(false);
    let _ = stream.set_read_timeout(Some(Duration::from_secs(30)));
    let Ok(writer_stream) = stream.try_clone() else {
        return;
    };
    let mut reader = BufReader::new(stream);
    let mut writer = writer_stream;
    let mut line = String::new();
    while !stop.load(Ordering::Relaxed) {
        line.clear();
        match reader.read_line(&mut line) {
            Ok(0) => break,
            Ok(_) => {
                let trimmed = line.trim();
                if trimmed.is_empty() {
                    continue;
                }
                let reply = if let Some(fast_reply) = try_handle_open_files_line(trimmed, &open_cb) {
                    fast_reply
                } else {
                    let is_ptr = is_pointer_command_line(trimmed);
                    let before_rev = current_revision(&runner.session);
                    let reply = runner.handle_line(trimmed);
                    let after_rev = current_revision(&runner.session);
                    if is_ptr {
                        if let Some(wake) = pointer_wake.as_ref() {
                            wake();
                        }
                    } else if after_rev != before_rev {
                        notify(after_rev);
                    }
                    reply
                };
                if writeln!(writer, "{reply}").is_err() || writer.flush().is_err() {
                    break;
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock || e.kind() == std::io::ErrorKind::TimedOut => {
                continue;
            }
            Err(_) => break,
        }
    }
}

fn current_revision(session: &SharedSession) -> u64 {
    session.lock().map(|s| s.revision()).unwrap_or(0)
}

/// Synchronous loopback RPC client used by `photon-painter-cli --attach <addr>`.
pub struct RpcClient {
    addr: String,
}

impl RpcClient {
    pub fn new(addr: impl Into<String>) -> Self {
        Self { addr: addr.into() }
    }

    pub fn call(&self, method: &str, params: Value) -> Result<Value, AutomationError> {
        let mut stream = TcpStream::connect(&self.addr)?;
        let req = RpcRequest { id: Value::from(1), method: method.to_string(), params };
        let line = serde_json::to_string(&req)?;
        writeln!(stream, "{line}")?;
        stream.flush()?;

        let mut reader = BufReader::new(stream);
        let mut reply_line = String::new();
        let _ = reader.read_line(&mut reply_line)?;
        let resp: RpcResponse = serde_json::from_str(reply_line.trim())?;
        if resp.ok {
            Ok(resp.result.unwrap_or(Value::Null))
        } else {
            Err(AutomationError::Other(resp.error.unwrap_or_else(|| "RPC call failed".to_string())))
        }
    }
}
