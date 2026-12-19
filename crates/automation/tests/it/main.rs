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

#[test]
fn swarm_two_isolated_instances_run_concurrently_without_interference() -> Result<(), Box<dyn std::error::Error>> {
    use photon_painter_automation::{InstanceGuard, probe_live_instance};

    let base_dir = std::env::temp_dir().join(format!("photon_painter_swarm_v2_iso_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base_dir);
    std::fs::create_dir_all(&base_dir)?;

    let runner_a = HeadlessRunner::new();
    let runner_b = HeadlessRunner::new();
    let srv_a = LiveControlServer::start(0, runner_a.shared(), Arc::new(|_| {}))?;
    let srv_b = LiveControlServer::start(0, runner_b.shared(), Arc::new(|_| {}))?;
    assert_ne!(srv_a.addr().port(), srv_b.addr().port());

    let inst_a = base_dir.join("worker_a/instance.json");
    let inst_b = base_dir.join("worker_b/instance.json");
    let _guard_a = InstanceGuard::acquire(inst_a.clone(), srv_a.addr().port())?;
    let _guard_b = InstanceGuard::acquire(inst_b.clone(), srv_b.addr().port())?;
    assert_eq!(probe_live_instance(&inst_a).map(|i| i.port), Some(srv_a.addr().port()));
    assert_eq!(probe_live_instance(&inst_b).map(|i| i.port), Some(srv_b.addr().port()));

    let addr_a = srv_a.addr().to_string();
    let addr_b = srv_b.addr().to_string();
    let out_a = base_dir.join("worker_a/out.png");
    let out_b = base_dir.join("worker_b/out.png");
    let out_a_cl = out_a.clone();
    let out_b_cl = out_b.clone();

    let t_a = std::thread::spawn(move || -> Result<(), String> {
        let c = RpcClient::new(addr_a);
        c.call(
            "command.run",
            json!({ "command": "painter.doc.new", "params": { "width": 120, "height": 80, "title": "DocA" } }),
        )
        .map_err(|e| e.to_string())?;
        c.call(
            "command.run",
            json!({ "command": "painter.colors.set", "params": { "target": "fg", "color": [220, 30, 30, 255] } }),
        )
        .map_err(|e| e.to_string())?;
        c.call("command.run", json!({ "command": "painter.stroke.apply", "params": { "points": [[10.0, 10.0], [60.0, 40.0]], "size": 8.0 } }))
            .map_err(|e| e.to_string())?;
        let exp = c
            .call(
                "command.run",
                json!({ "command": "painter.doc.export", "params": { "path": out_a_cl.to_string_lossy() } }),
            )
            .map_err(|e| e.to_string())?;
        if exp["data"]["width"] != json!(120) || exp["data"]["height"] != json!(80) {
            return Err(format!("unexpected Worker A export: {exp}"));
        }
        Ok(())
    });

    let t_b = std::thread::spawn(move || -> Result<(), String> {
        let c = RpcClient::new(addr_b);
        c.call(
            "command.run",
            json!({ "command": "painter.doc.new", "params": { "width": 64, "height": 96, "title": "DocB" } }),
        )
        .map_err(|e| e.to_string())?;
        c.call(
            "command.run",
            json!({ "command": "painter.colors.set", "params": { "target": "fg", "color": [30, 190, 60, 255] } }),
        )
        .map_err(|e| e.to_string())?;
        c.call("command.run", json!({ "command": "painter.stroke.apply", "params": { "points": [[8.0, 8.0], [40.0, 72.0]], "size": 6.0 } }))
            .map_err(|e| e.to_string())?;
        let exp = c
            .call(
                "command.run",
                json!({ "command": "painter.doc.export", "params": { "path": out_b_cl.to_string_lossy() } }),
            )
            .map_err(|e| e.to_string())?;
        if exp["data"]["width"] != json!(64) || exp["data"]["height"] != json!(96) {
            return Err(format!("unexpected Worker B export: {exp}"));
        }
        Ok(())
    });

    assert!(t_a.join().map_err(|_| "worker A panicked")?.is_ok());
    assert!(t_b.join().map_err(|_| "worker B panicked")?.is_ok());
    assert!(out_a.is_file() && out_b.is_file());
    assert_ne!(std::fs::read(&out_a)?, std::fs::read(&out_b)?);

    let _ = std::fs::remove_dir_all(&base_dir);
    Ok(())
}

#[test]
fn swarm_two_pointers_shared_instance_lease_contention_timeout_and_cancel() -> Result<(), Box<dyn std::error::Error>> {
    let runner = HeadlessRunner::new();
    {
        let shared = runner.shared();
        let mut g = shared.lock().map_err(|_| "lock")?;
        g.slot_mut::<photon_painter_engine::VirtualPointerSlot>()?.set_live_context(
            "iced-wgpu-swarm",
            [800.0, 600.0],
            1.0,
            5,
        );
    }
    let server = LiveControlServer::start(0, runner.shared(), Arc::new(|_| {}))?;
    let client_a = RpcClient::new(server.addr().to_string());
    let client_b = RpcClient::new(server.addr().to_string());

    client_a.call("command.run", json!({ "command": "painter.doc.new", "params": { "width": 128, "height": 128 } }))?;
    client_a
        .call("command.run", json!({ "command": "ui.pointer.create", "params": { "id": "a", "owner": "agent_a" } }))?;
    client_b
        .call("command.run", json!({ "command": "ui.pointer.create", "params": { "id": "b", "owner": "agent_b" } }))?;

    // Both pointers can inspect concurrently.
    let insp_a = client_a.call("command.run", json!({ "command": "ui.pointer.inspect", "params": { "id": "a" } }))?;
    let insp_b = client_b.call("command.run", json!({ "command": "ui.pointer.inspect", "params": { "id": "b" } }))?;
    assert_eq!(insp_a["data"]["layout_rev"], json!(5));
    assert_eq!(insp_b["data"]["layout_rev"], json!(5));

    // Agent A starts a drag with short lease timeout (60ms) -> acquires write lease.
    client_a.call(
        "command.run",
        json!({
            "command": "ui.pointer.dispatch",
            "params": {
                "id": "a", "owner": "agent_a", "seq": 1, "layout_rev": 5, "timeout_ms": 60,
                "actions": [
                    { "kind": "move", "x": 40.0, "y": 40.0 },
                    { "kind": "down", "button": "left" }
                ]
            }
        }),
    )?;

    // Agent B is rejected with `busy` while A holds write lease.
    let busy_b = client_b.call(
        "command.run",
        json!({
            "command": "ui.pointer.dispatch",
            "params": {
                "id": "b", "owner": "agent_b", "seq": 1, "layout_rev": 5,
                "actions": [{ "kind": "click", "x": 100.0, "y": 100.0 }]
            }
        }),
    );
    assert!(busy_b.is_err(), "Agent B must receive busy while Agent A holds drag lease");

    // Direct tool/doc switch commands are also guarded during active drag lease.
    let guarded_tool =
        client_b.call("command.run", json!({ "command": "painter.tool.select", "params": { "tool": "eraser" } }));
    assert!(guarded_tool.is_err(), "direct tool switch must be blocked while virtual drag lease is active");

    // Simulate dead Agent A (no `up` / `cancel`) -> lease auto-expires after 60ms!
    std::thread::sleep(std::time::Duration::from_millis(85));
    let insp_after =
        client_b.call("command.run", json!({ "command": "ui.pointer.inspect", "params": { "id": "b" } }))?;
    assert!(insp_after["data"]["active_write_lease"].is_null(), "stale lease must auto-expire");

    // Now Agent B can dispatch cleanly and direct tool select works again.
    client_b.call(
        "command.run",
        json!({
            "command": "ui.pointer.dispatch",
            "params": {
                "id": "b", "owner": "agent_b", "seq": 1, "layout_rev": 5,
                "actions": [{ "kind": "click", "x": 100.0, "y": 100.0 }]
            }
        }),
    )?;
    client_b.call("command.run", json!({ "command": "painter.tool.select", "params": { "tool": "eraser" } }))?;
    Ok(())
}
