use anyhow::Result;
use clap::{Parser, Subcommand, ValueEnum};
use showscreen::{
    a11y::{SyntheticUiTree, SystemUiTree, UiTreeProvider},
    ai_bridge::{call_bridge, mcp_config_snippet, run_mcp_stdio, start_bridge},
    capture::{ScreenCapture, SyntheticCapture, SystemCapture},
    host::{HostConfig, default_host_label, start_host},
    input::{InputInjector, RecordingInput, SystemInput},
    protocol::{AiMode, MouseBtn, PermissionLevel, VideoCodecKind},
    rendezvous::{code_base_url, register_short_code, resolve_join_input, revoke_short_code},
    theme::ThemeMode,
    transport::NetworkMode,
    ui::{GuiLaunchOptions, run_gui},
    viewer::{AiToolRequest, ViewerConfig, ViewerPhase, connect_viewer},
};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

#[derive(Parser, Debug)]
#[command(
    name = "showscreen",
    about = "Open-source P2P remote support with native AI debugging (vision, UI tree, cursor, keyboard)",
    disable_version_flag = true
)]
struct Cli {
    /// Print build version and exit.
    #[arg(short = 'V', long = "version")]
    version: bool,

    /// Disable relays (direct LAN/IP peer-to-peer only).
    #[arg(long, global = true)]
    lan_only: bool,

    /// Optional custom self-hosted relay URL (e.g. https://relay.example.com).
    #[arg(long, global = true)]
    relay: Option<String>,

    /// Initial UI theme (dark or light).
    #[arg(long, value_enum, default_value = "dark", global = true)]
    theme: ThemeArg,

    #[command(subcommand)]
    command: Option<Commands>,
}

#[derive(Clone, Copy, Debug, ValueEnum)]
enum ThemeArg {
    Dark,
    Light,
}

impl From<ThemeArg> for ThemeMode {
    fn from(v: ThemeArg) -> Self {
        match v {
            ThemeArg::Dark => ThemeMode::Dark,
            ThemeArg::Light => ThemeMode::Light,
        }
    }
}

#[derive(Clone, Copy, Debug, ValueEnum)]
enum PermArg {
    View,
    Guide,
    Control,
}

impl From<PermArg> for PermissionLevel {
    fn from(v: PermArg) -> Self {
        match v {
            PermArg::View => PermissionLevel::ViewOnly,
            PermArg::Guide => PermissionLevel::Guide,
            PermArg::Control => PermissionLevel::Control,
        }
    }
}

#[derive(Clone, Copy, Debug, ValueEnum)]
enum AiModeArg {
    Off,
    Copilot,
    Supervised,
    #[value(alias = "autonomous")]
    Auto,
}

impl From<AiModeArg> for AiMode {
    fn from(v: AiModeArg) -> Self {
        match v {
            AiModeArg::Off => AiMode::Off,
            AiModeArg::Copilot => AiMode::Copilot,
            AiModeArg::Supervised => AiMode::Supervised,
            AiModeArg::Auto => AiMode::Autonomous,
        }
    }
}

#[derive(Subcommand, Debug)]
enum Commands {
    /// Share this screen and print a 6-digit phone code (or offline SHOW-... ticket).
    Host {
        #[arg(long)]
        name: Option<String>,
        /// Automatically accept the incoming connection (useful for headless/CI testing).
        #[arg(long)]
        auto_accept: bool,
        #[arg(long, value_enum, default_value = "view")]
        permission: PermArg,
        /// Use a synthetic test display instead of the live desktop.
        #[arg(long)]
        synthetic: bool,
        /// Launch the desktop GUI directly in Host mode instead of headless CLI.
        #[arg(long)]
        gui: bool,
        /// Use lossless video frames instead of H.264.
        #[arg(long)]
        lossless: bool,
    },
    /// Join a remote screen using a 6-digit phone code or offline SHOW-... ticket.
    Join {
        code: String,
        #[arg(long)]
        name: Option<String>,
        #[arg(long, value_enum, default_value = "copilot")]
        ai_mode: AiModeArg,
        /// Run headlessly (no GUI window; exposes local AI bridge for MCP / CLI).
        #[arg(long)]
        headless: bool,
        /// Request lossless frames.
        #[arg(long)]
        lossless: bool,
    },
    /// Start the standard Model Context Protocol (MCP) server over stdio for Claude Code / Codex / Glyphae.
    Mcp,
    /// Print ready-to-paste MCP configuration JSON.
    McpConfig,
    /// Drive the active remote ShowScreen session from an AI agent or shell script.
    Ai {
        #[command(subcommand)]
        action: AiCommands,
    },
}

#[derive(Subcommand, Debug)]
enum AiCommands {
    /// Show live session status, P2P/Relay path, permissions, and recent audit events.
    Status,
    /// Capture the latest remote screen frame as a PNG file.
    Shot {
        /// Destination PNG path.
        #[arg(default_value = "remote-screen.png")]
        out: PathBuf,
        #[arg(long)]
        crop_x: Option<u32>,
        #[arg(long)]
        crop_y: Option<u32>,
        #[arg(long)]
        crop_w: Option<u32>,
        #[arg(long)]
        crop_h: Option<u32>,
        #[arg(long)]
        max_width: Option<u32>,
    },
    /// Read the remote OS accessibility tree (buttons, inputs, bounds; passwords redacted).
    Tree,
    /// Read remote OS, architecture, monitors, and ShowScreen version.
    Sysinfo,
    /// Draw a labeled visual highlight box on the remote screen (no click).
    Highlight {
        x: f64,
        y: f64,
        label: String,
        #[arg(long, default_value_t = 140.0)]
        w: f64,
        #[arg(long, default_value_t = 44.0)]
        h: f64,
        #[arg(long, default_value_t = 5000)]
        ttl_ms: u32,
        #[arg(long)]
        normalized: bool,
        #[arg(long, default_value = "CLI")]
        agent: String,
    },
    /// Move the remote AI cursor.
    Move {
        x: f64,
        y: f64,
        #[arg(long)]
        normalized: bool,
        #[arg(long, default_value = "CLI")]
        agent: String,
    },
    /// Click at (x, y) on the remote screen.
    Click {
        x: f64,
        y: f64,
        #[arg(long, default_value = "left")]
        button: String,
        #[arg(long)]
        double: bool,
        #[arg(long)]
        normalized: bool,
        #[arg(long)]
        reason: Option<String>,
        #[arg(long, default_value = "CLI")]
        agent: String,
    },
    /// Drag from (x1, y1) to (x2, y2).
    Drag {
        x1: f64,
        y1: f64,
        x2: f64,
        y2: f64,
        #[arg(long)]
        normalized: bool,
        #[arg(long)]
        reason: Option<String>,
        #[arg(long, default_value = "CLI")]
        agent: String,
    },
    /// Type UTF-8 text (blocked automatically on password fields).
    Type {
        text: String,
        #[arg(long)]
        reason: Option<String>,
        #[arg(long, default_value = "CLI")]
        agent: String,
    },
    /// Press a key or shortcut combo (e.g. Enter, Ctrl+C, Cmd+Space).
    Press {
        combo: String,
        #[arg(long)]
        reason: Option<String>,
        #[arg(long, default_value = "CLI")]
        agent: String,
    },
    /// Scroll horizontally/vertically.
    Scroll {
        #[arg(long, default_value_t = 0.0)]
        dx: f32,
        #[arg(long, default_value_t = -3.0)]
        dy: f32,
        #[arg(long)]
        x: Option<f64>,
        #[arg(long)]
        y: Option<f64>,
        #[arg(long)]
        normalized: bool,
        #[arg(long, default_value = "CLI")]
        agent: String,
    },
    /// Ask the remote user to complete a sensitive action (like typing a password) and click Done.
    Ask {
        message: String,
        #[arg(long, default_value = "CLI")]
        agent: String,
    },
    /// Read or set the remote clipboard.
    Clipboard {
        /// Optional text to write; omit to read.
        text: Option<String>,
        #[arg(long, default_value = "CLI")]
        agent: String,
    },
}

fn network_mode(cli: &Cli) -> NetworkMode {
    if cli.lan_only {
        NetworkMode::LanOnly
    } else if let Some(url) = &cli.relay {
        NetworkMode::CustomRelay(url.clone())
    } else {
        NetworkMode::Auto
    }
}

fn main() -> Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("warn")),
        )
        .with_writer(std::io::stderr)
        .init();

    let cli = Cli::parse();
    if cli.version {
        println!("ShowScreen {}", showscreen::version());
        return Ok(());
    }

    let net = network_mode(&cli);
    let initial_theme: ThemeMode = cli.theme.into();
    let rt = Arc::new(tokio::runtime::Runtime::new()?);

    match cli.command {
        None => run_gui(
            rt,
            GuiLaunchOptions {
                network_mode: net,
                initial_theme,
                ..Default::default()
            },
        ),
        Some(Commands::Mcp) => rt.block_on(run_mcp_stdio()),
        Some(Commands::McpConfig) => {
            println!("{}", mcp_config_snippet());
            Ok(())
        }
        Some(Commands::Host {
            name,
            auto_accept,
            permission,
            synthetic,
            gui,
            lossless,
        }) => {
            if gui {
                return run_gui(
                    rt,
                    GuiLaunchOptions {
                        auto_host: true,
                        synthetic,
                        network_mode: net,
                        initial_theme,
                        ..Default::default()
                    },
                );
            }
            rt.block_on(async move {
                let capture: Box<dyn ScreenCapture> = if synthetic {
                    Box::new(SyntheticCapture::new(1280, 720))
                } else {
                    Box::new(SystemCapture::new(0)?)
                };
                let input: Box<dyn InputInjector> = if synthetic {
                    Box::new(RecordingInput::default())
                } else {
                    SystemInput::new()
                        .map(|i| Box::new(i) as Box<dyn InputInjector>)
                        .unwrap_or_else(|_| Box::new(RecordingInput::default()))
                };
                let ui_tree: Arc<dyn UiTreeProvider> = if synthetic {
                    Arc::new(SyntheticUiTree::new(false))
                } else {
                    Arc::new(SystemUiTree)
                };
                let net_for_short = net.clone();
                let cfg = HostConfig {
                    host_label: name.unwrap_or_else(default_host_label),
                    network_mode: net,
                    auto_accept,
                    initial_permission: permission.into(),
                    codec: if lossless {
                        VideoCodecKind::ZstdRgba
                    } else {
                        VideoCodecKind::H264
                    },
                    ..Default::default()
                };
                let handle = start_host(cfg, capture, input, ui_tree).await?;
                let snap = handle.snapshot();
                let short = if !matches!(net_for_short, NetworkMode::LanOnly) {
                    if let Some(base) = code_base_url() {
                        register_short_code(&base, &snap.invite_code).await.ok()
                    } else {
                        None
                    }
                } else {
                    None
                };
                println!("ShowScreen {} hosting ready.", showscreen::version());
                if let Some(sc) = &short {
                    println!("PHONE CODE (5 min): {}", sc.formatted);
                }
                println!("CODE: {}", snap.invite_code);
                println!("Press Ctrl+C to stop sharing.");
                tokio::signal::ctrl_c().await?;
                if let Some(sc) = short {
                    revoke_short_code(&sc).await;
                }
                handle.shutdown();
                Ok(())
            })
        }
        Some(Commands::Join {
            code,
            name,
            ai_mode,
            headless,
            lossless,
        }) => {
            if !headless {
                return run_gui(
                    rt,
                    GuiLaunchOptions {
                        initial_join_code: Some(code),
                        initial_helper_name: name,
                        network_mode: net,
                        initial_ai_mode: ai_mode.into(),
                        initial_theme,
                        ..Default::default()
                    },
                );
            }
            rt.block_on(async move {
                let invite_code = resolve_join_input(&code, &net).await?;
                let cfg = ViewerConfig {
                    invite_code,
                    helper_name: name.unwrap_or_else(|| "Helper".to_string()),
                    network_mode: net,
                    initial_ai_mode: ai_mode.into(),
                    prefer_lossless: lossless,
                };
                let handle = connect_viewer(cfg).await?;
                let _bridge = start_bridge(handle.clone()).await?;
                eprintln!(
                    "ShowScreen {} headless viewer active. Local AI bridge ready (`showscreen mcp` / `showscreen ai status`).",
                    showscreen::version()
                );
                loop {
                    tokio::select! {
                        _ = tokio::signal::ctrl_c() => {
                            handle.disconnect();
                            break;
                        }
                        _ = tokio::time::sleep(Duration::from_millis(500)) => {
                            let s = handle.snapshot();
                            match s.phase {
                                ViewerPhase::Rejected(r) | ViewerPhase::Disconnected(r) => {
                                    eprintln!("Session ended: {r}");
                                    break;
                                }
                                _ => {}
                            }
                        }
                    }
                }
                Ok(())
            })
        }
        Some(Commands::Ai { action }) => rt.block_on(run_ai_cli(action)),
    }
}

async fn run_ai_cli(action: AiCommands) -> Result<()> {
    let mut shot_out: Option<PathBuf> = None;
    let req = match action {
        AiCommands::Status => AiToolRequest::Status,
        AiCommands::Shot {
            out,
            crop_x,
            crop_y,
            crop_w,
            crop_h,
            max_width,
        } => {
            shot_out = Some(out);
            AiToolRequest::Screenshot {
                crop_x,
                crop_y,
                crop_w,
                crop_h,
                max_width,
            }
        }
        AiCommands::Tree => AiToolRequest::UiTree,
        AiCommands::Sysinfo => AiToolRequest::SysInfo,
        AiCommands::Highlight {
            x,
            y,
            label,
            w,
            h,
            ttl_ms,
            normalized,
            agent,
        } => AiToolRequest::Highlight {
            x,
            y,
            w,
            h,
            label,
            ttl_ms,
            normalized,
            agent,
        },
        AiCommands::Move {
            x,
            y,
            normalized,
            agent,
        } => AiToolRequest::MoveCursor {
            x,
            y,
            normalized,
            agent,
        },
        AiCommands::Click {
            x,
            y,
            button,
            double,
            normalized,
            reason,
            agent,
        } => {
            let btn = match button.as_str() {
                "right" => MouseBtn::Right,
                "middle" => MouseBtn::Middle,
                _ => MouseBtn::Left,
            };
            AiToolRequest::Click {
                x,
                y,
                button: btn,
                double,
                normalized,
                reason,
                agent,
            }
        }
        AiCommands::Drag {
            x1,
            y1,
            x2,
            y2,
            normalized,
            reason,
            agent,
        } => AiToolRequest::Drag {
            x1,
            y1,
            x2,
            y2,
            button: MouseBtn::Left,
            normalized,
            reason,
            agent,
        },
        AiCommands::Type {
            text,
            reason,
            agent,
        } => AiToolRequest::TypeText {
            text,
            reason,
            agent,
        },
        AiCommands::Press {
            combo,
            reason,
            agent,
        } => AiToolRequest::PressKey {
            combo,
            reason,
            agent,
        },
        AiCommands::Scroll {
            dx,
            dy,
            x,
            y,
            normalized,
            agent,
        } => AiToolRequest::Scroll {
            dx,
            dy,
            x,
            y,
            normalized,
            agent,
        },
        AiCommands::Ask { message, agent } => AiToolRequest::AskUser { message, agent },
        AiCommands::Clipboard { text, agent } => match text {
            Some(t) => AiToolRequest::SetClipboard { text: t, agent },
            None => AiToolRequest::GetClipboard,
        },
    };

    let mut resp = call_bridge(req).await?;
    if let (Some(path), Some(b64)) = (shot_out, resp.image_png_base64.take()) {
        let png = base64::Engine::decode(&base64::engine::general_purpose::STANDARD, b64)?;
        std::fs::write(&path, png)?;
        let out = serde_json::json!({
            "ok": resp.ok,
            "path": path.display().to_string(),
            "message": resp.message,
            "data": resp.data,
        });
        println!("{}", serde_json::to_string_pretty(&out)?);
    } else {
        println!("{}", serde_json::to_string_pretty(&resp)?);
    }
    if !resp.ok {
        std::process::exit(1);
    }
    Ok(())
}
