use std::io::Cursor;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use photon_painter_automation::{HeadlessRunner, LiveControlServer, RpcClient, RpcResponse};
use serde_json::json;

#[test]
fn rpc_drives_ui_dialog_and_exports_journal() -> Result<(), Box<dyn std::error::Error>> {
    let input = concat!(
        r#"{"id":1,"method":"command.run","params":{"command":"ui.dialog.open","params":{"kind":"cfg","confirm_command":"config.set"}}}"#,
        "\n",
        r#"{"id":2,"method":"ui.snapshot","params":{}}"#,
        "\n",
        r#"{"id":3,"method":"command.run","params":{"command":"ui.dialog.setField","params":{"field":"key","value":"lang"}}}"#,
        "\n",
        r#"{"id":4,"method":"command.run","params":{"command":"ui.dialog.setField","params":{"field":"value","value":"vi"}}}"#,
        "\n",
        r#"{"id":5,"method":"command.run","params":{"command":"ui.dialog.pressButton","params":{"button_id":"confirm"}}}"#,
        "\n",
        r#"{"id":6,"method":"journal.export","params":{}}"#,
        "\n",
    );
    let mut output = Vec::new();
    let runner = HeadlessRunner::new();
    runner.serve(Cursor::new(input.as_bytes()), &mut output)?;

    let text = String::from_utf8(output)?;
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines.len(), 6);

    let snap: RpcResponse = serde_json::from_str(lines[1])?;
    assert!(snap.ok);
    assert_eq!(snap.result.as_ref().and_then(|v| v["dialogs"].as_array()).map(Vec::len), Some(1));

    let confirm: RpcResponse = serde_json::from_str(lines[4])?;
    assert!(confirm.ok);
    assert_eq!(confirm.result.as_ref().map(|v| &v["data"]["result"]["key"]), Some(&json!("lang")));

    let journal: RpcResponse = serde_json::from_str(lines[5])?;
    assert!(journal.ok);
    assert_eq!(journal.result.as_ref().and_then(|v| v.as_array()).map(Vec::len), Some(5));

    Ok(())
}

#[test]
fn live_tcp_server_notifies_attached_ui_on_cli_command() -> Result<(), Box<dyn std::error::Error>> {
    let runner = HeadlessRunner::new();
    let last_notified = Arc::new(AtomicU64::new(0));
    let notified_clone = Arc::clone(&last_notified);

    let server = LiveControlServer::start(
        0,
        runner.shared(),
        Arc::new(move |rev| {
            notified_clone.store(rev, Ordering::Relaxed);
        }),
    )?;

    let client = RpcClient::new(server.addr().to_string());
    let _ = client
        .call("command.run", json!({ "command": "ui.control.trigger", "params": { "control_id": "theme.light" } }))?;
    assert!(last_notified.load(Ordering::Relaxed) > 1);

    let snap = client.call("ui.snapshot", json!({}))?;
    assert_eq!(snap["theme"], json!("light"));
    Ok(())
}

#[test]
fn virtual_pointer_rpc_uses_lightweight_wake_not_full_notify() -> Result<(), Box<dyn std::error::Error>> {
    let runner = HeadlessRunner::new();
    let full_notifies = Arc::new(AtomicU64::new(0));
    let ptr_wakes = Arc::new(AtomicU64::new(0));
    let fn_clone = Arc::clone(&full_notifies);
    let pw_clone = Arc::clone(&ptr_wakes);

    let server = LiveControlServer::start_with_handlers(
        0,
        runner.shared(),
        Arc::new(move |_| {
            fn_clone.fetch_add(1, Ordering::Relaxed);
        }),
        None,
        Some(Arc::new(move || {
            pw_clone.fetch_add(1, Ordering::Relaxed);
        })),
    )?;

    let client = RpcClient::new(server.addr().to_string());
    let caps = client.call("command.run", json!({ "command": "ui.pointer.capabilities", "params": {} }))?;
    assert_eq!(caps["data"]["live_required"], json!(true));

    let created = client
        .call("command.run", json!({ "command": "ui.pointer.create", "params": { "id": "a", "owner": "t1" } }))?;
    assert_eq!(created["data"]["id"], json!("a"));

    let dispatched = client.call(
        "command.run",
        json!({
            "command": "ui.pointer.dispatch",
            "params": {
                "id": "a",
                "owner": "t1",
                "seq": 1,
                "actions": [{ "kind": "move", "x": 12.0, "y": 34.0 }]
            }
        }),
    )?;
    assert_eq!(dispatched["data"]["status"], json!("queued"));
    assert_eq!(dispatched["data"]["live_required"], json!(true));

    // Virtual pointer commands MUST wake the lightweight pointer handler, never full refresh_snapshot.
    assert!(ptr_wakes.load(Ordering::Relaxed) >= 2);
    assert_eq!(full_notifies.load(Ordering::Relaxed), 0);

    let removed = client
        .call("command.run", json!({ "command": "ui.pointer.remove", "params": { "id": "a", "owner": "t1" } }))?;
    assert_eq!(removed["data"]["removed"], json!(true));
    Ok(())
}
