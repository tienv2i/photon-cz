//! Headless CLI entry point (`photon-cz-cli`) — zero GUI.

use std::ffi::OsString;
use std::io::{BufRead, Write};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use clap::{Parser, Subcommand, ValueEnum};
use photon_cz_automation::{HeadlessRunner, RpcClient};
use photon_cz_engine::{CommandInvocation, CommandSource, Session};
use serde_json::{Value, json};

#[derive(Clone, Copy, Debug, Default, ValueEnum)]
enum Profile {
    #[default]
    Viewer,
    Painter,
}

#[derive(Parser)]
#[command(name = "photon-cz-cli", about = "Headless command-driven engine CLI for photon-cz")]
struct Cli {
    /// Engine profile to run when running standalone (`viewer` or `painter`)
    #[arg(long, value_enum, default_value_t = Profile::Viewer, global = true)]
    profile: Profile,
    /// Attach to a running GUI/daemon control server (e.g. 127.0.0.1:7878) instead of running isolated
    #[arg(long, global = true)]
    attach: Option<String>,
    #[command(subcommand)]
    command: SubCmd,
}

#[derive(Subcommand)]
enum SubCmd {
    /// List all registered engine commands and their JSON schemas
    Commands,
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
    /// Run a JSON-lines RPC server over stdin/stdout
    Serve,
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
        return dispatch_remote(&addr, cmd, reader, out);
    }

    let runner = match profile {
        Profile::Viewer => HeadlessRunner::new(),
        Profile::Painter => HeadlessRunner::from_shared(Arc::new(Mutex::new(Session::painter()))),
    };
    match cmd {
        SubCmd::Commands => {
            let shared = runner.shared();
            let guard = shared.lock().map_err(|_| "session lock poisoned".to_string())?;
            let json = serde_json::to_string_pretty(&guard.command_infos()).map_err(|e| e.to_string())?;
            writeln!(out, "{json}").map_err(|e| e.to_string())?;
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
        SubCmd::Serve => runner.serve(reader, out).map_err(|e| e.to_string())?,
    }
    Ok(())
}

fn dispatch_remote<R: BufRead, W: Write>(addr: &str, cmd: SubCmd, reader: R, out: &mut W) -> Result<(), String> {
    let client = RpcClient::new(addr);
    let val = match cmd {
        SubCmd::Commands => client.call("command.list", json!({})).map_err(|e| e.to_string())?,
        SubCmd::Run { id, params } => {
            let parsed: Value = serde_json::from_str(&params).map_err(|e| format!("invalid params JSON: {e}"))?;
            client.call("command.run", json!({ "command": id, "params": parsed })).map_err(|e| e.to_string())?
        }
        SubCmd::Batch { file } => {
            let cmds = read_batch_file(&file, reader)?;
            client.call("command.batch", json!({ "commands": cmds })).map_err(|e| e.to_string())?
        }
        SubCmd::Serve => return Err("cannot run `serve` with `--attach`".to_string()),
    };
    let json = serde_json::to_string_pretty(&val).map_err(|e| e.to_string())?;
    writeln!(out, "{json}").map_err(|e| e.to_string())?;
    Ok(())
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
        let code = run(["photon-cz-cli", "commands"], Cursor::new(b""), &mut out, &mut err);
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
        let code = run(["photon-cz-cli", "batch", "-"], Cursor::new(&script[..]), &mut batch_out, &mut batch_err);
        assert_eq!(code, 0);
        let outputs: Value = serde_json::from_slice(&batch_out)?;
        assert_eq!(outputs[4]["data"]["values"]["mode"], serde_json::json!("headless"));
        Ok(())
    }
}
