//! MCP JSON-RPC 2.0 server implementing Cloudflare-style Code Mode (`search` + `execute`).
//!
//! Exposes exactly 2 compact tools regardless of how many engine commands exist:
//! 1. `search` — discover `photon-painter` commands and parameter schemas on demand
//! 2. `execute` — run a sandboxed Rhai script invoking `cmd(id, params)` in one round-trip

use std::io::{BufRead, Write};
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::backend::McpBackend;
use crate::sandbox::{RhaiCodeRunner, SandboxLimits};

/// Supported MCP protocol revision advertised during `initialize`.
pub const MCP_PROTOCOL_VERSION: &str = "2024-11-05";

#[derive(Clone, Debug, Deserialize)]
struct JsonRpcRequest {
    #[serde(default)]
    id: Option<Value>,
    method: String,
    #[serde(default)]
    params: Value,
}

#[derive(Clone, Debug, Serialize)]
struct JsonRpcResponse {
    jsonrpc: &'static str,
    id: Value,
    #[serde(skip_serializing_if = "Option::is_none")]
    result: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<JsonRpcError>,
}

#[derive(Clone, Debug, Serialize)]
struct JsonRpcError {
    code: i32,
    message: String,
}

impl JsonRpcResponse {
    fn ok(id: Value, result: Value) -> Self {
        Self { jsonrpc: "2.0", id, result: Some(result), error: None }
    }

    fn err(id: Value, code: i32, message: impl Into<String>) -> Self {
        Self { jsonrpc: "2.0", id, result: None, error: Some(JsonRpcError { code, message: message.into() }) }
    }
}

/// Stateful MCP Code Mode server over stdio (newline-delimited JSON-RPC 2.0).
pub struct McpServer {
    backend: Arc<dyn McpBackend>,
    runner: RhaiCodeRunner,
    server_name: String,
}

impl McpServer {
    pub fn new(backend: Arc<dyn McpBackend>) -> Self {
        let runner = RhaiCodeRunner::new(Arc::clone(&backend));
        Self { backend, runner, server_name: "photon-painter-mcp".to_string() }
    }

    pub fn with_limits(mut self, limits: SandboxLimits) -> Self {
        self.runner = self.runner.with_limits(limits);
        self
    }

    /// Handles a single JSON-RPC 2.0 message line.
    /// Returns `None` for JSON-RPC notifications (no `id`), or `Some(serialized_json)` for requests.
    pub fn handle_line(&self, line: &str) -> Option<String> {
        let req = match serde_json::from_str::<JsonRpcRequest>(line) {
            Ok(r) => r,
            Err(e) => {
                let resp = JsonRpcResponse::err(Value::Null, -32700, format!("parse error: {e}"));
                return serde_json::to_string(&resp).ok();
            }
        };
        let Some(id) = req.id else {
            // Notification (e.g. `notifications/initialized`, `notifications/cancelled`): no response.
            return None;
        };
        let resp = self.dispatch_request(id, &req.method, &req.params);
        serde_json::to_string(&resp).ok()
    }

    /// Runs the standard MCP stdio loop reading lines from `reader` and writing JSON-RPC responses to `writer`.
    pub fn serve<R: BufRead, W: Write>(&self, reader: R, mut writer: W) -> std::io::Result<()> {
        for line in reader.lines() {
            let line = line?;
            let trimmed = line.trim();
            if trimmed.is_empty() {
                continue;
            }
            if let Some(reply) = self.handle_line(trimmed) {
                writer.write_all(reply.as_bytes())?;
                writer.write_all(b"\n")?;
                writer.flush()?;
            }
        }
        Ok(())
    }

    fn dispatch_request(&self, id: Value, method: &str, params: &Value) -> JsonRpcResponse {
        match method {
            "initialize" => JsonRpcResponse::ok(
                id,
                json!({
                    "protocolVersion": MCP_PROTOCOL_VERSION,
                    "capabilities": { "tools": {} },
                    "serverInfo": {
                        "name": self.server_name,
                        "version": env!("CARGO_PKG_VERSION"),
                    },
                    "instructions": "Use `search` to discover photon-painter commands and `execute` to run Rhai scripts calling `cmd(id, params)` in a single round-trip."
                }),
            ),
            "ping" => JsonRpcResponse::ok(id, json!({})),
            "tools/list" => JsonRpcResponse::ok(id, json!({ "tools": code_mode_tool_specs() })),
            "tools/call" => self.handle_tool_call(id, params),
            other => JsonRpcResponse::err(id, -32601, format!("method not found: `{other}`")),
        }
    }

    fn handle_tool_call(&self, id: Value, params: &Value) -> JsonRpcResponse {
        let Some(name) = params.get("name").and_then(Value::as_str) else {
            return JsonRpcResponse::err(id, -32602, "missing tool `name`");
        };
        let args = params.get("arguments").cloned().unwrap_or_else(|| json!({}));
        match name {
            "search" => match self.tool_search(&args) {
                Ok(val) => JsonRpcResponse::ok(id, mcp_text_result(&val, false)),
                Err(msg) => JsonRpcResponse::ok(id, mcp_text_result(&json!({ "error": msg }), true)),
            },
            "execute" => match self.tool_execute(&args) {
                Ok(val) => JsonRpcResponse::ok(id, mcp_text_result(&val, false)),
                Err(msg) => JsonRpcResponse::ok(id, mcp_text_result(&json!({ "error": msg }), true)),
            },
            other => {
                JsonRpcResponse::err(id, -32602, format!("unknown tool `{other}` (expected `search` or `execute`)"))
            }
        }
    }

    fn tool_search(&self, args: &Value) -> Result<Value, String> {
        let query = args.get("query").and_then(Value::as_str).unwrap_or("").trim().to_ascii_lowercase();
        let limit = args.get("limit").and_then(Value::as_u64).unwrap_or(25).clamp(1, 200) as usize;
        let include_schema = args.get("include_schema").and_then(Value::as_bool).unwrap_or(true);

        let all = self.backend.list_commands()?;
        let total_commands = all.len();
        let matches: Vec<Value> = all
            .into_iter()
            .filter(|c| {
                query.is_empty()
                    || c.id.to_ascii_lowercase().contains(&query)
                    || c.label.to_ascii_lowercase().contains(&query)
                    || c.summary.to_ascii_lowercase().contains(&query)
            })
            .take(limit)
            .map(|c| {
                if include_schema {
                    json!({
                        "id": c.id,
                        "label": c.label,
                        "summary": c.summary,
                        "enabled": c.enabled,
                        "undoable": c.undoable,
                        "params_schema": c.params_schema,
                    })
                } else {
                    json!({
                        "id": c.id,
                        "label": c.label,
                        "summary": c.summary,
                        "enabled": c.enabled,
                    })
                }
            })
            .collect();

        Ok(json!({
            "query": query,
            "matched": matches.len(),
            "total_commands": total_commands,
            "commands": matches,
        }))
    }

    fn tool_execute(&self, args: &Value) -> Result<Value, String> {
        let code = args
            .get("code")
            .and_then(Value::as_str)
            .ok_or_else(|| "missing string `code` containing Rhai script".to_string())?;
        let report = self.runner.execute(code)?;
        serde_json::to_value(report).map_err(|e| e.to_string())
    }
}

fn mcp_text_result(val: &Value, is_error: bool) -> Value {
    let text = serde_json::to_string_pretty(val).unwrap_or_else(|_| val.to_string());
    json!({
        "content": [{ "type": "text", "text": text }],
        "isError": is_error,
    })
}

/// The 2 compact Cloudflare-style Code Mode tools advertised by `tools/list`.
pub fn code_mode_tool_specs() -> Value {
    json!([
        {
            "name": "search",
            "description": "Search available photon-painter engine commands and JSON parameter schemas by keyword or prefix (e.g. 'layer', 'brush', 'view', 'filter', 'doc'). Call this before `execute` to inspect exact command IDs and parameters.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "query": {
                        "type": "string",
                        "description": "Substring filter matched against command id, label, and summary (empty returns first `limit` commands)."
                    },
                    "limit": {
                        "type": "integer",
                        "minimum": 1,
                        "maximum": 200,
                        "default": 25
                    },
                    "include_schema": {
                        "type": "boolean",
                        "default": true
                    }
                }
            }
        },
        {
            "name": "execute",
            "description": "Execute a sandboxed Rhai script against photon-painter in a single round-trip. Available host functions: `cmd(id, #{ ... })` or `cmd(id)` to run any engine command and get its JSON result as a Rhai map; `commands(query)` to list commands; `log(msg)` / `print(msg)` to emit logs. Return a value (map/array/primitive) as the final expression.",
            "inputSchema": {
                "type": "object",
                "required": ["code"],
                "properties": {
                    "code": {
                        "type": "string",
                        "description": "Rhai script source, e.g. `let doc = cmd(\"painter.doc.new\", #{ width: 512, height: 512 }); let l = cmd(\"painter.layer.add\", #{ name: \"Ink\" }); #{ doc: doc, layer: l }`"
                    }
                }
            }
        }
    ])
}
