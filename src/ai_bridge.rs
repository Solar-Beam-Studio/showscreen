use crate::protocol::ct_eq;
use crate::viewer::{AiToolRequest, AiToolResponse, ViewerHandle};
use anyhow::{Context, Result, bail, ensure};
use data_encoding::BASE32_NOPAD;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::path::PathBuf;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::{TcpListener, TcpStream};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BridgeDiscovery {
    pub addr: String,
    pub token: String,
    pub pid: u32,
}

#[derive(Debug, Serialize, Deserialize)]
struct BridgeEnvelope {
    token: String,
    request: AiToolRequest,
}

pub fn bridge_file_path() -> Result<PathBuf> {
    if let Ok(custom) = std::env::var("SHOWSCREEN_BRIDGE_FILE")
        && !custom.trim().is_empty()
    {
        return Ok(PathBuf::from(custom));
    }
    let dir =
        if let Some(proj) = directories::ProjectDirs::from("studio", "SolarBeam", "ShowScreen") {
            proj.runtime_dir()
                .map(PathBuf::from)
                .unwrap_or_else(|| proj.data_local_dir().to_path_buf())
        } else {
            std::env::temp_dir().join("showscreen")
        };
    Ok(dir.join("bridge.json"))
}

fn write_owner_only(path: &PathBuf, bytes: &[u8]) -> Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    #[cfg(unix)]
    {
        use std::io::Write;
        use std::os::unix::fs::OpenOptionsExt;
        let _ = std::fs::remove_file(path);
        let mut f = std::fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .open(path)?;
        f.write_all(bytes)?;
    }
    #[cfg(not(unix))]
    {
        std::fs::write(path, bytes)?;
    }
    Ok(())
}

/// Guard that cleans up the discovery file when the viewer session closes.
pub struct AiBridgeServer {
    pub addr: String,
    pub token: String,
    discovery_path: PathBuf,
    task: tokio::task::JoinHandle<()>,
}

impl Drop for AiBridgeServer {
    fn drop(&mut self) {
        self.task.abort();
        let _ = std::fs::remove_file(&self.discovery_path);
    }
}

/// Starts a loopback-only authenticated JSON-line IPC server so local AI tools (`showscreen mcp`
/// and `showscreen ai ...`) can inspect and control the active remote session.
pub async fn start_bridge(viewer: ViewerHandle) -> Result<AiBridgeServer> {
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .context("failed to bind local AI bridge")?;
    let addr = listener.local_addr()?.to_string();

    let mut raw_token = [0u8; 32];
    rand::fill(&mut raw_token);
    let token = BASE32_NOPAD.encode(&raw_token);

    let discovery_path = bridge_file_path()?;
    let info = BridgeDiscovery {
        addr: addr.clone(),
        token: token.clone(),
        pid: std::process::id(),
    };
    write_owner_only(&discovery_path, &serde_json::to_vec_pretty(&info)?)?;

    let expected_token = token.clone();
    let task = tokio::spawn(async move {
        loop {
            let Ok((stream, _)) = listener.accept().await else {
                break;
            };
            let v = viewer.clone();
            let tok = expected_token.clone();
            tokio::spawn(async move {
                let _ = handle_bridge_client(stream, v, tok).await;
            });
        }
    });

    Ok(AiBridgeServer {
        addr,
        token,
        discovery_path,
        task,
    })
}

async fn handle_bridge_client(
    stream: TcpStream,
    viewer: ViewerHandle,
    expected_token: String,
) -> Result<()> {
    let (read_half, mut write_half) = stream.into_split();
    let mut reader = BufReader::new(read_half);
    let mut line = String::new();
    let n = reader.read_line(&mut line).await?;
    if n == 0 {
        return Ok(());
    }
    let resp = match serde_json::from_str::<BridgeEnvelope>(&line) {
        Ok(env) => {
            if !ct_eq(env.token.as_bytes(), expected_token.as_bytes()) {
                AiToolResponse {
                    ok: false,
                    message: Some("Unauthorized local bridge token".to_string()),
                    data: None,
                    image_png_base64: None,
                }
            } else {
                viewer.execute_ai_tool(env.request).await
            }
        }
        Err(e) => AiToolResponse {
            ok: false,
            message: Some(format!("Invalid bridge request: {e}")),
            data: None,
            image_png_base64: None,
        },
    };
    let mut payload = serde_json::to_vec(&resp)?;
    payload.push(b'\n');
    write_half.write_all(&payload).await?;
    write_half.flush().await?;
    Ok(())
}

/// Calls the currently running ShowScreen viewer's local AI bridge.
pub async fn call_bridge(request: AiToolRequest) -> Result<AiToolResponse> {
    let path = bridge_file_path()?;
    let raw = std::fs::read(&path).with_context(|| {
        format!(
            "No active ShowScreen viewer session found (expected {}). Connect to a remote screen first.",
            path.display()
        )
    })?;
    let info: BridgeDiscovery = serde_json::from_slice(&raw)?;
    call_bridge_at(&info.addr, &info.token, request).await
}

pub async fn call_bridge_at(
    addr: &str,
    token: &str,
    request: AiToolRequest,
) -> Result<AiToolResponse> {
    let mut stream = TcpStream::connect(addr)
        .await
        .with_context(|| format!("failed to connect to ShowScreen AI bridge at {addr}"))?;
    let env = BridgeEnvelope {
        token: token.to_string(),
        request,
    };
    let mut bytes = serde_json::to_vec(&env)?;
    bytes.push(b'\n');
    stream.write_all(&bytes).await?;
    stream.flush().await?;

    let mut reader = BufReader::new(stream);
    let mut line = String::new();
    let n = reader.read_line(&mut line).await?;
    ensure!(n > 0, "ShowScreen AI bridge closed connection");
    let resp: AiToolResponse = serde_json::from_str(&line)?;
    Ok(resp)
}

/// Ready-to-paste MCP server configuration for Claude Code, Codex, Cursor, or Glyphae.
pub fn mcp_config_snippet() -> String {
    let exe = std::env::current_exe()
        .ok()
        .and_then(|p| p.to_str().map(str::to_string))
        .unwrap_or_else(|| "showscreen".to_string());
    serde_json::to_string_pretty(&json!({
        "mcpServers": {
            "showscreen": {
                "command": exe,
                "args": ["mcp"]
            }
        }
    }))
    .unwrap_or_default()
}

/// Standard Model Context Protocol (MCP) JSON-RPC 2.0 server over stdio.
/// Connects any AI agent (Glyphae, Claude Code, Codex, Cursor) to the active ShowScreen session.
pub async fn run_mcp_stdio() -> Result<()> {
    let stdin = tokio::io::stdin();
    let mut stdout = tokio::io::stdout();
    let mut reader = BufReader::new(stdin);
    let mut line = String::new();

    loop {
        line.clear();
        let n = reader.read_line(&mut line).await?;
        if n == 0 {
            break;
        }
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let msg: Value = match serde_json::from_str(trimmed) {
            Ok(v) => v,
            Err(e) => {
                let err = json!({
                    "jsonrpc": "2.0",
                    "id": Value::Null,
                    "error": { "code": -32700, "message": format!("Parse error: {e}") }
                });
                write_mcp_line(&mut stdout, &err).await?;
                continue;
            }
        };

        let id = msg.get("id").cloned();
        let method = msg.get("method").and_then(Value::as_str).unwrap_or("");
        let params = msg.get("params").cloned().unwrap_or(Value::Null);

        // Notifications carry no `id` and expect no reply.
        if id.is_none() {
            continue;
        }
        let id = id.unwrap();

        let response = match method {
            "initialize" => json!({
                "jsonrpc": "2.0",
                "id": id,
                "result": {
                    "protocolVersion": "2024-11-05",
                    "capabilities": {
                        "tools": {}
                    },
                    "serverInfo": {
                        "name": "showscreen",
                        "version": crate::version()
                    }
                }
            }),
            "ping" => json!({
                "jsonrpc": "2.0",
                "id": id,
                "result": {}
            }),
            "tools/list" => json!({
                "jsonrpc": "2.0",
                "id": id,
                "result": {
                    "tools": mcp_tool_definitions()
                }
            }),
            "tools/call" => {
                let name = params.get("name").and_then(Value::as_str).unwrap_or("");
                let args = params
                    .get("arguments")
                    .cloned()
                    .unwrap_or_else(|| json!({}));
                match dispatch_mcp_tool(name, args).await {
                    Ok(resp) => {
                        let mut content = Vec::new();
                        if let Some(b64) = resp.image_png_base64 {
                            content.push(json!({
                                "type": "image",
                                "data": b64,
                                "mimeType": "image/png"
                            }));
                        }
                        let text = match (&resp.message, &resp.data) {
                            (Some(m), Some(d)) => {
                                format!(
                                    "{m}\n{}",
                                    serde_json::to_string_pretty(d).unwrap_or_default()
                                )
                            }
                            (Some(m), None) => m.clone(),
                            (None, Some(d)) => serde_json::to_string_pretty(d).unwrap_or_default(),
                            (None, None) => {
                                if resp.ok {
                                    "ok".to_string()
                                } else {
                                    "error".to_string()
                                }
                            }
                        };
                        content.push(json!({ "type": "text", "text": text }));
                        json!({
                            "jsonrpc": "2.0",
                            "id": id,
                            "result": {
                                "content": content,
                                "isError": !resp.ok
                            }
                        })
                    }
                    Err(e) => json!({
                        "jsonrpc": "2.0",
                        "id": id,
                        "result": {
                            "content": [{ "type": "text", "text": format!("{e:#}") }],
                            "isError": true
                        }
                    }),
                }
            }
            _ => json!({
                "jsonrpc": "2.0",
                "id": id,
                "error": { "code": -32601, "message": format!("Method not found: {method}") }
            }),
        };

        write_mcp_line(&mut stdout, &response).await?;
    }
    Ok(())
}

async fn write_mcp_line(stdout: &mut tokio::io::Stdout, val: &Value) -> Result<()> {
    let mut bytes = serde_json::to_vec(val)?;
    bytes.push(b'\n');
    stdout.write_all(&bytes).await?;
    stdout.flush().await?;
    Ok(())
}

async fn dispatch_mcp_tool(name: &str, args: Value) -> Result<AiToolResponse> {
    let req = mcp_args_to_request(name, args)?;
    call_bridge(req).await
}

pub fn mcp_args_to_request(name: &str, args: Value) -> Result<AiToolRequest> {
    let agent = args
        .get("agent")
        .and_then(Value::as_str)
        .unwrap_or("MCP")
        .to_string();
    let req = match name {
        "showscreen_status" => AiToolRequest::Status,
        "showscreen_screenshot" => AiToolRequest::Screenshot {
            crop_x: args.get("crop_x").and_then(Value::as_u64).map(|v| v as u32),
            crop_y: args.get("crop_y").and_then(Value::as_u64).map(|v| v as u32),
            crop_w: args.get("crop_w").and_then(Value::as_u64).map(|v| v as u32),
            crop_h: args.get("crop_h").and_then(Value::as_u64).map(|v| v as u32),
            max_width: args
                .get("max_width")
                .and_then(Value::as_u64)
                .map(|v| v as u32),
        },
        "showscreen_ui_tree" => AiToolRequest::UiTree,
        "showscreen_sysinfo" => AiToolRequest::SysInfo,
        "showscreen_highlight" => AiToolRequest::Highlight {
            x: args.get("x").and_then(Value::as_f64).context("missing x")?,
            y: args.get("y").and_then(Value::as_f64).context("missing y")?,
            w: args.get("w").and_then(Value::as_f64).unwrap_or(120.0),
            h: args.get("h").and_then(Value::as_f64).unwrap_or(44.0),
            label: args
                .get("label")
                .and_then(Value::as_str)
                .unwrap_or("Look here")
                .to_string(),
            ttl_ms: args.get("ttl_ms").and_then(Value::as_u64).unwrap_or(5000) as u32,
            normalized: args
                .get("normalized")
                .and_then(Value::as_bool)
                .unwrap_or(false),
            agent,
        },
        "showscreen_move_cursor" => AiToolRequest::MoveCursor {
            x: args.get("x").and_then(Value::as_f64).context("missing x")?,
            y: args.get("y").and_then(Value::as_f64).context("missing y")?,
            normalized: args
                .get("normalized")
                .and_then(Value::as_bool)
                .unwrap_or(false),
            agent,
        },
        "showscreen_click" => {
            let button = match args.get("button").and_then(Value::as_str).unwrap_or("left") {
                "right" => crate::protocol::MouseBtn::Right,
                "middle" => crate::protocol::MouseBtn::Middle,
                _ => crate::protocol::MouseBtn::Left,
            };
            AiToolRequest::Click {
                x: args.get("x").and_then(Value::as_f64).context("missing x")?,
                y: args.get("y").and_then(Value::as_f64).context("missing y")?,
                button,
                double: args.get("double").and_then(Value::as_bool).unwrap_or(false),
                normalized: args
                    .get("normalized")
                    .and_then(Value::as_bool)
                    .unwrap_or(false),
                reason: args
                    .get("reason")
                    .and_then(Value::as_str)
                    .map(str::to_string),
                agent,
            }
        }
        "showscreen_drag" => {
            let button = match args.get("button").and_then(Value::as_str).unwrap_or("left") {
                "right" => crate::protocol::MouseBtn::Right,
                "middle" => crate::protocol::MouseBtn::Middle,
                _ => crate::protocol::MouseBtn::Left,
            };
            AiToolRequest::Drag {
                x1: args
                    .get("x1")
                    .and_then(Value::as_f64)
                    .context("missing x1")?,
                y1: args
                    .get("y1")
                    .and_then(Value::as_f64)
                    .context("missing y1")?,
                x2: args
                    .get("x2")
                    .and_then(Value::as_f64)
                    .context("missing x2")?,
                y2: args
                    .get("y2")
                    .and_then(Value::as_f64)
                    .context("missing y2")?,
                button,
                normalized: args
                    .get("normalized")
                    .and_then(Value::as_bool)
                    .unwrap_or(false),
                reason: args
                    .get("reason")
                    .and_then(Value::as_str)
                    .map(str::to_string),
                agent,
            }
        }
        "showscreen_type" => AiToolRequest::TypeText {
            text: args
                .get("text")
                .and_then(Value::as_str)
                .context("missing text")?
                .to_string(),
            reason: args
                .get("reason")
                .and_then(Value::as_str)
                .map(str::to_string),
            agent,
        },
        "showscreen_press_key" => AiToolRequest::PressKey {
            combo: args
                .get("combo")
                .and_then(Value::as_str)
                .context("missing combo")?
                .to_string(),
            reason: args
                .get("reason")
                .and_then(Value::as_str)
                .map(str::to_string),
            agent,
        },
        "showscreen_scroll" => AiToolRequest::Scroll {
            dx: args.get("dx").and_then(Value::as_f64).unwrap_or(0.0) as f32,
            dy: args.get("dy").and_then(Value::as_f64).unwrap_or(-3.0) as f32,
            x: args.get("x").and_then(Value::as_f64),
            y: args.get("y").and_then(Value::as_f64),
            normalized: args
                .get("normalized")
                .and_then(Value::as_bool)
                .unwrap_or(false),
            agent,
        },
        "showscreen_clipboard_get" => AiToolRequest::GetClipboard,
        "showscreen_clipboard_set" => AiToolRequest::SetClipboard {
            text: args
                .get("text")
                .and_then(Value::as_str)
                .context("missing text")?
                .to_string(),
            agent,
        },
        "showscreen_ask_user" => AiToolRequest::AskUser {
            message: args
                .get("message")
                .and_then(Value::as_str)
                .context("missing message")?
                .to_string(),
            agent,
        },
        other => bail!("unknown MCP tool '{other}'"),
    };
    Ok(req)
}

pub fn mcp_tool_definitions() -> Vec<Value> {
    vec![
        json!({
            "name": "showscreen_status",
            "description": "Get live remote support session status: connection path (Direct P2P vs Encrypted Relay), screen dimensions, remote permission level, AI mode, and recent audit entries.",
            "inputSchema": { "type": "object", "properties": {} }
        }),
        json!({
            "name": "showscreen_screenshot",
            "description": "Capture the latest decoded frame of the remote user's screen as a PNG image. Supports optional pixel crop (crop_x, crop_y, crop_w, crop_h) and max_width downscaling.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "crop_x": { "type": "integer" },
                    "crop_y": { "type": "integer" },
                    "crop_w": { "type": "integer" },
                    "crop_h": { "type": "integer" },
                    "max_width": { "type": "integer" }
                }
            }
        }),
        json!({
            "name": "showscreen_ui_tree",
            "description": "Read the remote OS accessibility tree (active window, buttons, inputs, pixel bounds). Password values are always redacted and password_field_focused indicates when to hand off to the user.",
            "inputSchema": { "type": "object", "properties": {} }
        }),
        json!({
            "name": "showscreen_sysinfo",
            "description": "Read remote OS, CPU architecture, monitors, and ShowScreen version.",
            "inputSchema": { "type": "object", "properties": {} }
        }),
        json!({
            "name": "showscreen_highlight",
            "description": "Draw a temporary labeled highlight box on the remote user's screen to guide them without clicking (works in Guide and Full control modes).",
            "inputSchema": {
                "type": "object",
                "required": ["x", "y", "label"],
                "properties": {
                    "x": { "type": "number" },
                    "y": { "type": "number" },
                    "w": { "type": "number" },
                    "h": { "type": "number" },
                    "label": { "type": "string" },
                    "ttl_ms": { "type": "integer" },
                    "normalized": { "type": "boolean" },
                    "agent": { "type": "string" }
                }
            }
        }),
        json!({
            "name": "showscreen_move_cursor",
            "description": "Move the remote AI cursor to pixel coordinates (x, y) or normalized (0..1) coordinates.",
            "inputSchema": {
                "type": "object",
                "required": ["x", "y"],
                "properties": {
                    "x": { "type": "number" },
                    "y": { "type": "number" },
                    "normalized": { "type": "boolean" },
                    "agent": { "type": "string" }
                }
            }
        }),
        json!({
            "name": "showscreen_click",
            "description": "Click on the remote screen at (x, y). Requires host Full control and helper Supervised/Auto AI mode.",
            "inputSchema": {
                "type": "object",
                "required": ["x", "y"],
                "properties": {
                    "x": { "type": "number" },
                    "y": { "type": "number" },
                    "button": { "type": "string", "enum": ["left", "right", "middle"] },
                    "double": { "type": "boolean" },
                    "normalized": { "type": "boolean" },
                    "reason": { "type": "string" },
                    "agent": { "type": "string" }
                }
            }
        }),
        json!({
            "name": "showscreen_drag",
            "description": "Drag from (x1, y1) to (x2, y2) on the remote screen.",
            "inputSchema": {
                "type": "object",
                "required": ["x1", "y1", "x2", "y2"],
                "properties": {
                    "x1": { "type": "number" },
                    "y1": { "type": "number" },
                    "x2": { "type": "number" },
                    "y2": { "type": "number" },
                    "button": { "type": "string", "enum": ["left", "right", "middle"] },
                    "normalized": { "type": "boolean" },
                    "reason": { "type": "string" },
                    "agent": { "type": "string" }
                }
            }
        }),
        json!({
            "name": "showscreen_type",
            "description": "Type UTF-8 text on the remote machine. Automatically blocked by the host if a password field is focused (use showscreen_ask_user instead).",
            "inputSchema": {
                "type": "object",
                "required": ["text"],
                "properties": {
                    "text": { "type": "string" },
                    "reason": { "type": "string" },
                    "agent": { "type": "string" }
                }
            }
        }),
        json!({
            "name": "showscreen_press_key",
            "description": "Press a key or chord on the remote machine (e.g. 'Enter', 'Ctrl+C', 'Cmd+Space', 'Alt+Tab', 'F5').",
            "inputSchema": {
                "type": "object",
                "required": ["combo"],
                "properties": {
                    "combo": { "type": "string" },
                    "reason": { "type": "string" },
                    "agent": { "type": "string" }
                }
            }
        }),
        json!({
            "name": "showscreen_scroll",
            "description": "Scroll horizontally/vertically on the remote screen.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "dx": { "type": "number" },
                    "dy": { "type": "number" },
                    "x": { "type": "number" },
                    "y": { "type": "number" },
                    "normalized": { "type": "boolean" },
                    "agent": { "type": "string" }
                }
            }
        }),
        json!({
            "name": "showscreen_clipboard_get",
            "description": "Read remote clipboard text (only when host grants Full control and screen is not paused).",
            "inputSchema": { "type": "object", "properties": {} }
        }),
        json!({
            "name": "showscreen_clipboard_set",
            "description": "Write text to the remote clipboard.",
            "inputSchema": {
                "type": "object",
                "required": ["text"],
                "properties": {
                    "text": { "type": "string" },
                    "agent": { "type": "string" }
                }
            }
        }),
        json!({
            "name": "showscreen_ask_user",
            "description": "Ask the remote user to perform a sensitive step themselves (such as typing a password or approving a macOS/Windows system prompt) and wait for them to click Done.",
            "inputSchema": {
                "type": "object",
                "required": ["message"],
                "properties": {
                    "message": { "type": "string" },
                    "agent": { "type": "string" }
                }
            }
        }),
    ]
}
