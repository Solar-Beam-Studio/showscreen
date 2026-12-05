use showscreen::{
    a11y::SyntheticUiTree,
    ai_bridge::{call_bridge_at, mcp_tool_definitions, start_bridge},
    capture::SyntheticCapture,
    host::{HostCommand, HostConfig, HostPhase, start_host},
    input::{RecordedInput, RecordingInput},
    protocol::{AiMode, MouseBtn, PermissionLevel, VideoCodecKind},
    transport::NetworkMode,
    viewer::{AiToolRequest, ViewerConfig, ViewerPhase, connect_viewer},
};
use std::sync::{Arc, atomic::Ordering};
use std::time::Duration;

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn full_p2p_session_security_and_ai_bridge_e2e() {
    let recorder = RecordingInput::default();
    let recorded_events = recorder.events.clone();
    let ui_tree = Arc::new(SyntheticUiTree::new(false));

    let host_cfg = HostConfig {
        host_label: "Test User Laptop".to_string(),
        network_mode: NetworkMode::LanOnly,
        auto_accept: false,
        initial_permission: PermissionLevel::ViewOnly,
        max_width: 640,
        fps: 20,
        bitrate_bps: 1_500_000,
        codec: VideoCodecKind::H264,
    };

    let host = start_host(
        host_cfg,
        Box::new(SyntheticCapture::new(640, 360)),
        Box::new(recorder),
        ui_tree.clone(),
    )
    .await
    .expect("host should start");

    let invite = host.snapshot().invite_code;
    assert!(invite.starts_with("SHOW-"));

    // 1. Connect viewer (starts awaiting explicit host approval)
    let viewer = connect_viewer(ViewerConfig {
        invite_code: invite.clone(),
        helper_name: "Alex".to_string(),
        network_mode: NetworkMode::LanOnly,
        initial_ai_mode: AiMode::Copilot,
        prefer_lossless: false,
    })
    .await
    .expect("viewer should start");

    // Wait for host to see PendingApproval and verify matching 4-char SAS code on both sides.
    let mut host_sas = String::new();
    for _ in 0..80 {
        if let HostPhase::PendingApproval(req) = host.snapshot().phase {
            assert_eq!(req.helper_name, "Alex");
            host_sas = req.sas_code;
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert_eq!(
        host_sas.len(),
        4,
        "host must enter PendingApproval with 4-char SAS"
    );

    let mut viewer_sas = String::new();
    for _ in 0..80 {
        if let ViewerPhase::AwaitingApproval { sas_code, .. } = viewer.snapshot().phase {
            viewer_sas = sas_code;
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert_eq!(
        host_sas, viewer_sas,
        "both peers must derive the exact same SAS code"
    );

    // 2. Host approves in ViewOnly mode first.
    host.send(HostCommand::ApproveJoin(PermissionLevel::ViewOnly));

    for _ in 0..100 {
        let s = viewer.snapshot();
        if matches!(s.phase, ViewerPhase::Connected) && s.frames_received > 0 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let vsnap = viewer.snapshot();
    assert!(matches!(vsnap.phase, ViewerPhase::Connected));
    assert!(
        vsnap.frames_received > 0,
        "viewer must decode live H.264 frames"
    );
    assert_eq!(vsnap.screen_width, 640);
    assert_eq!(vsnap.screen_height, 360);
    assert!(
        vsnap.path_info.is_direct,
        "LAN P2P connection should report Direct P2P"
    );

    // 3. Start local authenticated AI bridge and test unauthorized token rejection.
    let bridge = start_bridge(viewer.clone())
        .await
        .expect("bridge should bind");
    let bad = call_bridge_at(&bridge.addr, "wrong-token", AiToolRequest::Status)
        .await
        .expect("bridge responds with JSON error");
    assert!(!bad.ok);

    // 4. Test AI Vision (screenshot + crop) and UI Tree (with redacted password field).
    let shot = call_bridge_at(
        &bridge.addr,
        &bridge.token,
        AiToolRequest::Screenshot {
            crop_x: Some(80),
            crop_y: Some(120),
            crop_w: Some(220),
            crop_h: Some(56),
            max_width: None,
        },
    )
    .await
    .unwrap();
    assert!(shot.ok);
    let png_b64 = shot.image_png_base64.expect("screenshot returns PNG");
    let png_bytes =
        base64::Engine::decode(&base64::engine::general_purpose::STANDARD, png_b64).unwrap();
    let img = image::load_from_memory(&png_bytes).unwrap();
    assert_eq!(img.width(), 220);
    assert_eq!(img.height(), 56);

    let tree_resp = call_bridge_at(&bridge.addr, &bridge.token, AiToolRequest::UiTree)
        .await
        .unwrap();
    assert!(tree_resp.ok);
    let tree_json = tree_resp.data.unwrap();
    let nodes = tree_json["nodes"].as_array().unwrap();
    assert!(nodes.iter().any(|n| n["name"] == "Settings"));
    let pw = nodes
        .iter()
        .find(|n| n["name"] == "Wi-Fi Password")
        .unwrap();
    assert_eq!(pw["is_password"], true);
    assert!(pw.get("value").is_none() || pw["value"].is_null());

    // 5. Verify AI click is REFUSED in ViewOnly + Copilot modes.
    let denied = call_bridge_at(
        &bridge.addr,
        &bridge.token,
        AiToolRequest::Click {
            x: 150.0,
            y: 140.0,
            button: MouseBtn::Left,
            double: false,
            normalized: false,
            reason: Some("Click Settings".into()),
            agent: "Claude".into(),
        },
    )
    .await
    .unwrap();
    assert!(!denied.ok, "click must be blocked in ViewOnly/Copilot");
    assert!(recorded_events.lock().unwrap().is_empty());

    // 6. Host upgrades to Guide -> AI highlight succeeds, clicks still blocked!
    host.send(HostCommand::SetPermission(PermissionLevel::Guide));
    tokio::time::sleep(Duration::from_millis(120)).await;
    let hl = call_bridge_at(
        &bridge.addr,
        &bridge.token,
        AiToolRequest::Highlight {
            x: 80.0,
            y: 120.0,
            w: 220.0,
            h: 56.0,
            label: "Click Settings".into(),
            ttl_ms: 4000,
            normalized: false,
            agent: "Claude".into(),
        },
    )
    .await
    .unwrap();
    assert!(hl.ok, "highlight should succeed in Guide mode");
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(host.snapshot().annotations.len(), 1);

    // 7. Host grants Full Control; Helper switches AI to Supervised -> approval card works!
    host.send(HostCommand::SetPermission(PermissionLevel::Control));
    viewer.set_ai_mode(AiMode::Supervised);
    tokio::time::sleep(Duration::from_millis(120)).await;

    let addr = bridge.addr.clone();
    let tok = bridge.token.clone();
    let click_task = tokio::spawn(async move {
        call_bridge_at(
            &addr,
            &tok,
            AiToolRequest::Click {
                x: 190.0,
                y: 148.0,
                button: MouseBtn::Left,
                double: false,
                normalized: false,
                reason: Some("Open Settings".into()),
                agent: "Claude".into(),
            },
        )
        .await
    });

    // Wait for pending approval to appear on viewer and approve it.
    let mut approved = false;
    for _ in 0..60 {
        let pending = viewer.snapshot().pending_approvals;
        if let Some(first) = pending.first() {
            viewer.approve_ai_action(first.id);
            approved = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    assert!(
        approved,
        "supervised AI click must wait for helper approval"
    );
    let click_res = click_task.await.unwrap().unwrap();
    assert!(click_res.ok);
    tokio::time::sleep(Duration::from_millis(120)).await;
    assert!(
        recorded_events
            .lock()
            .unwrap()
            .iter()
            .any(|e| matches!(e, RecordedInput::Click(MouseBtn::Left, _, _, false))),
        "host must inject approved click"
    );

    // 8. Autonomous AI typing into a focused PASSWORD field MUST be blocked by host!
    viewer.set_ai_mode(AiMode::Autonomous);
    ui_tree.password_focused.store(true, Ordering::Relaxed);
    let _ = call_bridge_at(
        &bridge.addr,
        &bridge.token,
        AiToolRequest::TypeText {
            text: "should-not-type".into(),
            reason: None,
            agent: "Claude".into(),
        },
    )
    .await
    .unwrap();
    tokio::time::sleep(Duration::from_millis(120)).await;
    assert!(
        !recorded_events
            .lock()
            .unwrap()
            .iter()
            .any(|e| matches!(e, RecordedInput::Text(_))),
        "host must block AI typing when password field is focused"
    );
    assert!(
        host.snapshot()
            .audit
            .iter()
            .any(|a| a.blocked && a.summary.contains("password")),
        "audit log must record blocked password typing"
    );

    // 9. AI AskUser handoff roundtrip!
    let addr2 = bridge.addr.clone();
    let tok2 = bridge.token.clone();
    let ask_task = tokio::spawn(async move {
        call_bridge_at(
            &addr2,
            &tok2,
            AiToolRequest::AskUser {
                message: "Please type your Wi-Fi password and click Done".into(),
                agent: "Claude".into(),
            },
        )
        .await
    });
    for _ in 0..60 {
        if let Some(prompt) = host.snapshot().pending_prompt {
            host.send(HostCommand::ReplyPrompt {
                id: prompt.id,
                done: true,
                note: Some("Entered".into()),
            });
            break;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    let ask_res = ask_task.await.unwrap().unwrap();
    assert!(ask_res.ok);
    assert_eq!(ask_res.data.unwrap()["done"], true);

    // 10. Host Panic Stop immediately revokes Control, pauses AI, and releases all keys!
    host.panic_stop();
    tokio::time::sleep(Duration::from_millis(120)).await;
    assert_eq!(host.snapshot().permission, PermissionLevel::ViewOnly);
    assert!(host.snapshot().ai_paused);
    assert_eq!(viewer.snapshot().permission, PermissionLevel::ViewOnly);
    assert!(viewer.snapshot().ai_paused_by_host);
    assert!(
        recorded_events
            .lock()
            .unwrap()
            .iter()
            .any(|e| matches!(e, RecordedInput::ReleaseAll)),
        "panic stop must release all held keys"
    );

    // 11. Sanity check MCP tool definitions are complete.
    assert!(mcp_tool_definitions().len() >= 14);

    // 12. Spawn the real `showscreen mcp` stdio binary and verify JSON-RPC 2.0 MCP handshake + tool call.
    let bin = env!("CARGO_BIN_EXE_showscreen").to_string();
    let bridge_file =
        std::env::temp_dir().join(format!("showscreen-mcp-test-{}.json", std::process::id()));
    let discovery = serde_json::json!({
        "addr": bridge.addr,
        "token": bridge.token,
        "pid": std::process::id(),
    });
    std::fs::write(&bridge_file, serde_json::to_vec(&discovery).unwrap()).unwrap();

    let bf = bridge_file.clone();
    let mcp_out = tokio::task::spawn_blocking(move || {
        use std::io::Write;
        let mut child = std::process::Command::new(bin)
            .arg("mcp")
            .env("SHOWSCREEN_BRIDGE_FILE", &bf)
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .spawn()
            .expect("failed to spawn showscreen mcp");
        {
            let stdin = child.stdin.as_mut().unwrap();
            for r in [
                r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2024-11-05","capabilities":{},"clientInfo":{"name":"test","version":"1"}}}"#,
                r#"{"jsonrpc":"2.0","id":2,"method":"tools/list","params":{}}"#,
                r#"{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"showscreen_screenshot","arguments":{"max_width":320}}}"#,
            ] {
                writeln!(stdin, "{r}").unwrap();
            }
        }
        let output = child.wait_with_output().unwrap();
        assert!(output.status.success());
        String::from_utf8(output.stdout).unwrap()
    })
    .await
    .unwrap();

    let lines: Vec<&str> = mcp_out.lines().collect();
    assert_eq!(lines.len(), 3, "expected 3 JSON-RPC replies");
    let init_resp: serde_json::Value = serde_json::from_str(lines[0]).unwrap();
    assert_eq!(init_resp["result"]["serverInfo"]["name"], "showscreen");

    let list_resp: serde_json::Value = serde_json::from_str(lines[1]).unwrap();
    assert!(list_resp["result"]["tools"].as_array().unwrap().len() >= 14);

    let shot_resp: serde_json::Value = serde_json::from_str(lines[2]).unwrap();
    assert_eq!(shot_resp["result"]["isError"], false);
    let blocks = shot_resp["result"]["content"].as_array().unwrap();
    assert_eq!(blocks[0]["type"], "image");
    assert_eq!(blocks[0]["mimeType"], "image/png");

    let _ = std::fs::remove_file(&bridge_file);

    viewer.disconnect();
    host.shutdown();
}
