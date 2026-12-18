//! Sandboxed Rhai script runner for Cloudflare-style MCP Code Mode (`L4`, zero GUI).
//!
//! Instead of exposing 100+ individual MCP tools, the LLM writes short Rhai scripts
//! executed in a strictly bounded sandbox with host bindings to `photon-painter` commands:
//! - `cmd(id, params)` / `cmd(id)` -> runs any registered command and returns its JSON data
//! - `commands(query)` / `commands()` -> discovers available commands by keyword
//! - `log(msg)` -> records diagnostic messages returned with the script result

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use rhai::serde::{from_dynamic, to_dynamic};
use rhai::{Dynamic, Engine, EvalAltResult, ImmutableString, Map, Scope};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::backend::McpBackend;

/// Resource limits enforced on every Rhai script execution.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SandboxLimits {
    pub max_operations: u64,
    pub max_call_levels: usize,
    pub max_expr_depth: usize,
    pub max_string_size: usize,
    pub max_array_size: usize,
    pub max_map_size: usize,
    pub max_commands: usize,
}

impl Default for SandboxLimits {
    fn default() -> Self {
        Self {
            max_operations: 50_000,
            max_call_levels: 32,
            max_expr_depth: 32,
            max_string_size: 256 * 1024,
            max_array_size: 4_096,
            max_map_size: 1_024,
            max_commands: 256,
        }
    }
}

/// Structured report returned by [`RhaiCodeRunner::execute`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CodeExecReport {
    pub result: Value,
    pub logs: Vec<String>,
    pub commands_run: usize,
}

/// Sandboxed Rhai evaluator bound to an [`McpBackend`].
pub struct RhaiCodeRunner {
    backend: Arc<dyn McpBackend>,
    limits: SandboxLimits,
}

impl RhaiCodeRunner {
    pub fn new(backend: Arc<dyn McpBackend>) -> Self {
        Self { backend, limits: SandboxLimits::default() }
    }

    pub fn with_limits(mut self, limits: SandboxLimits) -> Self {
        self.limits = limits;
        self
    }

    /// Evaluates a Rhai `script` inside a bounded sandbox and returns its JSON result + logs.
    pub fn execute(&self, script: &str) -> Result<CodeExecReport, String> {
        let mut engine = Engine::new();
        engine.set_max_operations(self.limits.max_operations);
        engine.set_max_call_levels(self.limits.max_call_levels);
        engine.set_max_expr_depths(self.limits.max_expr_depth, self.limits.max_expr_depth);
        engine.set_max_string_size(self.limits.max_string_size);
        engine.set_max_array_size(self.limits.max_array_size);
        engine.set_max_map_size(self.limits.max_map_size);

        let logs: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
        let cmd_count = Arc::new(AtomicUsize::new(0));
        let max_cmds = self.limits.max_commands;

        // `log(msg)` and Rhai `print(...)` capture output into `logs`.
        {
            let logs_ref = Arc::clone(&logs);
            engine.on_print(move |s| {
                if let Ok(mut g) = logs_ref.lock()
                    && g.len() < 256
                {
                    g.push(s.to_string());
                }
            });
        }
        {
            let logs_ref = Arc::clone(&logs);
            engine.register_fn("log", move |val: Dynamic| {
                if let Ok(mut g) = logs_ref.lock()
                    && g.len() < 256
                {
                    g.push(val.to_string());
                }
            });
        }

        // `cmd(id, params_map)` -> Result<Dynamic, Box<EvalAltResult>>
        {
            let backend = Arc::clone(&self.backend);
            let counter = Arc::clone(&cmd_count);
            engine.register_fn("cmd", move |id: ImmutableString, params: Map| -> Result<Dynamic, Box<EvalAltResult>> {
                run_host_cmd(&backend, &counter, max_cmds, id.as_str(), Dynamic::from_map(params))
            });
        }

        // `cmd(id)` -> Result<Dynamic, Box<EvalAltResult>>
        {
            let backend = Arc::clone(&self.backend);
            let counter = Arc::clone(&cmd_count);
            engine.register_fn("cmd", move |id: ImmutableString| -> Result<Dynamic, Box<EvalAltResult>> {
                run_host_cmd(&backend, &counter, max_cmds, id.as_str(), Dynamic::from_map(Map::new()))
            });
        }

        // `commands(query)` and `commands()` -> list matching commands
        {
            let backend = Arc::clone(&self.backend);
            engine.register_fn("commands", move |query: ImmutableString| -> Result<Dynamic, Box<EvalAltResult>> {
                list_host_commands(&backend, query.as_str())
            });
        }
        {
            let backend = Arc::clone(&self.backend);
            engine.register_fn("commands", move || -> Result<Dynamic, Box<EvalAltResult>> {
                list_host_commands(&backend, "")
            });
        }

        let mut scope = Scope::new();
        let dyn_result =
            engine.eval_with_scope::<Dynamic>(&mut scope, script).map_err(|e| format!("rhai error: {e}"))?;
        let result = dynamic_to_json(dyn_result);
        let captured_logs = logs.lock().map(|g| g.clone()).unwrap_or_default();
        Ok(CodeExecReport { result, logs: captured_logs, commands_run: cmd_count.load(Ordering::Relaxed) })
    }
}

fn run_host_cmd(
    backend: &Arc<dyn McpBackend>,
    counter: &Arc<AtomicUsize>,
    max_cmds: usize,
    id: &str,
    params_dyn: Dynamic,
) -> Result<Dynamic, Box<EvalAltResult>> {
    let n = counter.fetch_add(1, Ordering::Relaxed) + 1;
    if n > max_cmds {
        return Err(Box::new(EvalAltResult::ErrorRuntime(
            Dynamic::from(format!("command budget exceeded (max {max_cmds} commands per execute call)")),
            rhai::Position::NONE,
        )));
    }
    let params_val: Value = from_dynamic(&params_dyn).map_err(|e| {
        Box::new(EvalAltResult::ErrorRuntime(
            Dynamic::from(format!("invalid params for `{id}`: {e}")),
            rhai::Position::NONE,
        ))
    })?;
    let out = backend.execute_command(id, params_val).map_err(|e| {
        Box::new(EvalAltResult::ErrorRuntime(
            Dynamic::from(format!("command `{id}` failed: {e}")),
            rhai::Position::NONE,
        ))
    })?;
    to_dynamic(&out).map_err(|e| {
        Box::new(EvalAltResult::ErrorRuntime(
            Dynamic::from(format!("failed to convert result of `{id}`: {e}")),
            rhai::Position::NONE,
        ))
    })
}

fn list_host_commands(backend: &Arc<dyn McpBackend>, query: &str) -> Result<Dynamic, Box<EvalAltResult>> {
    let infos = backend.list_commands().map_err(|e| {
        Box::new(EvalAltResult::ErrorRuntime(Dynamic::from(format!("list_commands failed: {e}")), rhai::Position::NONE))
    })?;
    let q = query.trim().to_ascii_lowercase();
    let filtered: Vec<Value> = infos
        .into_iter()
        .filter(|c| {
            q.is_empty()
                || c.id.to_ascii_lowercase().contains(&q)
                || c.label.to_ascii_lowercase().contains(&q)
                || c.summary.to_ascii_lowercase().contains(&q)
        })
        .map(|c| {
            json!({
                "id": c.id,
                "label": c.label,
                "summary": c.summary,
                "enabled": c.enabled,
            })
        })
        .collect();
    to_dynamic(Value::Array(filtered)).map_err(|e| {
        Box::new(EvalAltResult::ErrorRuntime(
            Dynamic::from(format!("failed to convert commands: {e}")),
            rhai::Position::NONE,
        ))
    })
}

fn dynamic_to_json(val: Dynamic) -> Value {
    if val.is_unit() {
        return Value::Null;
    }
    from_dynamic::<Value>(&val).unwrap_or_else(|_| Value::String(val.to_string()))
}
