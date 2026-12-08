//! Command execution backends for `photon-cz-mcp` (`L4`, zero GUI).
//!
//! Supports both in-process headless [`Session`] execution and remote `--attach`
//! execution against a live GUI's `LiveControlServer` over TCP JSON-lines.

use std::io::{BufRead, BufReader, Write};
use std::net::TcpStream;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use photon_cz_engine::{CommandInfo, CommandInvocation, CommandSource, Session};
use serde_json::{Value, json};

/// Domain-agnostic execution backend consumed by the MCP Code Mode server & Rhai sandbox.
pub trait McpBackend: Send + Sync {
    /// Lists all registered engine commands and their parameter schemas.
    fn list_commands(&self) -> Result<Vec<CommandInfo>, String>;

    /// Executes a single engine command by stable `id` with JSON `params`.
    fn execute_command(&self, id: &str, params: Value) -> Result<Value, String>;
}

/// In-process headless backend wrapping a shared [`Session`].
#[derive(Clone)]
pub struct LocalSessionBackend {
    session: Arc<Mutex<Session>>,
}

impl LocalSessionBackend {
    pub fn new(session: Arc<Mutex<Session>>) -> Self {
        Self { session }
    }

    pub fn painter() -> Self {
        Self::new(Arc::new(Mutex::new(Session::painter())))
    }

    pub fn viewer() -> Self {
        Self::new(Arc::new(Mutex::new(Session::viewer())))
    }

    pub fn shared(&self) -> Arc<Mutex<Session>> {
        Arc::clone(&self.session)
    }
}

impl McpBackend for LocalSessionBackend {
    fn list_commands(&self) -> Result<Vec<CommandInfo>, String> {
        let guard = self.session.lock().map_err(|_| "session lock poisoned".to_string())?;
        Ok(guard.command_infos())
    }

    fn execute_command(&self, id: &str, params: Value) -> Result<Value, String> {
        let mut guard = self.session.lock().map_err(|_| "session lock poisoned".to_string())?;
        let out =
            guard.execute_from(CommandSource::Rpc, CommandInvocation::new(id, params)).map_err(|e| e.to_string())?;
        Ok(out.data)
    }
}

/// Remote TCP backend talking to a running GUI's `LiveControlServer` (`--attach <addr>`).
#[derive(Clone, Debug)]
pub struct RemoteTcpBackend {
    addr: String,
    timeout: Duration,
}

impl RemoteTcpBackend {
    pub fn new(addr: impl Into<String>) -> Self {
        Self { addr: addr.into(), timeout: Duration::from_secs(10) }
    }

    fn rpc_call(&self, method: &str, params: Value) -> Result<Value, String> {
        let mut stream =
            TcpStream::connect(&self.addr).map_err(|e| format!("failed to connect to {}: {e}", self.addr))?;
        let _ = stream.set_read_timeout(Some(self.timeout));
        let _ = stream.set_write_timeout(Some(self.timeout));
        let req = json!({ "id": 1, "method": method, "params": params });
        let line = serde_json::to_string(&req).map_err(|e| e.to_string())?;
        stream.write_all(line.as_bytes()).map_err(|e| e.to_string())?;
        stream.write_all(b"\n").map_err(|e| e.to_string())?;
        stream.flush().map_err(|e| e.to_string())?;

        let mut reader = BufReader::new(stream);
        let mut resp_line = String::new();
        reader.read_line(&mut resp_line).map_err(|e| e.to_string())?;
        let resp: Value = serde_json::from_str(resp_line.trim()).map_err(|e| format!("invalid RPC response: {e}"))?;
        if resp.get("ok").and_then(Value::as_bool) == Some(true) {
            Ok(resp.get("result").cloned().unwrap_or(Value::Null))
        } else {
            let msg = resp.get("error").and_then(Value::as_str).unwrap_or("remote RPC error");
            Err(msg.to_string())
        }
    }
}

impl McpBackend for RemoteTcpBackend {
    fn list_commands(&self) -> Result<Vec<CommandInfo>, String> {
        let val = self.rpc_call("command.list", json!({}))?;
        serde_json::from_value(val).map_err(|e| format!("failed to parse command list: {e}"))
    }

    fn execute_command(&self, id: &str, params: Value) -> Result<Value, String> {
        let val = self.rpc_call("command.run", json!({ "command": id, "params": params }))?;
        Ok(val.get("data").cloned().unwrap_or(val))
    }
}
