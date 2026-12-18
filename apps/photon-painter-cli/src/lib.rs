//! Headless CLI entry point (`photon-painter-cli`) — zero GUI.

use std::ffi::OsString;
use std::io::{BufRead, Write};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use clap::{Parser, Subcommand, ValueEnum};
use photon_painter_automation::{HeadlessRunner, RpcClient};
use photon_painter_engine::{CommandInvocation, CommandSource, Session};
use photon_painter_mcp::{LocalSessionBackend, McpServer, RemoteTcpBackend, SandboxLimits};
use serde_json::{Value, json};

#[derive(Clone, Copy, Debug, Default, ValueEnum)]
enum Profile {
    #[default]
    Painter,
}

#[derive(Parser)]
#[command(name = "photon-painter-cli", version, about = "Headless command-driven engine CLI for Photon Painter")]
struct Cli {
    /// Engine profile to run when running standalone (`painter`)
    #[arg(long, value_enum, default_value_t = Profile::Painter, global = true)]
    profile: Profile,
    /// Attach to a running GUI/daemon control server (e.g. `127.0.0.1:7879` or `auto`) instead of running isolated
    #[arg(long, global = true)]
    attach: Option<String>,
    #[command(subcommand)]
    command: SubCmd,
}

#[derive(Subcommand)]
enum SubCmd {
    /// List all registered engine commands and their JSON schemas
    Commands {
        /// Optional substring/keyword filter matched against id, label, and summary
        #[arg(long)]
        query: Option<String>,
        /// Print only matching command IDs (one per line) instead of full JSON
        #[arg(long)]
        names_only: bool,
    },
    /// Execute a single command
    Run {
        /// Stable command id (e.g. ui.dialog.open)
        id: String,
        /// JSON object parameters
        #[arg(long, default_value = "{}")]
        params: String,
    },
    /// Execute a JSON array of CommandInvocation entries from a file (or `-` for stdin)
    Batch {
        /// Path to a JSON script file, or `-` to read from stdin
        file: PathBuf,
    },
    /// Open an image/project and export it to another path/format (shorthand for open + export)
    Convert {
        /// Source image or project path
        input: PathBuf,
        /// Destination output path (format inferred from extension)
        output: PathBuf,
        /// Encoder quality (1..=100) for lossy formats
        #[arg(long)]
        quality: Option<u8>,
    },
    /// Run a JSON-lines RPC server over stdin/stdout
    Serve,
    /// Run a Cloudflare-style MCP Code Mode server (Rhai `search` + `execute`) over stdio
    Mcp {
        /// Maximum engine commands allowed per single `execute` call (default: 256)
        #[arg(long)]
        max_commands: Option<usize>,
        /// Maximum Rhai operations allowed per single `execute` call (default: 50000)
        #[arg(long)]
        max_operations: Option<u64>,
    },
    /// Trigger an attached GUI window to capture a PNG screenshot (window-focus independent)
    Screenshot {
        /// Output PNG file path
        path: PathBuf,
        /// Timeout in milliseconds waiting for GUI framebuffer capture
        #[arg(long, default_value_t = 5000)]
        timeout_ms: u64,
    },
}

/// Runs the CLI without panicking on invalid arguments.
pub fn run<I, T, R, W>(args: I, reader: R, out: &mut W, err: &mut dyn Write) -> i32
where
    I: IntoIterator<Item = T>,
    T: Into<OsString> + Clone,
    R: BufRead,
    W: Write,
{
    let cli = match Cli::try_parse_from(args) {
        Ok(c) => c,
        Err(e) => {
            let target: &mut dyn Write = if e.use_stderr() { err } else { out };
            let _ = write!(target, "{e}");
            return e.exit_code();
        }
    };

    if let Err(msg) = dispatch(cli.profile, cli.attach, cli.command, reader, out) {
        let _ = writeln!(err, "error: {msg}");
        return 1;
    }
    0
}

fn dispatch<R: BufRead, W: Write>(
    profile: Profile,
    attach: Option<String>,
    cmd: SubCmd,
    reader: R,
    out: &mut W,
) -> Result<(), String> {
    if let Some(addr) = attach {
        let resolved = if addr.eq_ignore_ascii_case("auto") {
            let info =
                photon_painter_automation::probe_live_instance(&photon_painter_automation::default_instance_file())
                    .ok_or_else(|| "no live photon-painter instance found for `--attach auto`".to_string())?;
            format!("127.0.0.1:{}", info.port)
        } else {
            addr
        };
        return dispatch_remote(&resolved, cmd, reader, out);
    }

    let runner = match profile {
        Profile::Painter => HeadlessRunner::from_shared(Arc::new(Mutex::new(Session::painter()))),
    };
    match cmd {
        SubCmd::Commands { query, names_only } => {
            let shared = runner.shared();
            let guard = shared.lock().map_err(|_| "session lock poisoned".to_string())?;
            let val = serde_json::to_value(guard.command_infos()).map_err(|e| e.to_string())?;
            write_filtered_commands(&val, query.as_deref(), names_only, out)?;
        }
        SubCmd::Run { id, params } => {
            let val: Value = serde_json::from_str(&params).map_err(|e| format!("invalid params JSON: {e}"))?;
            let shared = runner.shared();
            let mut guard = shared.lock().map_err(|_| "session lock poisoned".to_string())?;
            let result =
                guard.execute_from(CommandSource::Cli, CommandInvocation::new(id, val)).map_err(|e| e.to_string())?;
            let json = serde_json::to_string_pretty(&result).map_err(|e| e.to_string())?;
            writeln!(out, "{json}").map_err(|e| e.to_string())?;
        }
        SubCmd::Batch { file } => run_batch(&runner, &file, reader, out)?,
        SubCmd::Convert { input, output, quality } => {
            let cmds = build_convert_commands(&input, &output, quality)?;
            let shared = runner.shared();
            let mut guard = shared.lock().map_err(|_| "session lock poisoned".to_string())?;
            let outputs = guard.execute_batch_from(CommandSource::Cli, &cmds).map_err(|e| e.to_string())?;
            let json = serde_json::to_string_pretty(&outputs).map_err(|e| e.to_string())?;
            writeln!(out, "{json}").map_err(|e| e.to_string())?;
        }
        SubCmd::Serve => runner.serve(reader, out).map_err(|e| e.to_string())?,
        SubCmd::Mcp { max_commands, max_operations } => {
            let limits = build_sandbox_limits(max_commands, max_operations);
            let server = McpServer::new(Arc::new(LocalSessionBackend::new(runner.shared()))).with_limits(limits);
            server.serve(reader, out).map_err(|e| e.to_string())?;
        }
        SubCmd::Screenshot { .. } => {
            return Err("`screenshot` requires `--attach <control_addr>` targeting a live GUI window (for headless raster export use `run` or `batch` with `painter.doc.export`)".to_string());
        }
    }
    Ok(())
}

fn dispatch_remote<R: BufRead, W: Write>(addr: &str, cmd: SubCmd, reader: R, out: &mut W) -> Result<(), String> {
    let client = RpcClient::new(addr);
    let val = match cmd {
        SubCmd::Commands { query, names_only } => {
            let list = client.call("command.list", json!({})).map_err(|e| e.to_string())?;
            write_filtered_commands(&list, query.as_deref(), names_only, out)?;
            return Ok(());
        }
        SubCmd::Run { id, params } => {
            let parsed: Value = serde_json::from_str(&params).map_err(|e| format!("invalid params JSON: {e}"))?;
            client.call("command.run", json!({ "command": id, "params": parsed })).map_err(|e| e.to_string())?
        }
        SubCmd::Batch { file } => {
            let cmds = read_batch_file(&file, reader)?;
            client.call("command.batch", json!({ "commands": cmds })).map_err(|e| e.to_string())?
        }
        SubCmd::Convert { input, output, quality } => {
            let cmds = build_convert_commands(&input, &output, quality)?;
            client.call("command.batch", json!({ "commands": cmds })).map_err(|e| e.to_string())?
        }
        SubCmd::Serve => return Err("cannot run `serve` with `--attach`".to_string()),
        SubCmd::Mcp { max_commands, max_operations } => {
            let limits = build_sandbox_limits(max_commands, max_operations);
            let server = McpServer::new(Arc::new(RemoteTcpBackend::new(addr))).with_limits(limits);
            server.serve(reader, out).map_err(|e| e.to_string())?;
            return Ok(());
        }
        SubCmd::Screenshot { path, timeout_ms } => capture_remote_screenshot(&client, path, timeout_ms)?,
    };
    let json = serde_json::to_string_pretty(&val).map_err(|e| e.to_string())?;
    writeln!(out, "{json}").map_err(|e| e.to_string())?;
    Ok(())
}

fn build_sandbox_limits(max_commands: Option<usize>, max_operations: Option<u64>) -> SandboxLimits {
    let mut limits = SandboxLimits::default();
    if let Some(mc) = max_commands {
        limits.max_commands = mc.max(1);
    }
    if let Some(mo) = max_operations {
        limits.max_operations = mo.max(1);
    }
    limits
}

fn abs_path_str(path: &std::path::Path) -> Result<String, String> {
    let abs = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir().map_err(|e| e.to_string())?.join(path)
    };
    Ok(abs.to_string_lossy().into_owned())
}

fn build_convert_commands(
    input: &std::path::Path,
    output: &std::path::Path,
    quality: Option<u8>,
) -> Result<Vec<CommandInvocation>, String> {
    let in_str = abs_path_str(input)?;
    let out_str = abs_path_str(output)?;
    let mut export_params = serde_json::Map::new();
    export_params.insert("path".to_string(), json!(out_str));
    if let Some(q) = quality {
        export_params.insert("quality".to_string(), json!(q.clamp(1, 100)));
    }
    Ok(vec![
        CommandInvocation::new("painter.doc.open", json!({ "path": in_str })),
        CommandInvocation::new("painter.doc.export", Value::Object(export_params)),
    ])
}

fn write_filtered_commands<W: Write>(
    val: &Value,
    query: Option<&str>,
    names_only: bool,
    out: &mut W,
) -> Result<(), String> {
    let arr = val.as_array().ok_or_else(|| "expected JSON array of commands".to_string())?;
    let tokens: Vec<String> = query.unwrap_or("").split_whitespace().map(|t| t.to_ascii_lowercase()).collect();
    let filtered: Vec<&Value> = arr
        .iter()
        .filter(|c| {
            if tokens.is_empty() {
                return true;
            }
            let hay = format!(
                "{} {} {}",
                c.get("id").and_then(Value::as_str).unwrap_or(""),
                c.get("label").and_then(Value::as_str).unwrap_or(""),
                c.get("summary").and_then(Value::as_str).unwrap_or(""),
            )
            .to_ascii_lowercase();
            tokens.iter().all(|t| hay.contains(t.as_str()))
        })
        .collect();
    if names_only {
        for c in filtered {
            if let Some(id) = c.get("id").and_then(Value::as_str) {
                writeln!(out, "{id}").map_err(|e| e.to_string())?;
            }
        }
    } else {
        let json = serde_json::to_string_pretty(&filtered).map_err(|e| e.to_string())?;
        writeln!(out, "{json}").map_err(|e| e.to_string())?;
    }
    Ok(())
}

fn capture_remote_screenshot(client: &RpcClient, path: PathBuf, timeout_ms: u64) -> Result<Value, String> {
    let abs_path =
        if path.is_absolute() { path } else { std::env::current_dir().map_err(|e| e.to_string())?.join(path) };
    let abs_str = abs_path.to_string_lossy().into_owned();
    let queued = client
        .call("command.run", json!({ "command": "ui.debug.screenshot", "params": { "path": abs_str } }))
        .map_err(|e| e.to_string())?;
    let req_id = queued["data"]["id"].as_u64().ok_or_else(|| "missing screenshot request id".to_string())?;

    let deadline = std::time::Instant::now() + std::time::Duration::from_millis(timeout_ms.max(200));
    while std::time::Instant::now() < deadline {
        let ui_val = client.call("ui.snapshot", json!({})).map_err(|e| e.to_string())?;
        if let Some(report) = ui_val.get("last_screenshot")
            && report.get("id").and_then(Value::as_u64) == Some(req_id)
        {
            if report.get("ok").and_then(Value::as_bool) != Some(true) {
                let err = report.get("error").and_then(Value::as_str).unwrap_or("screenshot capture failed");
                return Err(err.to_string());
            }
            return Ok(report.clone());
        }
        std::thread::sleep(std::time::Duration::from_millis(25));
    }
    Err(format!("timed out after {timeout_ms} ms waiting for GUI screenshot `{abs_str}`"))
}

fn read_batch_file<R: BufRead>(file: &PathBuf, mut reader: R) -> Result<Vec<CommandInvocation>, String> {
    let raw = if file.as_os_str() == "-" {
        let mut s = String::new();
        reader.read_to_string(&mut s).map_err(|e| e.to_string())?;
        s
    } else {
        std::fs::read_to_string(file).map_err(|e| e.to_string())?
    };
    serde_json::from_str(&raw).map_err(|e| format!("invalid batch JSON: {e}"))
}

fn run_batch<R: BufRead, W: Write>(
    runner: &HeadlessRunner,
    file: &PathBuf,
    reader: R,
    out: &mut W,
) -> Result<(), String> {
    let cmds = read_batch_file(file, reader)?;
    let shared = runner.shared();
    let mut guard = shared.lock().map_err(|_| "session lock poisoned".to_string())?;
    let outputs = guard.execute_batch_from(CommandSource::Cli, &cmds).map_err(|e| e.to_string())?;
    let json = serde_json::to_string_pretty(&outputs).map_err(|e| e.to_string())?;
    writeln!(out, "{json}").map_err(|e| e.to_string())?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn cli_commands_and_batch_work_without_gui() -> Result<(), Box<dyn std::error::Error>> {
        let mut out = Vec::new();
        let mut err = Vec::new();
        let code = run(["photon-painter-cli", "commands"], Cursor::new(b""), &mut out, &mut err);
        assert_eq!(code, 0);
        let specs: Value = serde_json::from_slice(&out)?;
        assert!(specs.as_array().is_some_and(|a| !a.is_empty()));

        let script = br#"[
            {"id":"ui.dialog.open","params":{"kind":"settings","confirm_command":"config.set"}},
            {"id":"ui.dialog.setField","params":{"field":"key","value":"mode"}},
            {"id":"ui.dialog.setField","params":{"field":"value","value":"headless"}},
            {"id":"ui.dialog.pressButton","params":{"button_id":"confirm"}},
            {"id":"config.get","params":{}}
        ]"#;
        let mut batch_out = Vec::new();
        let mut batch_err = Vec::new();
        let code = run(["photon-painter-cli", "batch", "-"], Cursor::new(&script[..]), &mut batch_out, &mut batch_err);
        assert_eq!(code, 0);
        let outputs: Value = serde_json::from_slice(&batch_out)?;
        assert_eq!(outputs[4]["data"]["values"]["mode"], serde_json::json!("headless"));

        // Verify `ui.debug.screenshot` + `ui.debug.completeScreenshot` round-trip via RPC server & CLI screenshot helper
        let session = Arc::new(Mutex::new(Session::painter()));
        let srv = photon_painter_automation::LiveControlServer::start(0, Arc::clone(&session), Arc::new(|_| {}))?;
        let client = RpcClient::new(srv.addr().to_string());
        let session_clone = Arc::clone(&session);
        std::thread::spawn(move || {
            for _ in 0..100 {
                std::thread::sleep(std::time::Duration::from_millis(10));
                if let Ok(mut g) = session_clone.lock()
                    && let Some(req) =
                        g.slot::<photon_painter_engine::UiState>().ok().and_then(|u| u.pending_screenshot.clone())
                {
                    let _ = g.execute(CommandInvocation::new(
                        "ui.debug.completeScreenshot",
                        json!({ "id": req.id, "path": req.path, "width": 800, "height": 600, "ok": true }),
                    ));
                    break;
                }
            }
        });
        let report = capture_remote_screenshot(&client, PathBuf::from("/tmp/a.png"), 2000)?;
        assert_eq!(report["ok"], json!(true));
        assert_eq!(report["width"], json!(800));
        assert_eq!(report["height"], json!(600));
        Ok(())
    }

    #[test]
    fn cli_commands_filter_and_version_work() {
        let mut out = Vec::new();
        let mut err = Vec::new();
        let code = run(
            ["photon-painter-cli", "commands", "--query", "painter.doc.new", "--names-only"],
            Cursor::new(b""),
            &mut out,
            &mut err,
        );
        assert_eq!(code, 0);
        let text = String::from_utf8_lossy(&out);
        assert!(text.lines().any(|l| l == "painter.doc.new"));
        assert!(!text.lines().any(|l| l == "painter.layer.add"));

        let mut v_out = Vec::new();
        let mut v_err = Vec::new();
        let v_code = run(["photon-painter-cli", "--version"], Cursor::new(b""), &mut v_out, &mut v_err);
        assert_eq!(v_code, 0);
        assert!(String::from_utf8_lossy(&v_out).contains("photon-painter-cli"));
    }
}
