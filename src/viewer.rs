use crate::codec::{RawFrame, VideoDecoder};
use crate::input::parse_key_combo;
use crate::protocol::{
    ALPN, Actor, AiMode, Annotation, AuditEntry, ControlMessage, MouseBtn, PROTOCOL_VERSION,
    PermissionLevel, SessionInvite, SysInfo, UiTree, VideoCodecKind, VideoPacket, now_us,
    read_control, write_control,
};
use crate::transport::{
    ConnectionPathInfo, NetworkMode, bind_client_endpoint, connection_path_info, parse_ticket,
};
use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, VecDeque};
use std::sync::{
    Arc, Mutex, RwLock,
    atomic::{AtomicU64, Ordering},
};
use std::time::{Duration, Instant};
use tokio::sync::{mpsc, oneshot};

#[derive(Debug, Clone)]
pub struct ViewerConfig {
    pub invite_code: String,
    pub helper_name: String,
    pub network_mode: NetworkMode,
    pub initial_ai_mode: AiMode,
    pub prefer_lossless: bool,
}

#[derive(Debug, Clone)]
pub enum ViewerPhase {
    Connecting,
    AwaitingApproval {
        sas_code: String,
        host_label: String,
    },
    Connected,
    Rejected(String),
    Disconnected(String),
}

#[derive(Debug, Clone)]
pub struct PendingAiAction {
    pub id: u64,
    pub agent: String,
    pub summary: String,
    pub target_norm: Option<(f64, f64)>,
}

#[derive(Debug, Clone)]
pub struct ViewerAnnotation {
    pub annotation: Annotation,
    pub expires_at: Instant,
}

#[derive(Debug, Clone)]
pub struct ViewerAiCursor {
    pub x: f64,
    pub y: f64,
    pub agent: String,
    pub updated_at: Instant,
}

#[derive(Debug, Clone)]
pub struct ViewerSnapshot {
    pub phase: ViewerPhase,
    pub host_label: String,
    pub sas_code: String,
    pub screen_width: u32,
    pub screen_height: u32,
    pub permission: PermissionLevel,
    pub ai_paused_by_host: bool,
    pub privacy_paused: bool,
    pub ai_mode: AiMode,
    pub codec: Option<VideoCodecKind>,
    pub path_info: ConnectionPathInfo,
    pub frames_received: u64,
    pub last_frame_us: u64,
    pub last_rejection: Option<String>,
    pub annotations: Vec<ViewerAnnotation>,
    pub ai_cursor: Option<ViewerAiCursor>,
    pub pending_approvals: Vec<PendingAiAction>,
    pub audit: Vec<AuditEntry>,
    pub sysinfo: Option<SysInfo>,
}

impl Default for ViewerSnapshot {
    fn default() -> Self {
        Self {
            phase: ViewerPhase::Connecting,
            host_label: String::new(),
            sas_code: String::new(),
            screen_width: 0,
            screen_height: 0,
            permission: PermissionLevel::ViewOnly,
            ai_paused_by_host: false,
            privacy_paused: false,
            ai_mode: AiMode::Copilot,
            codec: None,
            path_info: ConnectionPathInfo::default(),
            frames_received: 0,
            last_frame_us: 0,
            last_rejection: None,
            annotations: Vec::new(),
            ai_cursor: None,
            pending_approvals: Vec::new(),
            audit: Vec::new(),
            sysinfo: None,
        }
    }
}

/// Unified request enum served identically over local IPC CLI and MCP server.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "tool", rename_all = "snake_case")]
pub enum AiToolRequest {
    Status,
    Screenshot {
        #[serde(default)]
        crop_x: Option<u32>,
        #[serde(default)]
        crop_y: Option<u32>,
        #[serde(default)]
        crop_w: Option<u32>,
        #[serde(default)]
        crop_h: Option<u32>,
        #[serde(default)]
        max_width: Option<u32>,
    },
    UiTree,
    SysInfo,
    Highlight {
        x: f64,
        y: f64,
        w: f64,
        h: f64,
        label: String,
        #[serde(default = "default_ttl_ms")]
        ttl_ms: u32,
        #[serde(default)]
        normalized: bool,
        #[serde(default = "default_agent")]
        agent: String,
    },
    MoveCursor {
        x: f64,
        y: f64,
        #[serde(default)]
        normalized: bool,
        #[serde(default = "default_agent")]
        agent: String,
    },
    Click {
        x: f64,
        y: f64,
        #[serde(default = "default_btn")]
        button: MouseBtn,
        #[serde(default)]
        double: bool,
        #[serde(default)]
        normalized: bool,
        #[serde(default)]
        reason: Option<String>,
        #[serde(default = "default_agent")]
        agent: String,
    },
    Drag {
        x1: f64,
        y1: f64,
        x2: f64,
        y2: f64,
        #[serde(default = "default_btn")]
        button: MouseBtn,
        #[serde(default)]
        normalized: bool,
        #[serde(default)]
        reason: Option<String>,
        #[serde(default = "default_agent")]
        agent: String,
    },
    TypeText {
        text: String,
        #[serde(default)]
        reason: Option<String>,
        #[serde(default = "default_agent")]
        agent: String,
    },
    PressKey {
        combo: String,
        #[serde(default)]
        reason: Option<String>,
        #[serde(default = "default_agent")]
        agent: String,
    },
    Scroll {
        dx: f32,
        dy: f32,
        #[serde(default)]
        x: Option<f64>,
        #[serde(default)]
        y: Option<f64>,
        #[serde(default)]
        normalized: bool,
        #[serde(default = "default_agent")]
        agent: String,
    },
    GetClipboard,
    SetClipboard {
        text: String,
        #[serde(default = "default_agent")]
        agent: String,
    },
    AskUser {
        message: String,
        #[serde(default = "default_agent")]
        agent: String,
    },
}

fn default_ttl_ms() -> u32 {
    5000
}
fn default_agent() -> String {
    "AI".to_string()
}
fn default_btn() -> MouseBtn {
    MouseBtn::Left
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AiToolResponse {
    pub ok: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub data: Option<serde_json::Value>,
    /// Base64-encoded PNG for screenshot responses (converted to native MCP image blocks).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image_png_base64: Option<String>,
}

#[derive(Default)]
struct PendingRpc {
    ui_tree: HashMap<u64, oneshot::Sender<UiTree>>,
    sysinfo: HashMap<u64, oneshot::Sender<SysInfo>>,
    clipboard: HashMap<u64, oneshot::Sender<Option<String>>>,
    ask_user: HashMap<u64, oneshot::Sender<(bool, Option<String>)>>,
}

struct QueuedApproval {
    info: PendingAiAction,
    decision_tx: oneshot::Sender<bool>,
}

#[derive(Clone)]
pub struct ViewerHandle {
    state: Arc<Mutex<ViewerSnapshot>>,
    latest_frame: Arc<RwLock<Option<RawFrame>>>,
    out_tx: mpsc::UnboundedSender<ControlMessage>,
    rpc: Arc<Mutex<PendingRpc>>,
    approvals: Arc<Mutex<Vec<QueuedApproval>>>,
    next_id: Arc<AtomicU64>,
    disconnect_tx: Arc<Mutex<Option<oneshot::Sender<()>>>>,
}

impl ViewerHandle {
    pub fn snapshot(&self) -> ViewerSnapshot {
        let mut s = self.state.lock().unwrap().clone();
        let now = Instant::now();
        s.annotations.retain(|a| a.expires_at > now);
        if let Some(c) = &s.ai_cursor
            && now.duration_since(c.updated_at) > Duration::from_secs(5)
        {
            s.ai_cursor = None;
        }
        s.pending_approvals = self
            .approvals
            .lock()
            .unwrap()
            .iter()
            .map(|q| q.info.clone())
            .collect();
        s
    }

    pub fn latest_frame(&self) -> Option<RawFrame> {
        self.latest_frame.read().unwrap().clone()
    }

    pub fn send_control(&self, msg: ControlMessage) {
        let _ = self.out_tx.send(msg);
    }

    pub fn set_ai_mode(&self, mode: AiMode) {
        self.state.lock().unwrap().ai_mode = mode;
        if matches!(mode, AiMode::Off | AiMode::Copilot) {
            self.reject_all_pending();
        }
    }

    pub fn emergency_freeze_ai(&self) {
        self.state.lock().unwrap().ai_mode = AiMode::Copilot;
        self.reject_all_pending();
        let _ = self.out_tx.send(ControlMessage::ReleaseAll);
    }

    pub fn approve_ai_action(&self, id: u64) {
        let mut q = self.approvals.lock().unwrap();
        if let Some(pos) = q.iter().position(|item| item.info.id == id) {
            let item = q.remove(pos);
            let _ = item.decision_tx.send(true);
        }
    }

    pub fn reject_ai_action(&self, id: u64) {
        let mut q = self.approvals.lock().unwrap();
        if let Some(pos) = q.iter().position(|item| item.info.id == id) {
            let item = q.remove(pos);
            let _ = item.decision_tx.send(false);
        }
    }

    fn reject_all_pending(&self) {
        let mut q = self.approvals.lock().unwrap();
        for item in q.drain(..) {
            let _ = item.decision_tx.send(false);
        }
    }

    pub fn disconnect(&self) {
        self.reject_all_pending();
        if let Some(tx) = self.disconnect_tx.lock().unwrap().take() {
            let _ = tx.send(());
        }
    }

    fn to_norm(&self, x: f64, y: f64, normalized: bool) -> (f64, f64) {
        if normalized {
            return (x.clamp(0.0, 1.0), y.clamp(0.0, 1.0));
        }
        let s = self.state.lock().unwrap();
        let (w, h) = self
            .latest_frame
            .read()
            .unwrap()
            .as_ref()
            .map(|f| (f.width, f.height))
            .unwrap_or((s.screen_width.max(1), s.screen_height.max(1)));
        (
            (x / (w.max(1) as f64)).clamp(0.0, 1.0),
            (y / (h.max(1) as f64)).clamp(0.0, 1.0),
        )
    }

    async fn gate_ai_mutation(
        &self,
        agent: &str,
        summary: String,
        target_norm: Option<(f64, f64)>,
    ) -> Result<()> {
        let (ai_mode, perm, ai_paused, privacy) = {
            let s = self.state.lock().unwrap();
            (
                s.ai_mode,
                s.permission,
                s.ai_paused_by_host,
                s.privacy_paused,
            )
        };
        if privacy {
            bail!("Host paused screen sharing for privacy");
        }
        if ai_paused {
            bail!("Host paused AI actions");
        }
        if !perm.allows_input() {
            bail!(
                "Host has not granted Full control (current permission: {})",
                perm.label()
            );
        }
        match ai_mode {
            AiMode::Off => bail!("AI bridge is Off on the helper side"),
            AiMode::Copilot => {
                bail!(
                    "AI is in Copilot mode (read + highlight only); switch to Supervised or Auto to allow clicks/typing"
                )
            }
            AiMode::Autonomous => Ok(()),
            AiMode::Supervised => {
                let id = self.next_id.fetch_add(1, Ordering::Relaxed);
                let (tx, rx) = oneshot::channel();
                self.approvals.lock().unwrap().push(QueuedApproval {
                    info: PendingAiAction {
                        id,
                        agent: agent.to_string(),
                        summary: summary.clone(),
                        target_norm,
                    },
                    decision_tx: tx,
                });
                match tokio::time::timeout(Duration::from_secs(60), rx).await {
                    Ok(Ok(true)) => Ok(()),
                    Ok(Ok(false)) => bail!("Helper rejected AI action: {summary}"),
                    _ => {
                        self.reject_ai_action(id);
                        bail!("Helper approval timed out for AI action: {summary}")
                    }
                }
            }
        }
    }

    /// Executes an AI debugging tool call cleanly with full permission and safety checks.
    pub async fn execute_ai_tool(&self, req: AiToolRequest) -> AiToolResponse {
        match self.execute_ai_tool_inner(req).await {
            Ok(resp) => resp,
            Err(err) => AiToolResponse {
                ok: false,
                message: Some(format!("{err:#}")),
                data: None,
                image_png_base64: None,
            },
        }
    }

    async fn execute_ai_tool_inner(&self, req: AiToolRequest) -> Result<AiToolResponse> {
        let snap = self.snapshot();
        if !matches!(req, AiToolRequest::Status) && snap.ai_mode == AiMode::Off {
            bail!("AI bridge is currently Off in ShowScreen");
        }
        if !matches!(req, AiToolRequest::Status) && !matches!(snap.phase, ViewerPhase::Connected) {
            bail!("Not connected to a remote screen yet");
        }

        match req {
            AiToolRequest::Status => {
                let frame_dims = self.latest_frame().map(|f| (f.width, f.height));
                Ok(AiToolResponse {
                    ok: true,
                    message: Some(format!(
                        "Connected={} | Host={} | Permission={} | AI={} | Path={}",
                        matches!(snap.phase, ViewerPhase::Connected),
                        snap.host_label,
                        snap.permission.label(),
                        snap.ai_mode.label(),
                        snap.path_info.label
                    )),
                    data: Some(serde_json::json!({
                        "connected": matches!(snap.phase, ViewerPhase::Connected),
                        "host_label": snap.host_label,
                        "sas_code": snap.sas_code,
                        "screen_width": frame_dims.map(|d| d.0).unwrap_or(snap.screen_width),
                        "screen_height": frame_dims.map(|d| d.1).unwrap_or(snap.screen_height),
                        "permission": snap.permission,
                        "ai_mode": snap.ai_mode,
                        "ai_paused_by_host": snap.ai_paused_by_host,
                        "privacy_paused": snap.privacy_paused,
                        "path": snap.path_info,
                        "frames_received": snap.frames_received,
                        "recent_audit": snap.audit.iter().rev().take(10).collect::<Vec<_>>(),
                    })),
                    image_png_base64: None,
                })
            }
            AiToolRequest::Screenshot {
                crop_x,
                crop_y,
                crop_w,
                crop_h,
                max_width,
            } => {
                let frame = self
                    .latest_frame()
                    .context("no video frame received from host yet")?;
                let mut img = image::RgbaImage::from_raw(frame.width, frame.height, frame.rgba)
                    .context("invalid frame buffer")?;
                if let (Some(cx), Some(cy), Some(cw), Some(ch)) = (crop_x, crop_y, crop_w, crop_h) {
                    let x = cx.min(frame.width.saturating_sub(1));
                    let y = cy.min(frame.height.saturating_sub(1));
                    let w = cw.min(frame.width - x).max(1);
                    let h = ch.min(frame.height - y).max(1);
                    img = image::imageops::crop_imm(&img, x, y, w, h).to_image();
                }
                if let Some(mw) = max_width
                    && mw >= 64
                    && img.width() > mw
                {
                    let nh = ((img.height() as u64 * mw as u64) / img.width() as u64).max(1) as u32;
                    img = image::imageops::resize(
                        &img,
                        mw,
                        nh,
                        image::imageops::FilterType::Triangle,
                    );
                }
                let (out_w, out_h) = img.dimensions();
                let mut png_bytes = Vec::new();
                let mut cursor = std::io::Cursor::new(&mut png_bytes);
                image::DynamicImage::ImageRgba8(img)
                    .write_to(&mut cursor, image::ImageFormat::Png)?;
                let b64 =
                    base64::Engine::encode(&base64::engine::general_purpose::STANDARD, &png_bytes);
                Ok(AiToolResponse {
                    ok: true,
                    message: Some(format!(
                        "Captured remote frame {out_w}x{out_h} (full stream {}x{})",
                        frame.width, frame.height
                    )),
                    data: Some(serde_json::json!({
                        "width": out_w,
                        "height": out_h,
                        "stream_width": frame.width,
                        "stream_height": frame.height,
                        "captured_us": frame.captured_us,
                        "privacy_paused": snap.privacy_paused,
                    })),
                    image_png_base64: Some(b64),
                })
            }
            AiToolRequest::UiTree => {
                let id = self.next_id.fetch_add(1, Ordering::Relaxed);
                let (tx, rx) = oneshot::channel();
                self.rpc.lock().unwrap().ui_tree.insert(id, tx);
                let _ = self
                    .out_tx
                    .send(ControlMessage::GetUiTree { request_id: id });
                let tree = tokio::time::timeout(Duration::from_secs(5), rx)
                    .await
                    .context("timed out waiting for remote UI tree")??;
                Ok(AiToolResponse {
                    ok: true,
                    message: Some(format!(
                        "UI tree ({} nodes, active_window={:?}, password_focused={})",
                        tree.nodes.len(),
                        tree.active_window,
                        tree.password_field_focused
                    )),
                    data: Some(serde_json::to_value(tree)?),
                    image_png_base64: None,
                })
            }
            AiToolRequest::SysInfo => {
                let id = self.next_id.fetch_add(1, Ordering::Relaxed);
                let (tx, rx) = oneshot::channel();
                self.rpc.lock().unwrap().sysinfo.insert(id, tx);
                let _ = self
                    .out_tx
                    .send(ControlMessage::GetSysInfo { request_id: id });
                let info = tokio::time::timeout(Duration::from_secs(5), rx)
                    .await
                    .context("timed out waiting for remote sysinfo")??;
                Ok(AiToolResponse {
                    ok: true,
                    message: Some(format!("{} ({}) · {}", info.os, info.arch, info.host_label)),
                    data: Some(serde_json::to_value(info)?),
                    image_png_base64: None,
                })
            }
            AiToolRequest::Highlight {
                x,
                y,
                w,
                h,
                label,
                ttl_ms,
                normalized,
                agent,
            } => {
                ensure!(
                    snap.permission.allows_annotations(),
                    "Host permission must be Guide or Full control to draw highlights"
                );
                let (nx, ny) = self.to_norm(x, y, normalized);
                let (nw, nh) = if normalized {
                    (w.clamp(0.01, 1.0), h.clamp(0.01, 1.0))
                } else {
                    let (sw, sh) = self
                        .latest_frame()
                        .map(|f| (f.width.max(1) as f64, f.height.max(1) as f64))
                        .unwrap_or((
                            snap.screen_width.max(1) as f64,
                            snap.screen_height.max(1) as f64,
                        ));
                    ((w / sw).clamp(0.01, 1.0), (h / sh).clamp(0.01, 1.0))
                };
                let id = self.next_id.fetch_add(1, Ordering::Relaxed);
                let ann = Annotation {
                    id,
                    x: nx,
                    y: ny,
                    w: nw,
                    h: nh,
                    label: label.clone(),
                    ttl_ms,
                    actor: Actor::Ai { agent },
                };
                {
                    let mut s = self.state.lock().unwrap();
                    s.annotations.push(ViewerAnnotation {
                        annotation: ann.clone(),
                        expires_at: Instant::now()
                            + Duration::from_millis(ttl_ms.clamp(500, 30_000) as u64),
                    });
                }
                let _ = self.out_tx.send(ControlMessage::Annotate(ann));
                Ok(AiToolResponse {
                    ok: true,
                    message: Some(format!("Highlighted '{label}' for {ttl_ms} ms")),
                    data: None,
                    image_png_base64: None,
                })
            }
            AiToolRequest::MoveCursor {
                x,
                y,
                normalized,
                agent,
            } => {
                let (nx, ny) = self.to_norm(x, y, normalized);
                self.gate_ai_mutation(
                    &agent,
                    format!("Move cursor to ({x:.0}, {y:.0})"),
                    Some((nx, ny)),
                )
                .await?;
                self.record_ai_cursor(nx, ny, &agent);
                let _ = self.out_tx.send(ControlMessage::PointerMove {
                    x: nx,
                    y: ny,
                    actor: Actor::Ai { agent },
                });
                Ok(AiToolResponse {
                    ok: true,
                    message: Some(format!("Moved AI cursor to ({nx:.3}, {ny:.3})")),
                    data: None,
                    image_png_base64: None,
                })
            }
            AiToolRequest::Click {
                x,
                y,
                button,
                double,
                normalized,
                reason,
                agent,
            } => {
                let (nx, ny) = self.to_norm(x, y, normalized);
                let desc = reason.unwrap_or_else(|| {
                    format!(
                        "{} at ({x:.0}, {y:.0})",
                        if double { "Double-click" } else { "Click" }
                    )
                });
                self.gate_ai_mutation(&agent, desc.clone(), Some((nx, ny)))
                    .await?;
                self.record_ai_cursor(nx, ny, &agent);
                let _ = self.out_tx.send(ControlMessage::Click {
                    button,
                    x: nx,
                    y: ny,
                    double,
                    actor: Actor::Ai { agent },
                });
                Ok(AiToolResponse {
                    ok: true,
                    message: Some(format!("Executed: {desc}")),
                    data: None,
                    image_png_base64: None,
                })
            }
            AiToolRequest::Drag {
                x1,
                y1,
                x2,
                y2,
                button,
                normalized,
                reason,
                agent,
            } => {
                let (nx1, ny1) = self.to_norm(x1, y1, normalized);
                let (nx2, ny2) = self.to_norm(x2, y2, normalized);
                let desc = reason
                    .unwrap_or_else(|| format!("Drag ({x1:.0},{y1:.0}) -> ({x2:.0},{y2:.0})"));
                self.gate_ai_mutation(&agent, desc.clone(), Some((nx1, ny1)))
                    .await?;
                self.record_ai_cursor(nx2, ny2, &agent);
                let _ = self.out_tx.send(ControlMessage::Drag {
                    x1: nx1,
                    y1: ny1,
                    x2: nx2,
                    y2: ny2,
                    button,
                    actor: Actor::Ai { agent },
                });
                Ok(AiToolResponse {
                    ok: true,
                    message: Some(format!("Executed: {desc}")),
                    data: None,
                    image_png_base64: None,
                })
            }
            AiToolRequest::TypeText {
                text,
                reason,
                agent,
            } => {
                let desc =
                    reason.unwrap_or_else(|| format!("Type {} characters", text.chars().count()));
                self.gate_ai_mutation(&agent, desc.clone(), None).await?;
                let _ = self.out_tx.send(ControlMessage::TypeText {
                    text,
                    actor: Actor::Ai { agent },
                });
                Ok(AiToolResponse {
                    ok: true,
                    message: Some(format!("Sent text ({desc})")),
                    data: None,
                    image_png_base64: None,
                })
            }
            AiToolRequest::PressKey {
                combo,
                reason,
                agent,
            } => {
                let keys = parse_key_combo(&combo)?;
                let desc = reason.unwrap_or_else(|| format!("Press {combo}"));
                self.gate_ai_mutation(&agent, desc.clone(), None).await?;
                let _ = self.out_tx.send(ControlMessage::KeyCombo {
                    keys,
                    actor: Actor::Ai { agent },
                });
                Ok(AiToolResponse {
                    ok: true,
                    message: Some(format!("Pressed {combo}")),
                    data: None,
                    image_png_base64: None,
                })
            }
            AiToolRequest::Scroll {
                dx,
                dy,
                x,
                y,
                normalized,
                agent,
            } => {
                let pos = x.zip(y).map(|(px, py)| self.to_norm(px, py, normalized));
                self.gate_ai_mutation(&agent, format!("Scroll ({dx:.1}, {dy:.1})"), pos)
                    .await?;
                let _ = self.out_tx.send(ControlMessage::Scroll {
                    dx,
                    dy,
                    x: pos.map(|p| p.0),
                    y: pos.map(|p| p.1),
                    actor: Actor::Ai { agent },
                });
                Ok(AiToolResponse {
                    ok: true,
                    message: Some("Scrolled".to_string()),
                    data: None,
                    image_png_base64: None,
                })
            }
            AiToolRequest::GetClipboard => {
                let id = self.next_id.fetch_add(1, Ordering::Relaxed);
                let (tx, rx) = oneshot::channel();
                self.rpc.lock().unwrap().clipboard.insert(id, tx);
                let _ = self
                    .out_tx
                    .send(ControlMessage::GetClipboard { request_id: id });
                let text = tokio::time::timeout(Duration::from_secs(5), rx)
                    .await
                    .context("timed out waiting for clipboard")??;
                Ok(AiToolResponse {
                    ok: true,
                    message: Some(match &text {
                        Some(t) => format!("Clipboard ({} chars)", t.chars().count()),
                        None => "Clipboard empty or blocked".to_string(),
                    }),
                    data: Some(serde_json::json!({ "text": text })),
                    image_png_base64: None,
                })
            }
            AiToolRequest::SetClipboard { text, agent } => {
                self.gate_ai_mutation(&agent, "Set remote clipboard".to_string(), None)
                    .await?;
                let _ = self.out_tx.send(ControlMessage::SetClipboard {
                    text,
                    actor: Actor::Ai { agent },
                });
                Ok(AiToolResponse {
                    ok: true,
                    message: Some("Updated remote clipboard".to_string()),
                    data: None,
                    image_png_base64: None,
                })
            }
            AiToolRequest::AskUser { message, agent } => {
                let id = self.next_id.fetch_add(1, Ordering::Relaxed);
                let (tx, rx) = oneshot::channel();
                self.rpc.lock().unwrap().ask_user.insert(id, tx);
                let _ = self.out_tx.send(ControlMessage::AskUser {
                    id,
                    message: message.clone(),
                    actor: Actor::Ai { agent },
                });
                let (done, note) = tokio::time::timeout(Duration::from_secs(120), rx)
                    .await
                    .context("timed out waiting for user response")??;
                Ok(AiToolResponse {
                    ok: true,
                    message: Some(if done {
                        "User completed the requested step".to_string()
                    } else {
                        "User skipped the requested step".to_string()
                    }),
                    data: Some(serde_json::json!({ "done": done, "note": note })),
                    image_png_base64: None,
                })
            }
        }
    }

    fn record_ai_cursor(&self, x: f64, y: f64, agent: &str) {
        self.state.lock().unwrap().ai_cursor = Some(ViewerAiCursor {
            x,
            y,
            agent: agent.to_string(),
            updated_at: Instant::now(),
        });
    }
}

pub async fn connect_viewer(config: ViewerConfig) -> Result<ViewerHandle> {
    let invite = SessionInvite::decode(&config.invite_code)?;
    let addr = parse_ticket(&invite.ticket)?;
    let ep = bind_client_endpoint(&config.network_mode).await?;

    let state = Arc::new(Mutex::new(ViewerSnapshot {
        host_label: invite.host_label.clone(),
        ai_mode: config.initial_ai_mode,
        ..Default::default()
    }));
    let latest_frame = Arc::new(RwLock::new(None));
    let (out_tx, mut out_rx) = mpsc::unbounded_channel::<ControlMessage>();
    let rpc = Arc::new(Mutex::new(PendingRpc::default()));
    let approvals = Arc::new(Mutex::new(Vec::<QueuedApproval>::new()));
    let (disconnect_tx, mut disconnect_rx) = oneshot::channel::<()>();

    let handle = ViewerHandle {
        state: state.clone(),
        latest_frame: latest_frame.clone(),
        out_tx: out_tx.clone(),
        rpc: rpc.clone(),
        approvals,
        next_id: Arc::new(AtomicU64::new(1)),
        disconnect_tx: Arc::new(Mutex::new(Some(disconnect_tx))),
    };

    tokio::spawn(async move {
        let conn = match ep.connect(addr, ALPN).await {
            Ok(c) => c,
            Err(e) => {
                state.lock().unwrap().phase =
                    ViewerPhase::Disconnected(format!("Connection failed: {e:#}"));
                return;
            }
        };

        let Ok((mut ctrl_send, mut ctrl_recv)) = conn.open_bi().await else {
            state.lock().unwrap().phase =
                ViewerPhase::Disconnected("Failed to open control channel".to_string());
            return;
        };

        if write_control(
            &mut ctrl_send,
            &ControlMessage::Hello {
                version: PROTOCOL_VERSION,
                secret_b32: invite.secret_b32,
                helper_name: config.helper_name,
                prefer_lossless: config.prefer_lossless,
            },
        )
        .await
        .is_err()
        {
            state.lock().unwrap().phase =
                ViewerPhase::Disconnected("Failed to send handshake".to_string());
            return;
        }

        // Wait for approval & welcome.
        loop {
            match read_control(&mut ctrl_recv).await {
                Ok(ControlMessage::AwaitingApproval {
                    sas_code,
                    host_label,
                }) => {
                    let mut s = state.lock().unwrap();
                    s.sas_code = sas_code.clone();
                    s.host_label = host_label.clone();
                    s.phase = ViewerPhase::AwaitingApproval {
                        sas_code,
                        host_label,
                    };
                }
                Ok(ControlMessage::Welcome {
                    host_label,
                    sas_code,
                    width,
                    height,
                    permission,
                    ai_paused,
                    privacy_paused,
                    codec,
                    sysinfo,
                    ..
                }) => {
                    let mut s = state.lock().unwrap();
                    s.host_label = host_label;
                    s.sas_code = sas_code;
                    s.screen_width = width;
                    s.screen_height = height;
                    s.permission = permission;
                    s.ai_paused_by_host = ai_paused;
                    s.privacy_paused = privacy_paused;
                    s.codec = Some(codec);
                    s.sysinfo = Some(sysinfo);
                    s.path_info = connection_path_info(&conn);
                    s.phase = ViewerPhase::Connected;
                    break;
                }
                Ok(ControlMessage::Rejected { reason }) => {
                    state.lock().unwrap().phase = ViewerPhase::Rejected(reason);
                    return;
                }
                Err(e) => {
                    state.lock().unwrap().phase =
                        ViewerPhase::Disconnected(format!("Disconnected before welcome: {e:#}"));
                    return;
                }
                _ => {}
            }
        }

        // Spawn outgoing control writer.
        let writer_task = tokio::spawn(async move {
            while let Some(msg) = out_rx.recv().await {
                if write_control(&mut ctrl_send, &msg).await.is_err() {
                    break;
                }
            }
        });

        // Spawn incoming video receiver + decoder.
        let vid_conn = conn.clone();
        let vid_latest = latest_frame.clone();
        let vid_state = state.clone();
        let vid_out = out_tx.clone();
        let video_task = tokio::spawn(async move {
            let Ok(mut decoder) = VideoDecoder::new() else {
                return;
            };
            let mut last_seq = 0u64;
            while let Ok(mut stream) = vid_conn.accept_uni().await {
                let Ok(raw) = stream
                    .read_to_end(crate::protocol::MAX_VIDEO_FRAME_BYTES)
                    .await
                else {
                    continue;
                };
                let Ok(pkt) = VideoPacket::decode(&raw) else {
                    continue;
                };
                if pkt.sequence <= last_seq && !pkt.keyframe {
                    continue;
                }
                match decoder.decode(&pkt) {
                    Ok(Some(frame)) => {
                        last_seq = pkt.sequence;
                        let (w, h, cap_us) = (frame.width, frame.height, frame.captured_us);
                        *vid_latest.write().unwrap() = Some(frame);
                        let mut s = vid_state.lock().unwrap();
                        s.screen_width = w;
                        s.screen_height = h;
                        s.frames_received += 1;
                        s.last_frame_us = cap_us;
                        s.privacy_paused = pkt.privacy_shield;
                    }
                    Ok(None) => {}
                    Err(_) => {
                        let _ = vid_out.send(ControlMessage::RequestKeyframe);
                    }
                }
            }
        });

        let mut path_tick = tokio::time::interval(Duration::from_secs(1));
        let mut audit_ring: VecDeque<AuditEntry> = VecDeque::with_capacity(100);

        loop {
            tokio::select! {
                _ = &mut disconnect_rx => {
                    conn.close(0u32.into(), b"viewer left");
                    state.lock().unwrap().phase = ViewerPhase::Disconnected("Session ended".to_string());
                    break;
                }
                _ = path_tick.tick() => {
                    let info = connection_path_info(&conn);
                    state.lock().unwrap().path_info = info;
                }
                msg = read_control(&mut ctrl_recv) => {
                    match msg {
                        Ok(ControlMessage::PermissionChanged {
                            permission,
                            ai_paused,
                            privacy_paused,
                        }) => {
                            let mut s = state.lock().unwrap();
                            s.permission = permission;
                            s.ai_paused_by_host = ai_paused;
                            s.privacy_paused = privacy_paused;
                        }
                        Ok(ControlMessage::UiTreeResult { request_id, tree }) => {
                            if let Some(tx) = rpc.lock().unwrap().ui_tree.remove(&request_id) {
                                let _ = tx.send(tree);
                            }
                        }
                        Ok(ControlMessage::SysInfoResult { request_id, info }) => {
                            state.lock().unwrap().sysinfo = Some(info.clone());
                            if let Some(tx) = rpc.lock().unwrap().sysinfo.remove(&request_id) {
                                let _ = tx.send(info);
                            }
                        }
                        Ok(ControlMessage::ClipboardResult { request_id, text }) => {
                            if let Some(tx) = rpc.lock().unwrap().clipboard.remove(&request_id) {
                                let _ = tx.send(text);
                            }
                        }
                        Ok(ControlMessage::AskUserReply { id, done, note }) => {
                            if let Some(tx) = rpc.lock().unwrap().ask_user.remove(&id) {
                                let _ = tx.send((done, note));
                            }
                        }
                        Ok(ControlMessage::Audit(entry)) => {
                            if audit_ring.len() >= 100 {
                                audit_ring.pop_front();
                            }
                            audit_ring.push_back(entry);
                            state.lock().unwrap().audit = audit_ring.iter().cloned().collect();
                        }
                        Ok(ControlMessage::ActionRejected { reason }) => {
                            state.lock().unwrap().last_rejection = Some(reason);
                        }
                        Ok(ControlMessage::Pong { ts_us, .. }) => {
                            let rtt_ms = (now_us().saturating_sub(ts_us) / 1000) as u32;
                            state.lock().unwrap().path_info.rtt_ms = Some(rtt_ms);
                        }
                        Err(_) => {
                            state.lock().unwrap().phase =
                                ViewerPhase::Disconnected("Host ended the session".to_string());
                            break;
                        }
                        _ => {}
                    }
                }
            }
        }

        writer_task.abort();
        video_task.abort();
        ep.close().await;
    });

    Ok(handle)
}
