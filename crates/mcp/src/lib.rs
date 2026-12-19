//! Cloudflare-style MCP **Code Mode** server powered by sandboxed **Rhai** (`L4`, zero GUI).
//!
//! Instead of flooding an AI client's context window with 100+ individual MCP tools,
//! `photon-painter-mcp` exposes just **2 compact meta-tools** (`search` and `execute`) over
//! standard MCP JSON-RPC 2.0 stdio:
//! - `search` queries the engine's `CommandRegistry` on demand for matching command IDs & schemas.
//! - `execute` evaluates a strictly bounded Rhai script with `cmd(id, params)`, `commands(query)`,
//!   and `log(msg)` bound to either a headless [`LocalSessionBackend`] or a live GUI via
//!   [`RemoteTcpBackend`] (`--attach`).

pub mod backend;
pub mod protocol;
pub mod sandbox;

pub use backend::{LocalSessionBackend, McpBackend, RemoteTcpBackend};
pub use protocol::{MCP_PROTOCOL_VERSION, McpServer, code_mode_tool_specs};
pub use sandbox::{CodeExecReport, RhaiCodeRunner, SandboxLimits};

#[cfg(test)]
mod tests {
    use std::io::Cursor;
    use std::sync::Arc;

    use serde_json::{Value, json};

    use super::{LocalSessionBackend, McpServer, SandboxLimits};

    fn parse_tool_payload(resp_line: &str) -> Result<(Value, bool), String> {
        let resp: Value = serde_json::from_str(resp_line).map_err(|e| e.to_string())?;
        let is_err = resp["result"]["isError"].as_bool().unwrap_or(false);
        let text =
            resp["result"]["content"][0]["text"].as_str().ok_or_else(|| format!("missing text content in {resp}"))?;
        let payload: Value = serde_json::from_str(text).map_err(|e| e.to_string())?;
        Ok((payload, is_err))
    }

    #[test]
    fn mcp_code_mode_exposes_only_two_tools_and_searches_registry() -> Result<(), String> {
        let server = McpServer::new(Arc::new(LocalSessionBackend::painter()));

        // 1. initialize
        let init_line = server
            .handle_line(r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}"#)
            .ok_or_else(|| "expected initialize response".to_string())?;
        let init: Value = serde_json::from_str(&init_line).map_err(|e| e.to_string())?;
        assert_eq!(init["result"]["serverInfo"]["name"], "photon-painter-mcp");

        // 2. notification produces no response
        assert!(server.handle_line(r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#).is_none());

        // 3. tools/list returns strictly 3 Code Mode tools (`search`, `execute`, `screenshot`)
        let list_line = server
            .handle_line(r#"{"jsonrpc":"2.0","id":2,"method":"tools/list","params":{}}"#)
            .ok_or_else(|| "expected tools/list response".to_string())?;
        let list: Value = serde_json::from_str(&list_line).map_err(|e| e.to_string())?;
        let tools = list["result"]["tools"].as_array().ok_or_else(|| "missing tools array".to_string())?;
        let names: Vec<&str> = tools.iter().filter_map(|t| t["name"].as_str()).collect();
        assert_eq!(names, vec!["search", "execute", "screenshot"]);

        // 4. `search` discovers layer commands on demand
        let search_req = json!({
            "jsonrpc": "2.0",
            "id": 3,
            "method": "tools/call",
            "params": { "name": "search", "arguments": { "query": "painter.layer.", "limit": 10 } }
        });
        let search_line =
            server.handle_line(&search_req.to_string()).ok_or_else(|| "expected search response".to_string())?;
        let (payload, is_err) = parse_tool_payload(&search_line)?;
        assert!(!is_err);
        assert!(payload["matched"].as_u64().unwrap_or(0) >= 5);
        assert!(payload["total_commands"].as_u64().unwrap_or(0) > 50);
        Ok(())
    }

    #[test]
    fn rhai_execute_runs_multi_step_painter_pipeline_in_one_call() -> Result<(), String> {
        let server = McpServer::new(Arc::new(LocalSessionBackend::painter()));
        let script = r#"
            let doc = cmd("painter.doc.new", #{ width: 128, height: 64, bg_preset: "white" });
            let names = ["Sketch", "Ink", "Color"];
            let ids = [];
            for n in names {
                let res = cmd("painter.layer.add", #{ name: n });
                ids.push(res.layer_id);
                log("added " + n);
            }
            cmd("painter.layer.setOpacity", #{ id: ids[1], opacity: 0.5 });
            #{ doc_id: doc.doc_id, created_count: ids.len(), last_id: ids[2] }
        "#;
        let req = json!({
            "jsonrpc": "2.0",
            "id": 10,
            "method": "tools/call",
            "params": { "name": "execute", "arguments": { "code": script } }
        });
        let resp_line = server.handle_line(&req.to_string()).ok_or_else(|| "missing response".to_string())?;
        let (payload, is_err) = parse_tool_payload(&resp_line)?;
        assert!(!is_err, "unexpected error: {payload}");
        assert_eq!(payload["commands_run"], 5);
        assert_eq!(payload["result"]["created_count"], 3);
        assert_eq!(payload["logs"], json!(["added Sketch", "added Ink", "added Color"]));
        Ok(())
    }

    #[test]
    fn rhai_sandbox_terminates_infinite_loop_and_stdio_serve_works() -> Result<(), String> {
        let limits = SandboxLimits { max_operations: 500, ..SandboxLimits::default() };
        let server = McpServer::new(Arc::new(LocalSessionBackend::painter())).with_limits(limits);

        let input = format!(
            "{}\n{}\n",
            json!({"jsonrpc":"2.0","id":1,"method":"ping"}),
            json!({"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"execute","arguments":{"code":"loop {}"}}})
        );
        let mut out = Vec::new();
        server.serve(Cursor::new(input), &mut out).map_err(|e| e.to_string())?;
        let out_str = String::from_utf8(out).map_err(|e| e.to_string())?;
        let lines: Vec<&str> = out_str.lines().collect();
        assert_eq!(lines.len(), 2);

        let (payload, is_err) = parse_tool_payload(lines[1])?;
        assert!(is_err, "expected sandbox error for infinite loop");
        assert!(payload["error"].as_str().is_some_and(|m| m.to_ascii_lowercase().contains("too many operations")));
        Ok(())
    }

    #[test]
    fn mcp_discovers_and_drives_virtual_pointer_lifecycle() -> Result<(), String> {
        let server = McpServer::new(Arc::new(LocalSessionBackend::painter()));
        let search_req = json!({
            "jsonrpc": "2.0",
            "id": 20,
            "method": "tools/call",
            "params": { "name": "search", "arguments": { "query": "ui.pointer.", "limit": 20 } }
        });
        let search_line = server.handle_line(&search_req.to_string()).ok_or_else(|| "missing search".to_string())?;
        let (search_payload, is_err) = parse_tool_payload(&search_line)?;
        assert!(!is_err);
        assert_eq!(search_payload["matched"], 7);

        let script = r#"
            let caps = cmd("ui.pointer.capabilities", #{});
            let p = cmd("ui.pointer.create", #{ id: "agent_a", owner: "mcp" });
            let d = cmd("ui.pointer.dispatch", #{
                id: "agent_a",
                owner: "mcp",
                seq: 1,
                actions: [
                    #{ kind: "move", x: 100.0, y: 120.0 },
                    #{ kind: "click", button: "left" }
                ]
            });
            let c = cmd("ui.pointer.cancel", #{ id: "agent_a", owner: "mcp" });
            let rm = cmd("ui.pointer.remove", #{ id: "agent_a", owner: "mcp" });
            #{ live_required: caps.live_required, created: p.id, status: d.status, cancelled_pressed: c.pressed.len(), removed: rm.removed }
        "#;
        let exec_req = json!({
            "jsonrpc": "2.0",
            "id": 21,
            "method": "tools/call",
            "params": { "name": "execute", "arguments": { "code": script } }
        });
        let exec_line = server.handle_line(&exec_req.to_string()).ok_or_else(|| "missing execute".to_string())?;
        let (payload, is_err) = parse_tool_payload(&exec_line)?;
        assert!(!is_err, "unexpected error: {payload}");
        assert_eq!(payload["result"]["live_required"], true);
        assert_eq!(payload["result"]["created"], "agent_a");
        assert_eq!(payload["result"]["status"], "queued");
        assert_eq!(payload["result"]["cancelled_pressed"], 0);
        assert_eq!(payload["result"]["removed"], true);
        Ok(())
    }

    #[test]
    fn mcp_search_supports_multi_term_prefix_enabled_only_and_ranking() -> Result<(), String> {
        let server = McpServer::new(Arc::new(LocalSessionBackend::painter()));
        let req = json!({
            "jsonrpc": "2.0",
            "id": 20,
            "method": "tools/call",
            "params": {
                "name": "search",
                "arguments": { "query": "new doc", "prefix": "painter.doc.", "include_schema": false }
            }
        });
        let line = server.handle_line(&req.to_string()).ok_or_else(|| "missing response".to_string())?;
        let (payload, is_err) = parse_tool_payload(&line)?;
        assert!(!is_err);
        let ids: Vec<&str> = payload["commands"]
            .as_array()
            .ok_or_else(|| "missing commands".to_string())?
            .iter()
            .filter_map(|c| c["id"].as_str())
            .collect();
        assert_eq!(ids.first().copied(), Some("painter.doc.new"));

        // `enabled_only: true` hides commands that require an active document when none is open.
        let req2 = json!({
            "jsonrpc": "2.0",
            "id": 21,
            "method": "tools/call",
            "params": {
                "name": "search",
                "arguments": { "prefix": "painter.layer.", "enabled_only": true }
            }
        });
        let line2 = server.handle_line(&req2.to_string()).ok_or_else(|| "missing response".to_string())?;
        let (payload2, is_err2) = parse_tool_payload(&line2)?;
        assert!(!is_err2);
        assert_eq!(payload2["matched"], 0);

        // `screenshot` returns a clear error in standalone headless mode.
        let req3 = json!({
            "jsonrpc": "2.0",
            "id": 22,
            "method": "tools/call",
            "params": { "name": "screenshot", "arguments": {} }
        });
        let line3 = server.handle_line(&req3.to_string()).ok_or_else(|| "missing response".to_string())?;
        let (payload3, is_err3) = parse_tool_payload(&line3)?;
        assert!(is_err3);
        assert!(payload3["error"].as_str().is_some_and(|m| m.contains("--attach")));
        Ok(())
    }
}
