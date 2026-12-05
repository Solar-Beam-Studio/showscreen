use crate::a11y::{UiTreeProvider, collect_sysinfo};
use crate::capture::ScreenCapture;
use crate::codec::{VideoEncoder, privacy_shield_frame};
use crate::input::InputInjector;
use crate::protocol::{
    Actor, Annotation, AuditEntry, ControlMessage, PROTOCOL_VERSION, PermissionLevel,
    SessionInvite, VideoCodecKind, ct_eq, derive_sas_code, generate_secret, now_us, read_control,
    write_control,
};
use crate::transport::{
    ConnectionPathInfo, NetworkMode, bind_host_endpoint, connection_path_info, make_ticket,
};
use anyhow::Result;
use std::collections::VecDeque;
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
};
use std::time::{Duration, Instant};
use tokio::sync::{mpsc, watch};

#[derive(Debug, Clone)]
pub struct HostConfig {
    pub host_label: String,
    pub network_mode: NetworkMode,
    pub auto_accept: bool,
    pub initial_permission: PermissionLevel,
    pub max_width: u32,
    pub fps: u32,
    pub bitrate_bps: u32,
    pub codec: VideoCodecKind,
}

impl Default for HostConfig {
    fn default() -> Self {
        Self {
            host_label: default_host_label(),
            network_mode: NetworkMode::Auto,
            auto_accept: false,
            initial_permission: PermissionLevel::ViewOnly,
            max_width: 1920,
            fps: 24,
            bitrate_bps: 3_500_000,
            codec: VideoCodecKind::H264,
        }
    }
}

pub fn default_host_label() -> String {
    std::env::var("USER")
        .or_else(|_| std::env::var("USERNAME"))
        .map(|u| format!("{u}'s computer"))
        .unwrap_or_else(|_| "My computer".to_string())
}

#[derive(Debug, Clone)]
pub struct PendingJoin {
    pub helper_name: String,
    pub sas_code: String,
    pub peer_id_short: String,
}

#[derive(Debug, Clone)]
pub struct ConnectedPeer {
    pub helper_name: String,
    pub sas_code: String,
    pub peer_id_short: String,
}

#[derive(Debug, Clone)]
pub enum HostPhase {
    Starting,
    WaitingForHelper,
    PendingApproval(PendingJoin),
    Connected(ConnectedPeer),
    Error(String),
    Stopped,
}

#[derive(Debug, Clone)]
pub struct ActiveAnnotation {
    pub annotation: Annotation,
    pub expires_at: Instant,
}

#[derive(Debug, Clone)]
pub struct RemoteCursor {
    pub x: f64,
    pub y: f64,
    pub actor: Actor,
    pub updated_at: Instant,
}

#[derive(Debug, Clone)]
pub struct PendingUserPrompt {
    pub id: u64,
    pub message: String,
    pub actor: Actor,
}

#[derive(Debug, Clone)]
pub struct HostSnapshot {
    pub invite_code: String,
    pub host_label: String,
    pub phase: HostPhase,
    pub permission: PermissionLevel,
    pub ai_paused: bool,
    pub privacy_paused: bool,
    pub path_info: ConnectionPathInfo,
    pub annotations: Vec<ActiveAnnotation>,
    pub ai_cursor: Option<RemoteCursor>,
    pub pending_prompt: Option<PendingUserPrompt>,
    pub audit: Vec<AuditEntry>,
    pub frames_sent: u64,
}

impl Default for HostSnapshot {
    fn default() -> Self {
        Self {
            invite_code: String::new(),
            host_label: default_host_label(),
            phase: HostPhase::Starting,
            permission: PermissionLevel::ViewOnly,
            ai_paused: false,
            privacy_paused: false,
            path_info: ConnectionPathInfo::default(),
            annotations: Vec::new(),
            ai_cursor: None,
            pending_prompt: None,
            audit: Vec::new(),
            frames_sent: 0,
        }
    }
}

#[derive(Debug, Clone)]
pub enum HostCommand {
    ApproveJoin(PermissionLevel),
    DeclineJoin(String),
    SetPermission(PermissionLevel),
    SetAiPaused(bool),
    SetPrivacyPaused(bool),
    PanicStop,
    ReplyPrompt {
        id: u64,
        done: bool,
        note: Option<String>,
    },
    DisconnectPeer,
    Shutdown,
}

#[derive(Clone)]
pub struct HostHandle {
    state: Arc<Mutex<HostSnapshot>>,
    cmd_tx: mpsc::UnboundedSender<HostCommand>,
}

impl HostHandle {
    pub fn snapshot(&self) -> HostSnapshot {
        let mut snap = self.state.lock().unwrap().clone();
        let now = Instant::now();
        snap.annotations.retain(|a| a.expires_at > now);
        if let Some(c) = &snap.ai_cursor
            && now.duration_since(c.updated_at) > Duration::from_secs(5)
        {
            snap.ai_cursor = None;
        }
        snap
    }

    pub fn send(&self, cmd: HostCommand) {
        let _ = self.cmd_tx.send(cmd);
    }

    pub fn panic_stop(&self) {
        self.send(HostCommand::PanicStop);
    }

    pub fn shutdown(&self) {
        self.send(HostCommand::Shutdown);
    }
}

pub async fn start_host(
    config: HostConfig,
    capture: Box<dyn ScreenCapture>,
    input: Box<dyn InputInjector>,
    ui_tree: Arc<dyn UiTreeProvider>,
) -> Result<HostHandle> {
    let ep = bind_host_endpoint(&config.network_mode).await?;
    let secret = generate_secret();
    let ticket = make_ticket(&ep);
    let invite = SessionInvite::new(ticket, secret, config.host_label.clone());
    let invite_code = invite.encode()?;

    let initial = HostSnapshot {
        invite_code: invite_code.clone(),
        host_label: config.host_label.clone(),
        phase: HostPhase::WaitingForHelper,
        permission: config.initial_permission,
        ..Default::default()
    };
    let state = Arc::new(Mutex::new(initial));
    let (cmd_tx, cmd_rx) = mpsc::unbounded_channel();

    let state_bg = state.clone();
    tokio::spawn(async move {
        if let Err(err) = run_host_loop(
            ep,
            secret,
            config,
            capture,
            input,
            ui_tree,
            state_bg.clone(),
            cmd_rx,
        )
        .await
        {
            let mut s = state_bg.lock().unwrap();
            if !matches!(s.phase, HostPhase::Stopped) {
                s.phase = HostPhase::Error(format!("{err:#}"));
            }
        }
    });

    Ok(HostHandle { state, cmd_tx })
}

struct SharedGuard {
    permission: PermissionLevel,
    ai_paused: bool,
    privacy_paused: bool,
}

#[allow(clippy::too_many_arguments)]
async fn run_host_loop(
    ep: iroh::Endpoint,
    secret: [u8; 16],
    config: HostConfig,
    capture: Box<dyn ScreenCapture>,
    input: Box<dyn InputInjector>,
    ui_tree: Arc<dyn UiTreeProvider>,
    state: Arc<Mutex<HostSnapshot>>,
    mut cmd_rx: mpsc::UnboundedReceiver<HostCommand>,
) -> Result<()> {
    let monitors = capture.monitors();
    let capture = Arc::new(Mutex::new(capture));
    let input = Arc::new(Mutex::new(input));
    let host_id_bytes = *ep.id().as_bytes();

    loop {
        tokio::select! {
            cmd = cmd_rx.recv() => {
                match cmd {
                    Some(HostCommand::Shutdown) | None => {
                        state.lock().unwrap().phase = HostPhase::Stopped;
                        ep.close().await;
                        return Ok(());
                    }
                    Some(HostCommand::SetPermission(p)) => {
                        state.lock().unwrap().permission = p;
                    }
                    Some(HostCommand::SetAiPaused(v)) => {
                        state.lock().unwrap().ai_paused = v;
                    }
                    Some(HostCommand::SetPrivacyPaused(v)) => {
                        state.lock().unwrap().privacy_paused = v;
                    }
                    Some(HostCommand::PanicStop) => {
                        let mut s = state.lock().unwrap();
                        s.permission = PermissionLevel::ViewOnly;
                        s.ai_paused = true;
                        input.lock().unwrap().release_all();
                    }
                    _ => {}
                }
            }
            incoming = ep.accept() => {
                let Some(incoming) = incoming else {
                    break;
                };
                let conn = match incoming.await {
                    Ok(c) => c,
                    Err(e) => {
                        tracing::warn!("incoming connection failed: {e:#}");
                        continue;
                    }
                };
                let shutdown = handle_peer_session(
                    conn,
                    &host_id_bytes,
                    &secret,
                    &config,
                    &monitors,
                    capture.clone(),
                    input.clone(),
                    ui_tree.clone(),
                    state.clone(),
                    &mut cmd_rx,
                )
                .await;
                // Always release held keys and reset peer state after a session ends.
                input.lock().unwrap().release_all();
                if shutdown {
                    state.lock().unwrap().phase = HostPhase::Stopped;
                    ep.close().await;
                    return Ok(());
                }
                let mut s = state.lock().unwrap();
                s.phase = HostPhase::WaitingForHelper;
                s.annotations.clear();
                s.ai_cursor = None;
                s.pending_prompt = None;
                s.path_info = ConnectionPathInfo::default();
            }
        }
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
async fn handle_peer_session(
    conn: iroh::endpoint::Connection,
    host_id_bytes: &[u8; 32],
    secret: &[u8; 16],
    config: &HostConfig,
    monitors: &[crate::protocol::MonitorInfo],
    capture: Arc<Mutex<Box<dyn ScreenCapture>>>,
    input: Arc<Mutex<Box<dyn InputInjector>>>,
    ui_tree: Arc<dyn UiTreeProvider>,
    state: Arc<Mutex<HostSnapshot>>,
    cmd_rx: &mut mpsc::UnboundedReceiver<HostCommand>,
) -> bool {
    let Ok((mut ctrl_send, mut ctrl_recv)) = conn.accept_bi().await else {
        return false;
    };

    let hello =
        match tokio::time::timeout(Duration::from_secs(10), read_control(&mut ctrl_recv)).await {
            Ok(Ok(ControlMessage::Hello {
                version,
                secret_b32,
                helper_name,
                prefer_lossless,
            })) => (version, secret_b32, helper_name, prefer_lossless),
            _ => {
                let _ = write_control(
                    &mut ctrl_send,
                    &ControlMessage::Rejected {
                        reason: "Invalid handshake".to_string(),
                    },
                )
                .await;
                return false;
            }
        };

    let (version, secret_b32, helper_name, prefer_lossless) = hello;
    if version != PROTOCOL_VERSION {
        let _ = write_control(
            &mut ctrl_send,
            &ControlMessage::Rejected {
                reason: format!("Protocol version mismatch (host v{PROTOCOL_VERSION})"),
            },
        )
        .await;
        return false;
    }

    let provided_secret = data_encoding::BASE32_NOPAD
        .decode(secret_b32.trim().as_bytes())
        .unwrap_or_default();
    if !ct_eq(&provided_secret, secret) {
        let _ = write_control(
            &mut ctrl_send,
            &ControlMessage::Rejected {
                reason: "Invalid session code".to_string(),
            },
        )
        .await;
        return false;
    }

    let helper_id = conn.remote_id();
    let sas_code = derive_sas_code(host_id_bytes, helper_id.as_bytes(), secret);
    let peer_id_short = helper_id.to_string().chars().take(10).collect::<String>();
    let clean_helper = if helper_name.trim().is_empty() {
        "Helper".to_string()
    } else {
        helper_name.chars().take(48).collect()
    };

    let _ = write_control(
        &mut ctrl_send,
        &ControlMessage::AwaitingApproval {
            sas_code: sas_code.clone(),
            host_label: config.host_label.clone(),
        },
    )
    .await;

    let approved_perm = if config.auto_accept {
        config.initial_permission
    } else {
        state.lock().unwrap().phase = HostPhase::PendingApproval(PendingJoin {
            helper_name: clean_helper.clone(),
            sas_code: sas_code.clone(),
            peer_id_short: peer_id_short.clone(),
        });
        loop {
            tokio::select! {
                cmd = cmd_rx.recv() => match cmd {
                    Some(HostCommand::ApproveJoin(perm)) => break perm,
                    Some(HostCommand::DeclineJoin(reason)) => {
                        let _ = write_control(&mut ctrl_send, &ControlMessage::Rejected { reason }).await;
                        return false;
                    }
                    Some(HostCommand::Shutdown) | None => {
                        let _ = write_control(&mut ctrl_send, &ControlMessage::Rejected { reason: "Host closed".to_string() }).await;
                        return true;
                    }
                    _ => {}
                },
                _ = conn.closed() => return false,
            }
        }
    };

    let chosen_codec = if prefer_lossless {
        VideoCodecKind::ZstdRgba
    } else {
        config.codec
    };
    let (_, _, init_w, init_h) = capture.lock().unwrap().bounds();
    let sysinfo = collect_sysinfo(&config.host_label, monitors.to_vec());

    let (ai_paused, privacy_paused) = {
        let mut s = state.lock().unwrap();
        s.permission = approved_perm;
        s.phase = HostPhase::Connected(ConnectedPeer {
            helper_name: clean_helper.clone(),
            sas_code: sas_code.clone(),
            peer_id_short,
        });
        s.path_info = connection_path_info(&conn);
        (s.ai_paused, s.privacy_paused)
    };

    if write_control(
        &mut ctrl_send,
        &ControlMessage::Welcome {
            version: PROTOCOL_VERSION,
            host_label: config.host_label.clone(),
            sas_code,
            width: init_w,
            height: init_h,
            permission: approved_perm,
            ai_paused,
            privacy_paused,
            codec: chosen_codec,
            sysinfo,
        },
    )
    .await
    .is_err()
    {
        return false;
    }

    let guard = Arc::new(Mutex::new(SharedGuard {
        permission: approved_perm,
        ai_paused,
        privacy_paused,
    }));
    let stop_flag = Arc::new(AtomicBool::new(false));
    let keyframe_flag = Arc::new(AtomicBool::new(true));

    // Spawn dedicated capture & encode thread so heavy pixel work never blocks QUIC control/input.
    let (frame_tx, mut frame_rx) = watch::channel::<Option<Arc<Vec<u8>>>>(None);
    let cap_stop = stop_flag.clone();
    let cap_kf = keyframe_flag.clone();
    let cap_guard = guard.clone();
    let cap_ref = capture.clone();
    let max_width = config.max_width;
    let target_fps = config.fps.clamp(5, 60);
    let bitrate_bps = config.bitrate_bps;

    let capture_thread = std::thread::spawn(move || {
        let Ok(mut encoder) = VideoEncoder::new(chosen_codec, bitrate_bps, target_fps as f32)
        else {
            return;
        };
        let mut last_fp: Option<u64> = None;
        let mut last_sent = Instant::now() - Duration::from_secs(10);
        let active_interval = Duration::from_millis((1000 / target_fps.max(1)) as u64);
        let idle_heartbeat = Duration::from_millis(500);

        while !cap_stop.load(Ordering::Relaxed) {
            let t0 = Instant::now();
            let privacy = cap_guard.lock().unwrap().privacy_paused;
            let raw = if privacy {
                let (_, _, w, h) = cap_ref.lock().unwrap().bounds();
                privacy_shield_frame(w.min(max_width), h.min(max_width))
            } else {
                match cap_ref.lock().unwrap().capture() {
                    Ok(f) => f.fit_even(max_width),
                    Err(e) => {
                        tracing::warn!("capture error: {e:#}");
                        std::thread::sleep(Duration::from_millis(250));
                        continue;
                    }
                }
            };

            let fp = raw.visual_fingerprint();
            let force_kf = cap_kf.swap(false, Ordering::AcqRel);
            if force_kf {
                encoder.request_keyframe();
            }
            let changed = last_fp != Some(fp);
            if changed || force_kf || last_sent.elapsed() >= idle_heartbeat {
                match encoder.encode(&raw, privacy) {
                    Ok(pkt) => {
                        let bytes = Arc::new(pkt.encode());
                        let _ = frame_tx.send(Some(bytes));
                        last_fp = Some(fp);
                        last_sent = Instant::now();
                    }
                    Err(e) => {
                        tracing::warn!("encode error: {e:#}");
                    }
                }
            }

            let spent = t0.elapsed();
            if spent < active_interval {
                std::thread::sleep(active_interval - spent);
            }
        }
    });

    // Spawn video sender task (each frame sent on its own QUIC uni-stream so input never waits).
    let vid_conn = conn.clone();
    let vid_state = state.clone();
    let vid_stop = stop_flag.clone();
    let video_task = tokio::spawn(async move {
        while !vid_stop.load(Ordering::Relaxed) {
            if frame_rx.changed().await.is_err() {
                break;
            }
            let maybe = frame_rx.borrow().clone();
            let Some(bytes) = maybe else {
                continue;
            };
            match vid_conn.open_uni().await {
                Ok(mut stream) => {
                    if stream.write_all(&bytes).await.is_ok() {
                        let _ = stream.finish();
                        vid_state.lock().unwrap().frames_sent += 1;
                    }
                }
                Err(_) => break,
            }
        }
    });

    // Outgoing control writer channel.
    let (out_tx, mut out_rx) = mpsc::unbounded_channel::<ControlMessage>();
    let ctrl_writer = tokio::spawn(async move {
        while let Some(msg) = out_rx.recv().await {
            if write_control(&mut ctrl_send, &msg).await.is_err() {
                break;
            }
        }
    });

    let mut path_tick = tokio::time::interval(Duration::from_secs(1));
    let mut audit_ring: VecDeque<AuditEntry> = VecDeque::with_capacity(100);
    let mut should_shutdown = false;

    loop {
        tokio::select! {
            _ = path_tick.tick() => {
                let info = connection_path_info(&conn);
                state.lock().unwrap().path_info = info;
            }
            cmd = cmd_rx.recv() => {
                match cmd {
                    Some(HostCommand::SetPermission(perm)) => {
                        let mut g = guard.lock().unwrap();
                        if g.permission.allows_input() && !perm.allows_input() {
                            input.lock().unwrap().release_all();
                        }
                        g.permission = perm;
                        let (ai_p, priv_p) = (g.ai_paused, g.privacy_paused);
                        drop(g);
                        state.lock().unwrap().permission = perm;
                        let _ = out_tx.send(ControlMessage::PermissionChanged {
                            permission: perm,
                            ai_paused: ai_p,
                            privacy_paused: priv_p,
                        });
                    }
                    Some(HostCommand::SetAiPaused(paused)) => {
                        let mut g = guard.lock().unwrap();
                        g.ai_paused = paused;
                        let (perm, priv_p) = (g.permission, g.privacy_paused);
                        drop(g);
                        state.lock().unwrap().ai_paused = paused;
                        let _ = out_tx.send(ControlMessage::PermissionChanged {
                            permission: perm,
                            ai_paused: paused,
                            privacy_paused: priv_p,
                        });
                    }
                    Some(HostCommand::SetPrivacyPaused(paused)) => {
                        let mut g = guard.lock().unwrap();
                        g.privacy_paused = paused;
                        if paused {
                            input.lock().unwrap().release_all();
                        }
                        let (perm, ai_p) = (g.permission, g.ai_paused);
                        drop(g);
                        keyframe_flag.store(true, Ordering::Release);
                        state.lock().unwrap().privacy_paused = paused;
                        let _ = out_tx.send(ControlMessage::PermissionChanged {
                            permission: perm,
                            ai_paused: ai_p,
                            privacy_paused: paused,
                        });
                    }
                    Some(HostCommand::PanicStop) => {
                        {
                            let mut g = guard.lock().unwrap();
                            g.permission = PermissionLevel::ViewOnly;
                            g.ai_paused = true;
                        }
                        input.lock().unwrap().release_all();
                        let priv_p = {
                            let mut s = state.lock().unwrap();
                            s.permission = PermissionLevel::ViewOnly;
                            s.ai_paused = true;
                            s.privacy_paused
                        };
                        let _ = out_tx.send(ControlMessage::PermissionChanged {
                            permission: PermissionLevel::ViewOnly,
                            ai_paused: true,
                            privacy_paused: priv_p,
                        });
                    }
                    Some(HostCommand::ReplyPrompt { id, done, note }) => {
                        state.lock().unwrap().pending_prompt = None;
                        let _ = out_tx.send(ControlMessage::AskUserReply { id, done, note });
                    }
                    Some(HostCommand::DisconnectPeer) => {
                        conn.close(0u32.into(), b"host disconnected");
                        break;
                    }
                    Some(HostCommand::Shutdown) | None => {
                        should_shutdown = true;
                        conn.close(0u32.into(), b"host shutdown");
                        break;
                    }
                    _ => {}
                }
            }
            msg = read_control(&mut ctrl_recv) => {
                let Ok(msg) = msg else {
                    break;
                };
                handle_control_message(
                    msg,
                    &guard,
                    &keyframe_flag,
                    &capture,
                    &input,
                    &ui_tree,
                    &config.host_label,
                    monitors,
                    &state,
                    &mut audit_ring,
                    &out_tx,
                );
            }
        }
    }

    stop_flag.store(true, Ordering::Release);
    video_task.abort();
    ctrl_writer.abort();
    let _ = capture_thread.join();
    should_shutdown
}

#[allow(clippy::too_many_arguments)]
fn handle_control_message(
    msg: ControlMessage,
    guard: &Arc<Mutex<SharedGuard>>,
    keyframe_flag: &Arc<AtomicBool>,
    capture: &Arc<Mutex<Box<dyn ScreenCapture>>>,
    input: &Arc<Mutex<Box<dyn InputInjector>>>,
    ui_tree: &Arc<dyn UiTreeProvider>,
    host_label: &str,
    monitors: &[crate::protocol::MonitorInfo],
    state: &Arc<Mutex<HostSnapshot>>,
    audit_ring: &mut VecDeque<AuditEntry>,
    out_tx: &mpsc::UnboundedSender<ControlMessage>,
) {
    let mut record_audit = |actor: Actor, summary: String, blocked: bool| {
        let entry = AuditEntry {
            ts_us: now_us(),
            actor,
            summary,
            blocked,
        };
        if audit_ring.len() >= 100 {
            audit_ring.pop_front();
        }
        audit_ring.push_back(entry.clone());
        state.lock().unwrap().audit = audit_ring.iter().cloned().collect();
        let _ = out_tx.send(ControlMessage::Audit(entry));
    };

    let check_input_allowed = |actor: &Actor| -> Result<(), String> {
        let g = guard.lock().unwrap();
        if g.privacy_paused {
            return Err("Screen is paused for privacy".to_string());
        }
        if !g.permission.allows_input() {
            return Err(format!(
                "Remote control not granted (current mode: {})",
                g.permission.label()
            ));
        }
        if actor.is_ai() && g.ai_paused {
            return Err("AI actions are paused by the host".to_string());
        }
        Ok(())
    };

    let bounds = capture.lock().unwrap().bounds();

    match msg {
        ControlMessage::RequestKeyframe => {
            keyframe_flag.store(true, Ordering::Release);
        }
        ControlMessage::Ping { ts_us } => {
            let _ = out_tx.send(ControlMessage::Pong {
                ts_us,
                host_us: now_us(),
            });
        }
        ControlMessage::GetSysInfo { request_id } => {
            let info = collect_sysinfo(host_label, monitors.to_vec());
            let _ = out_tx.send(ControlMessage::SysInfoResult { request_id, info });
        }
        ControlMessage::GetUiTree { request_id } => {
            let g = guard.lock().unwrap();
            let tree = if g.privacy_paused {
                crate::protocol::UiTree {
                    captured_us: now_us(),
                    screen_width: bounds.2,
                    screen_height: bounds.3,
                    active_window: Some("Paused for privacy".to_string()),
                    password_field_focused: true,
                    nodes: Vec::new(),
                    source: "privacy-paused".to_string(),
                }
            } else {
                drop(g);
                ui_tree.snapshot(bounds.2, bounds.3)
            };
            let _ = out_tx.send(ControlMessage::UiTreeResult { request_id, tree });
        }
        ControlMessage::GetClipboard { request_id } => {
            let g = guard.lock().unwrap();
            let text = if g.privacy_paused || !g.permission.allows_input() {
                None
            } else {
                arboard::Clipboard::new()
                    .ok()
                    .and_then(|mut cb| cb.get_text().ok())
            };
            let _ = out_tx.send(ControlMessage::ClipboardResult { request_id, text });
        }
        ControlMessage::SetClipboard { text, actor } => {
            if let Err(reason) = check_input_allowed(&actor) {
                record_audit(actor, format!("Clipboard blocked: {reason}"), true);
                let _ = out_tx.send(ControlMessage::ActionRejected { reason });
                return;
            }
            if let Ok(mut cb) = arboard::Clipboard::new() {
                let _ = cb.set_text(text);
            }
            record_audit(actor, "Updated clipboard".to_string(), false);
        }
        ControlMessage::Annotate(ann) => {
            let g = guard.lock().unwrap();
            if g.privacy_paused || !g.permission.allows_annotations() {
                let reason = "Annotations require Guide or Full control permission".to_string();
                drop(g);
                record_audit(ann.actor, format!("Highlight blocked: {reason}"), true);
                let _ = out_tx.send(ControlMessage::ActionRejected { reason });
                return;
            }
            drop(g);
            let ttl = Duration::from_millis(ann.ttl_ms.clamp(500, 30_000) as u64);
            let actor = ann.actor.clone();
            let label = ann.label.clone();
            {
                let mut s = state.lock().unwrap();
                s.annotations.retain(|a| a.annotation.id != ann.id);
                s.annotations.push(ActiveAnnotation {
                    annotation: ann,
                    expires_at: Instant::now() + ttl,
                });
            }
            record_audit(actor, format!("Highlighted: {label}"), false);
        }
        ControlMessage::ClearAnnotations => {
            state.lock().unwrap().annotations.clear();
        }
        ControlMessage::AskUser { id, message, actor } => {
            state.lock().unwrap().pending_prompt = Some(PendingUserPrompt {
                id,
                message: message.clone(),
                actor: actor.clone(),
            });
            record_audit(actor, format!("Prompted user: {message}"), false);
        }
        ControlMessage::PointerMove { x, y, actor } => {
            if actor.is_ai() {
                state.lock().unwrap().ai_cursor = Some(RemoteCursor {
                    x,
                    y,
                    actor: actor.clone(),
                    updated_at: Instant::now(),
                });
            }
            if check_input_allowed(&actor).is_ok() {
                let _ = input.lock().unwrap().move_pointer(x, y, bounds);
            }
        }
        ControlMessage::MouseButton {
            button,
            down,
            x,
            y,
            actor,
        } => {
            if let Err(reason) = check_input_allowed(&actor) {
                record_audit(actor, format!("Mouse blocked: {reason}"), true);
                let _ = out_tx.send(ControlMessage::ActionRejected { reason });
                return;
            }
            if let (Some(nx), Some(ny)) = (x, y)
                && actor.is_ai()
            {
                state.lock().unwrap().ai_cursor = Some(RemoteCursor {
                    x: nx,
                    y: ny,
                    actor: actor.clone(),
                    updated_at: Instant::now(),
                });
            }
            let _ = input
                .lock()
                .unwrap()
                .mouse_button(button, down, x.zip(y), bounds);
        }
        ControlMessage::Click {
            button,
            x,
            y,
            double,
            actor,
        } => {
            if let Err(reason) = check_input_allowed(&actor) {
                record_audit(actor, format!("Click blocked: {reason}"), true);
                let _ = out_tx.send(ControlMessage::ActionRejected { reason });
                return;
            }
            if actor.is_ai() {
                state.lock().unwrap().ai_cursor = Some(RemoteCursor {
                    x,
                    y,
                    actor: actor.clone(),
                    updated_at: Instant::now(),
                });
            }
            let _ = input.lock().unwrap().click(button, x, y, double, bounds);
            let kind = if double { "Double-clicked" } else { "Clicked" };
            record_audit(
                actor,
                format!(
                    "{kind} ({:.0}%, {:.0}%)",
                    x.clamp(0.0, 1.0) * 100.0,
                    y.clamp(0.0, 1.0) * 100.0
                ),
                false,
            );
        }
        ControlMessage::Drag {
            x1,
            y1,
            x2,
            y2,
            button,
            actor,
        } => {
            if let Err(reason) = check_input_allowed(&actor) {
                record_audit(actor, format!("Drag blocked: {reason}"), true);
                let _ = out_tx.send(ControlMessage::ActionRejected { reason });
                return;
            }
            if actor.is_ai() {
                state.lock().unwrap().ai_cursor = Some(RemoteCursor {
                    x: x2,
                    y: y2,
                    actor: actor.clone(),
                    updated_at: Instant::now(),
                });
            }
            let _ = input.lock().unwrap().drag(x1, y1, x2, y2, button, bounds);
            record_audit(actor, "Dragged selection".to_string(), false);
        }
        ControlMessage::Key { key, down, actor } => {
            if let Err(reason) = check_input_allowed(&actor) {
                record_audit(actor, format!("Key blocked: {reason}"), true);
                let _ = out_tx.send(ControlMessage::ActionRejected { reason });
                return;
            }
            if actor.is_ai() && ui_tree.snapshot(bounds.2, bounds.3).password_field_focused {
                let reason = "Blocked: password field is focused; use ask_user so the user types it themselves".to_string();
                record_audit(actor, reason.clone(), true);
                let _ = out_tx.send(ControlMessage::ActionRejected { reason });
                return;
            }
            let _ = input.lock().unwrap().key(&key, down);
        }
        ControlMessage::KeyCombo { keys, actor } => {
            if let Err(reason) = check_input_allowed(&actor) {
                record_audit(actor, format!("Key combo blocked: {reason}"), true);
                let _ = out_tx.send(ControlMessage::ActionRejected { reason });
                return;
            }
            if actor.is_ai() && ui_tree.snapshot(bounds.2, bounds.3).password_field_focused {
                let reason = "Blocked: password field is focused; use ask_user instead".to_string();
                record_audit(actor, reason.clone(), true);
                let _ = out_tx.send(ControlMessage::ActionRejected { reason });
                return;
            }
            let _ = input.lock().unwrap().key_combo(&keys);
            record_audit(
                actor,
                format!("Pressed key combo ({} keys)", keys.len()),
                false,
            );
        }
        ControlMessage::TypeText { text, actor } => {
            if let Err(reason) = check_input_allowed(&actor) {
                record_audit(actor, format!("Typing blocked: {reason}"), true);
                let _ = out_tx.send(ControlMessage::ActionRejected { reason });
                return;
            }
            if actor.is_ai() && ui_tree.snapshot(bounds.2, bounds.3).password_field_focused {
                let reason = "Blocked: password field is focused; use ask_user so the user types their password".to_string();
                record_audit(actor, reason.clone(), true);
                let _ = out_tx.send(ControlMessage::ActionRejected { reason });
                return;
            }
            let _ = input.lock().unwrap().type_text(&text);
            record_audit(
                actor,
                format!("Typed {} chars", text.chars().count()),
                false,
            );
        }
        ControlMessage::Scroll {
            dx,
            dy,
            x,
            y,
            actor,
        } => {
            if let Err(reason) = check_input_allowed(&actor) {
                record_audit(actor, format!("Scroll blocked: {reason}"), true);
                let _ = out_tx.send(ControlMessage::ActionRejected { reason });
                return;
            }
            let _ = input.lock().unwrap().scroll(dx, dy, x.zip(y), bounds);
        }
        ControlMessage::ReleaseAll => {
            input.lock().unwrap().release_all();
        }
        _ => {}
    }
}
