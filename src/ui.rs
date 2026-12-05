use crate::a11y::SystemUiTree;
use crate::ai_bridge::{AiBridgeServer, mcp_config_snippet, start_bridge};
use crate::capture::{ScreenCapture, SyntheticCapture, SystemCapture};
use crate::host::{HostCommand, HostConfig, HostHandle, HostPhase, default_host_label, start_host};
use crate::input::{InputInjector, RecordingInput, SystemInput};
use crate::protocol::{Actor, AiMode, ControlMessage, KeyToken, MouseBtn, PermissionLevel};
use crate::rendezvous::{
    ShortCode, code_base_url, register_short_code, resolve_join_input, revoke_short_code,
};
use crate::theme::{
    self, ButtonTier, IconKind, Palette, ThemeMode, draw_icon_tile, draw_logo_mark, font_mono,
    font_regular, font_semibold, machined_button, machined_card, paint_ambient_backdrop,
    paint_top_catchlight, recessed_input, segmented_track, status_pill, theme_toggle_button,
};
use crate::transport::NetworkMode;
use crate::viewer::{ViewerConfig, ViewerHandle, ViewerPhase, connect_viewer};
use anyhow::Result;
use egui::{
    Align, Align2, Color32, ColorImage, CornerRadius, Frame, Layout, Margin, Pos2, Rect, RichText,
    Sense, Stroke, StrokeKind, TextureHandle, TextureOptions, Vec2, pos2, vec2,
};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[derive(Debug, Clone)]
enum ShortCodeState {
    Idle,
    Loading,
    Ready(ShortCode),
    Unavailable,
}

#[derive(Debug, Clone, Default)]
pub struct GuiLaunchOptions {
    pub initial_join_code: Option<String>,
    pub initial_helper_name: Option<String>,
    pub auto_host: bool,
    pub synthetic: bool,
    pub network_mode: NetworkMode,
    pub initial_ai_mode: AiMode,
    pub initial_theme: ThemeMode,
}

enum AppMode {
    Home,
    Host(HostHandle),
    Viewer {
        handle: ViewerHandle,
        _bridge: Option<AiBridgeServer>,
    },
}

pub struct ShowScreenApp {
    rt: Arc<tokio::runtime::Runtime>,
    opts: GuiLaunchOptions,
    theme_mode: ThemeMode,
    mode: AppMode,
    join_code_input: String,
    helper_name_input: String,
    host_label_input: String,
    copied_until: Option<Instant>,
    short_code: Arc<Mutex<ShortCodeState>>,
    status_toast: Option<(String, Instant)>,
    error_banner: Option<String>,
    show_about_modal: bool,
    last_esc_press: Option<Instant>,
    remote_tex: Option<TextureHandle>,
    last_frame_us: u64,
    last_pointer_sent: Instant,
}

impl ShowScreenApp {
    pub fn new(
        cc: &eframe::CreationContext<'_>,
        rt: Arc<tokio::runtime::Runtime>,
        opts: GuiLaunchOptions,
    ) -> Self {
        theme::install_fonts(&cc.egui_ctx);
        theme::apply_mode(&cc.egui_ctx, opts.initial_theme);
        let default_name = std::env::var("USER")
            .or_else(|_| std::env::var("USERNAME"))
            .unwrap_or_else(|_| "Helper".to_string());

        let mut app = Self {
            rt,
            theme_mode: opts.initial_theme,
            join_code_input: opts.initial_join_code.clone().unwrap_or_default(),
            helper_name_input: opts.initial_helper_name.clone().unwrap_or(default_name),
            host_label_input: default_host_label(),
            opts: opts.clone(),
            mode: AppMode::Home,
            copied_until: None,
            short_code: Arc::new(Mutex::new(ShortCodeState::Idle)),
            status_toast: None,
            error_banner: None,
            show_about_modal: false,
            last_esc_press: None,
            remote_tex: None,
            last_frame_us: 0,
            last_pointer_sent: Instant::now() - Duration::from_secs(1),
        };

        if opts.auto_host {
            app.start_hosting();
        } else if opts.initial_join_code.is_some() {
            app.start_viewing();
        }
        app
    }

    fn palette(&self) -> Palette {
        theme::palette(self.theme_mode)
    }

    fn toggle_theme(&mut self, ctx: &egui::Context) {
        self.theme_mode = self.theme_mode.toggle();
        theme::apply_mode(ctx, self.theme_mode);
    }

    fn set_toast(&mut self, msg: impl Into<String>) {
        self.status_toast = Some((msg.into(), Instant::now() + Duration::from_secs(3)));
    }

    fn start_hosting(&mut self) {
        self.error_banner = None;
        let capture: Box<dyn ScreenCapture> = if self.opts.synthetic {
            Box::new(SyntheticCapture::new(1280, 720))
        } else {
            match SystemCapture::new(0) {
                Ok(c) => Box::new(c),
                Err(e) => {
                    self.error_banner = Some(format!("Screen capture unavailable: {e:#}"));
                    return;
                }
            }
        };
        let input: Box<dyn InputInjector> = if self.opts.synthetic {
            Box::new(RecordingInput::default())
        } else {
            match SystemInput::new() {
                Ok(i) => Box::new(i),
                Err(e) => {
                    self.set_toast(format!("View-only fallback: {e}"));
                    Box::new(RecordingInput::default())
                }
            }
        };
        let cfg = HostConfig {
            host_label: self.host_label_input.clone(),
            network_mode: self.opts.network_mode.clone(),
            ..Default::default()
        };
        let ui_tree = Arc::new(SystemUiTree);
        match self.rt.block_on(start_host(cfg, capture, input, ui_tree)) {
            Ok(handle) => {
                let invite = handle.snapshot().invite_code;
                self.mode = AppMode::Host(handle);
                self.request_short_code(invite);
            }
            Err(e) => {
                self.error_banner = Some(format!("Could not start sharing: {e:#}"));
            }
        }
    }

    fn request_short_code(&mut self, invite: String) {
        if matches!(self.opts.network_mode, NetworkMode::LanOnly) {
            if let Ok(mut g) = self.short_code.lock() {
                *g = ShortCodeState::Unavailable;
            }
            return;
        }
        let Some(base) = code_base_url() else {
            if let Ok(mut g) = self.short_code.lock() {
                *g = ShortCodeState::Unavailable;
            }
            return;
        };
        if let Ok(mut g) = self.short_code.lock() {
            if let ShortCodeState::Ready(old) = g.clone() {
                self.rt.spawn(async move {
                    revoke_short_code(&old).await;
                });
            }
            *g = ShortCodeState::Loading;
        }
        let state = self.short_code.clone();
        self.rt.spawn(async move {
            let next = match register_short_code(&base, &invite).await {
                Ok(sc) => ShortCodeState::Ready(sc),
                Err(_) => ShortCodeState::Unavailable,
            };
            if let Ok(mut g) = state.lock() {
                *g = next;
            }
        });
    }

    fn start_viewing(&mut self) {
        self.error_banner = None;
        let raw_code = self.join_code_input.trim().to_string();
        let resolved = match self
            .rt
            .block_on(resolve_join_input(&raw_code, &self.opts.network_mode))
        {
            Ok(inv) => inv,
            Err(e) => {
                self.error_banner = Some(format!("{e}"));
                return;
            }
        };
        let cfg = ViewerConfig {
            invite_code: resolved,
            helper_name: self.helper_name_input.clone(),
            network_mode: self.opts.network_mode.clone(),
            initial_ai_mode: self.opts.initial_ai_mode,
            prefer_lossless: false,
        };
        match self.rt.block_on(connect_viewer(cfg)) {
            Ok(handle) => {
                let bridge = self.rt.block_on(start_bridge(handle.clone())).ok();
                self.mode = AppMode::Viewer {
                    handle,
                    _bridge: bridge,
                };
            }
            Err(e) => {
                self.error_banner = Some(format!("Could not connect: {e:#}"));
            }
        }
    }

    fn return_home(&mut self) {
        if let Ok(mut g) = self.short_code.lock() {
            if let ShortCodeState::Ready(sc) = g.clone() {
                self.rt.spawn(async move {
                    revoke_short_code(&sc).await;
                });
            }
            *g = ShortCodeState::Idle;
        }
        match &self.mode {
            AppMode::Host(h) => h.shutdown(),
            AppMode::Viewer { handle, .. } => handle.disconnect(),
            AppMode::Home => {}
        }
        self.mode = AppMode::Home;
        self.remote_tex = None;
        self.last_frame_us = 0;
        self.copied_until = None;
    }

    fn render_top_bar(
        &mut self,
        ui: &mut egui::Ui,
        title: &str,
        right: impl FnOnce(&mut Self, &mut egui::Ui),
    ) {
        let p = self.palette();
        let bar = Frame::new()
            .fill(p.bg_chrome)
            .inner_margin(Margin::symmetric(18, 10))
            .show(ui, |ui| {
                ui.set_min_height(32.0);
                ui.horizontal(|ui| {
                    let (mark_rect, _) = ui.allocate_exact_size(vec2(24.0, 24.0), Sense::hover());
                    draw_logo_mark(ui.painter(), p, mark_rect.center(), 24.0);
                    ui.add_space(4.0);
                    ui.label(
                        RichText::new(title)
                            .font(font_semibold(14.5))
                            .color(p.ink_primary),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        right(self, ui);
                    });
                });
            });
        let r = bar.response.rect;
        ui.painter().line_segment(
            [pos2(r.left(), r.bottom()), pos2(r.right(), r.bottom())],
            Stroke::new(1.0, p.hairline),
        );
    }

    fn render_home(&mut self, ui: &mut egui::Ui) {
        let p = self.palette();
        self.render_top_bar(ui, "ShowScreen", |this, ui| {
            let ctx = ui.ctx().clone();
            if theme_toggle_button(ui, this.theme_mode).clicked() {
                this.toggle_theme(&ctx);
            }
            ui.add_space(4.0);
            status_pill(ui, p, p.live_dot, "P2P · Encrypted");
            ui.add_space(4.0);
            if machined_button(
                ui,
                p,
                &this.helper_name_input.clone(),
                ButtonTier::Ghost,
                vec2(0.0, 28.0),
                12.0,
            )
            .on_hover_text("Name shown when connecting to someone")
            .clicked()
            {
                this.show_about_modal = true;
            }
        });

        let avail = ui.available_rect_before_wrap();
        let content_h = 390.0;
        let top_pad = ((avail.height() - content_h) * 0.42).max(28.0);

        ui.vertical_centered(|ui| {
            ui.add_space(top_pad);
            ui.label(
                RichText::new("Instant remote support")
                    .font(font_semibold(28.0))
                    .color(p.ink_primary),
            );
            ui.add_space(6.0);
            ui.label(
                RichText::new("Peer-to-peer screen sharing with built-in AI debugging.")
                    .font(font_regular(14.0))
                    .color(p.ink_secondary),
            );
            ui.add_space(28.0);

            if let Some(err) = self.error_banner.clone() {
                ui.set_max_width(760.0);
                Frame::new()
                    .fill(p.danger_tint)
                    .stroke(Stroke::new(1.0, p.danger_dot))
                    .corner_radius(CornerRadius::same(10))
                    .inner_margin(Margin::symmetric(14, 10))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new(&err)
                                    .font(font_semibold(12.5))
                                    .color(p.danger_text),
                            );
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if machined_button(
                                    ui,
                                    p,
                                    "Dismiss",
                                    ButtonTier::Ghost,
                                    vec2(0.0, 24.0),
                                    11.5,
                                )
                                .clicked()
                                {
                                    self.error_banner = None;
                                }
                            });
                        });
                    });
                ui.add_space(16.0);
            }

            let row_w = ui.available_width().min(760.0);
            ui.allocate_ui(vec2(row_w, 268.0), |ui| {
                ui.spacing_mut().item_spacing.x = 18.0;
                ui.columns(2, |cols| {
                    // Card 1: Share my screen
                    machined_card(&mut cols[0], p, 262.0, 24, |ui| {
                        ui.with_layout(Layout::top_down(Align::LEFT), |ui| {
                            draw_icon_tile(ui, p, p.indigo_text, IconKind::ShareScreen);
                            ui.add_space(14.0);
                            ui.label(
                                RichText::new("Share my screen")
                                    .font(font_semibold(18.0))
                                    .color(p.ink_primary),
                            );
                            ui.add_space(5.0);
                            ui.label(
                                RichText::new("Create a one-time code. You approve every step.")
                                    .font(font_regular(13.0))
                                    .color(p.ink_secondary),
                            );
                            ui.add_space(66.0);
                            if machined_button(
                                ui,
                                p,
                                "Start sharing",
                                ButtonTier::Primary,
                                vec2(ui.available_width(), 42.0),
                                13.5,
                            )
                            .clicked()
                            {
                                self.start_hosting();
                            }
                            ui.add_space(12.0);
                            ui.label(
                                RichText::new("No account · Ends when you close this window")
                                    .font(font_regular(11.5))
                                    .color(p.ink_muted),
                            );
                        });
                    });

                    // Card 2: Help someone
                    machined_card(&mut cols[1], p, 262.0, 24, |ui| {
                        ui.with_layout(Layout::top_down(Align::LEFT), |ui| {
                            draw_icon_tile(ui, p, p.live_dot, IconKind::HelpAi);
                            ui.add_space(14.0);
                            ui.label(
                                RichText::new("Help someone")
                                    .font(font_semibold(18.0))
                                    .color(p.ink_primary),
                            );
                            ui.add_space(5.0);
                            ui.label(
                                RichText::new("Enter their 6-digit code to view or debug with AI.")
                                    .font(font_regular(13.0))
                                    .color(p.ink_secondary),
                            );
                            ui.add_space(10.0);
                            let resp = recessed_input(
                                ui,
                                p,
                                &mut self.join_code_input,
                                "482 917  or  SHOW-...",
                                38.0,
                                true,
                            );
                            let enter =
                                resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                            ui.add_space(10.0);
                            let has_code = !self.join_code_input.trim().is_empty();
                            let clicked = machined_button(
                                ui,
                                p,
                                "Connect",
                                if has_code {
                                    ButtonTier::Primary
                                } else {
                                    ButtonTier::Secondary
                                },
                                vec2(ui.available_width(), 42.0),
                                13.5,
                            )
                            .clicked();
                            if clicked || enter {
                                self.start_viewing();
                            }
                            ui.add_space(12.0);
                            ui.label(
                                RichText::new("MCP & CLI bridge ready for Claude, Codex, Glyphae")
                                    .font(font_regular(11.5))
                                    .color(p.ink_muted),
                            );
                        });
                    });
                });
            });
        });
    }

    fn render_host(&mut self, ui: &mut egui::Ui, handle: HostHandle) {
        let p = self.palette();
        let snap = handle.snapshot();

        if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
            let now = Instant::now();
            if let Some(prev) = self.last_esc_press
                && now.duration_since(prev) < Duration::from_millis(600)
            {
                handle.panic_stop();
                self.set_toast("Emergency stop: View only & AI paused");
                self.last_esc_press = None;
            } else {
                self.last_esc_press = Some(now);
            }
        }

        let (dot_col, pill_label) = match &snap.phase {
            HostPhase::Connected(_) => (
                p.live_dot,
                if snap.path_info.label.is_empty() {
                    "Connected".to_string()
                } else {
                    snap.path_info.label.clone()
                },
            ),
            HostPhase::PendingApproval(_) => (p.warn_dot, "Approval needed".to_string()),
            _ => (p.indigo_text, "Waiting for helper".to_string()),
        };

        self.render_top_bar(ui, "Sharing my screen", |this, ui| {
            let ctx = ui.ctx().clone();
            if theme_toggle_button(ui, this.theme_mode).clicked() {
                this.toggle_theme(&ctx);
            }
            ui.add_space(6.0);
            if machined_button(
                ui,
                p,
                "Stop sharing",
                ButtonTier::Danger,
                vec2(114.0, 30.0),
                12.5,
            )
            .clicked()
            {
                this.return_home();
            }
            ui.add_space(6.0);
            status_pill(ui, p, dot_col, &pill_label);
        });

        let avail = ui.available_rect_before_wrap();
        match snap.phase {
            HostPhase::Starting | HostPhase::WaitingForHelper => {
                let sc_state = self
                    .short_code
                    .lock()
                    .map(|g| g.clone())
                    .unwrap_or(ShortCodeState::Idle);
                let top_pad = ((avail.height() - 320.0) * 0.40).max(28.0);
                ui.vertical_centered(|ui| {
                    ui.add_space(top_pad);
                    ui.set_max_width(560.0);
                    machined_card(ui, p, 276.0, 28, |ui| {
                        ui.with_layout(Layout::top_down(Align::LEFT), |ui| {
                            let just_copied = self
                                .copied_until
                                .is_some_and(|until| Instant::now() < until);

                            match sc_state {
                                ShortCodeState::Ready(sc) if !sc.is_expired() => {
                                    ui.label(
                                        RichText::new("Read this code over the phone")
                                            .font(font_semibold(20.0))
                                            .color(p.ink_primary),
                                    );
                                    ui.add_space(6.0);
                                    ui.label(
                                        RichText::new(
                                            "Nothing is shared until you click Allow on their connection request.",
                                        )
                                        .font(font_regular(13.0))
                                        .color(p.ink_secondary),
                                    );
                                    ui.add_space(22.0);

                                    // 6 machined digit tiles grouped 3 + 3
                                    ui.horizontal(|ui| {
                                        let tile_w = 54.0;
                                        let tile_h = 64.0;
                                        let gap = 8.0;
                                        let mid_gap = 18.0;
                                        let total_w = 6.0 * tile_w + 4.0 * gap + mid_gap;
                                        let lead = ((ui.available_width() - total_w) * 0.5).max(0.0);
                                        ui.add_space(lead);
                                        ui.spacing_mut().item_spacing.x = 0.0;
                                        for (idx, ch) in sc.code.chars().take(6).enumerate() {
                                            if idx == 3 {
                                                ui.add_space(mid_gap);
                                            } else if idx > 0 {
                                                ui.add_space(gap);
                                            }
                                            let (rect, _) = ui.allocate_exact_size(
                                                vec2(tile_w, tile_h),
                                                Sense::hover(),
                                            );
                                            let cr = CornerRadius::same(10);
                                            ui.painter().rect_filled(rect, cr, p.bg_well);
                                            ui.painter().rect_stroke(
                                                rect,
                                                cr,
                                                Stroke::new(1.0, p.rim),
                                                StrokeKind::Inside,
                                            );
                                            paint_top_catchlight(
                                                ui.painter(),
                                                rect,
                                                10.0,
                                                p.rim_top,
                                            );
                                            ui.painter().text(
                                                rect.center(),
                                                Align2::CENTER_CENTER,
                                                ch.to_string(),
                                                font_mono(28.0),
                                                p.ink_primary,
                                            );
                                        }
                                    });

                                    ui.add_space(12.0);
                                    let rem = sc.remaining_secs();
                                    let mins = rem / 60;
                                    let secs = rem % 60;
                                    ui.horizontal(|ui| {
                                        ui.label(
                                            RichText::new(format!(
                                                "Valid for {mins}:{secs:02} · Single use · P2P encrypted"
                                            ))
                                            .font(font_regular(11.5))
                                            .color(p.ink_muted),
                                        );
                                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                            if machined_button(
                                                ui,
                                                p,
                                                "New code",
                                                ButtonTier::Ghost,
                                                vec2(0.0, 24.0),
                                                11.5,
                                            )
                                            .clicked()
                                            {
                                                self.request_short_code(snap.invite_code.clone());
                                            }
                                        });
                                    });

                                    ui.add_space(14.0);
                                    let (btn_label, tier) = if just_copied {
                                        ("Copied to clipboard", ButtonTier::Live)
                                    } else {
                                        ("Copy 6-digit code", ButtonTier::Primary)
                                    };
                                    if machined_button(
                                        ui,
                                        p,
                                        btn_label,
                                        tier,
                                        vec2(ui.available_width(), 42.0),
                                        13.5,
                                    )
                                    .clicked()
                                    {
                                        ui.ctx().copy_text(sc.formatted.clone());
                                        self.copied_until =
                                            Some(Instant::now() + Duration::from_secs(2));
                                    }
                                    ui.add_space(12.0);
                                    ui.horizontal(|ui| {
                                        ui.label(
                                            RichText::new(
                                                "Press Esc twice anytime to revoke control.",
                                            )
                                            .font(font_regular(11.5))
                                            .color(p.ink_muted),
                                        );
                                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                            if machined_button(
                                                ui,
                                                p,
                                                "Copy offline invite",
                                                ButtonTier::Ghost,
                                                vec2(0.0, 24.0),
                                                11.5,
                                            )
                                            .clicked()
                                            {
                                                ui.ctx().copy_text(snap.invite_code.clone());
                                                self.set_toast("Offline SHOW-... invite copied");
                                            }
                                        });
                                    });
                                }
                                ShortCodeState::Loading => {
                                    ui.label(
                                        RichText::new("Creating your 6-digit code...")
                                            .font(font_semibold(20.0))
                                            .color(p.ink_primary),
                                    );
                                    ui.add_space(6.0);
                                    ui.label(
                                        RichText::new(
                                            "Nothing is shared until you click Allow on their connection request.",
                                        )
                                        .font(font_regular(13.0))
                                        .color(p.ink_secondary),
                                    );
                                    ui.add_space(22.0);
                                    Frame::new()
                                        .fill(p.bg_well)
                                        .stroke(Stroke::new(1.0, p.hairline))
                                        .corner_radius(CornerRadius::same(9))
                                        .inner_margin(Margin::symmetric(14, 20))
                                        .show(ui, |ui| {
                                            ui.set_min_width(ui.available_width());
                                            ui.centered_and_justified(|ui| {
                                                ui.label(
                                                    RichText::new("• • •   • • •")
                                                        .font(font_mono(24.0))
                                                        .color(p.ink_muted),
                                                );
                                            });
                                        });
                                    ui.add_space(16.0);
                                    if machined_button(
                                        ui,
                                        p,
                                        "Copy offline invite now",
                                        ButtonTier::Secondary,
                                        vec2(ui.available_width(), 42.0),
                                        13.5,
                                    )
                                    .clicked()
                                    {
                                        ui.ctx().copy_text(snap.invite_code.clone());
                                        self.copied_until =
                                            Some(Instant::now() + Duration::from_secs(2));
                                    }
                                }
                                _ => {
                                    let expired = matches!(sc_state, ShortCodeState::Ready(_));
                                    ui.label(
                                        RichText::new(if expired {
                                            "6-digit code expired"
                                        } else {
                                            "Send this one-time invite"
                                        })
                                        .font(font_semibold(20.0))
                                        .color(p.ink_primary),
                                    );
                                    ui.add_space(6.0);
                                    ui.label(
                                        RichText::new(
                                            "Nothing is shared until you confirm the 4-character check code.",
                                        )
                                        .font(font_regular(13.0))
                                        .color(p.ink_secondary),
                                    );
                                    ui.add_space(20.0);

                                    Frame::new()
                                        .fill(p.bg_well)
                                        .stroke(Stroke::new(1.0, p.hairline))
                                        .corner_radius(CornerRadius::same(9))
                                        .inner_margin(Margin::symmetric(14, 13))
                                        .show(ui, |ui| {
                                            ui.set_min_width(ui.available_width());
                                            let preview = if snap.invite_code.len() > 54 {
                                                format!(
                                                    "{}  ...  {}",
                                                    &snap.invite_code[..28],
                                                    &snap.invite_code[snap.invite_code.len() - 16..]
                                                )
                                            } else {
                                                snap.invite_code.clone()
                                            };
                                            ui.label(
                                                RichText::new(preview)
                                                    .font(font_mono(13.5))
                                                    .color(p.ink_primary),
                                            );
                                        });
                                    ui.add_space(16.0);

                                    let (btn_label, tier) = if just_copied {
                                        ("Copied to clipboard", ButtonTier::Live)
                                    } else {
                                        ("Copy session invite", ButtonTier::Primary)
                                    };
                                    if machined_button(
                                        ui,
                                        p,
                                        btn_label,
                                        tier,
                                        vec2(ui.available_width(), 42.0),
                                        13.5,
                                    )
                                    .clicked()
                                    {
                                        ui.ctx().copy_text(snap.invite_code.clone());
                                        self.copied_until =
                                            Some(Instant::now() + Duration::from_secs(2));
                                    }
                                    ui.add_space(12.0);
                                    ui.horizontal(|ui| {
                                        ui.label(
                                            RichText::new(
                                                "Press Esc twice anytime to revoke control.",
                                            )
                                            .font(font_regular(11.5))
                                            .color(p.ink_muted),
                                        );
                                        if !matches!(self.opts.network_mode, NetworkMode::LanOnly) {
                                            ui.with_layout(
                                                Layout::right_to_left(Align::Center),
                                                |ui| {
                                                    if machined_button(
                                                        ui,
                                                        p,
                                                        "Get 6-digit code",
                                                        ButtonTier::Ghost,
                                                        vec2(0.0, 24.0),
                                                        11.5,
                                                    )
                                                    .clicked()
                                                    {
                                                        self.request_short_code(
                                                            snap.invite_code.clone(),
                                                        );
                                                    }
                                                },
                                            );
                                        }
                                    });
                                }
                            }
                        });
                    });
                });
            }
            HostPhase::PendingApproval(req) => {
                let top_pad = ((avail.height() - 320.0) * 0.4).max(32.0);
                ui.vertical_centered(|ui| {
                    ui.add_space(top_pad);
                    ui.set_max_width(540.0);
                    machined_card(ui, p, 260.0, 28, |ui| {
                        ui.vertical_centered(|ui| {
                            ui.label(
                                RichText::new(format!("{} wants to connect", req.helper_name))
                                    .font(font_semibold(21.0))
                                    .color(p.ink_primary),
                            );
                            ui.add_space(6.0);
                            ui.label(
                                RichText::new("Confirm these 4 characters match on their screen:")
                                    .font(font_regular(13.0))
                                    .color(p.ink_secondary),
                            );
                            ui.add_space(20.0);

                            ui.horizontal(|ui| {
                                let total_w = 4.0 * 54.0 + 3.0 * 10.0;
                                let lead = ((ui.available_width() - total_w) * 0.5).max(0.0);
                                ui.add_space(lead);
                                ui.spacing_mut().item_spacing.x = 10.0;
                                for ch in req.sas_code.chars() {
                                    let (rect, _) =
                                        ui.allocate_exact_size(vec2(54.0, 60.0), Sense::hover());
                                    let painter = ui.painter();
                                    painter.rect_filled(rect, CornerRadius::same(10), p.bg_well);
                                    painter.rect_stroke(
                                        rect,
                                        CornerRadius::same(10),
                                        Stroke::new(1.0, p.warn_dot),
                                        StrokeKind::Inside,
                                    );
                                    painter.text(
                                        rect.center(),
                                        Align2::CENTER_CENTER,
                                        ch.to_string(),
                                        font_mono(26.0),
                                        p.warn_text,
                                    );
                                }
                            });

                            ui.add_space(24.0);
                            ui.horizontal(|ui| {
                                let row_w = 178.0 + 150.0 + 96.0 + 20.0;
                                let lead = ((ui.available_width() - row_w) * 0.5).max(0.0);
                                ui.add_space(lead);
                                ui.spacing_mut().item_spacing.x = 10.0;
                                if machined_button(
                                    ui,
                                    p,
                                    "Allow view only",
                                    ButtonTier::Primary,
                                    vec2(178.0, 40.0),
                                    13.0,
                                )
                                .clicked()
                                {
                                    handle
                                        .send(HostCommand::ApproveJoin(PermissionLevel::ViewOnly));
                                }
                                if machined_button(
                                    ui,
                                    p,
                                    "Allow control",
                                    ButtonTier::Live,
                                    vec2(150.0, 40.0),
                                    13.0,
                                )
                                .clicked()
                                {
                                    handle.send(HostCommand::ApproveJoin(PermissionLevel::Control));
                                }
                                if machined_button(
                                    ui,
                                    p,
                                    "Decline",
                                    ButtonTier::Secondary,
                                    vec2(96.0, 40.0),
                                    13.0,
                                )
                                .clicked()
                                {
                                    handle.send(HostCommand::DeclineJoin(
                                        "Declined by host".to_string(),
                                    ));
                                }
                            });
                        });
                    });
                });
            }
            HostPhase::Connected(peer) => {
                ui.vertical_centered(|ui| {
                    ui.add_space(22.0);
                    ui.set_max_width(720.0);

                    if let Some(prompt) = &snap.pending_prompt {
                        Frame::new()
                            .fill(p.indigo_tint)
                            .stroke(Stroke::new(1.0, p.indigo))
                            .corner_radius(CornerRadius::same(12))
                            .inner_margin(Margin::symmetric(18, 14))
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    ui.vertical(|ui| {
                                        ui.label(
                                            RichText::new(format!(
                                                "{} needs your hand",
                                                prompt.actor.display_name()
                                            ))
                                            .font(font_semibold(12.0))
                                            .color(p.indigo_text),
                                        );
                                        ui.label(
                                            RichText::new(&prompt.message)
                                                .font(font_semibold(14.5))
                                                .color(p.ink_primary),
                                        );
                                    });
                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                        if machined_button(
                                            ui,
                                            p,
                                            "Done",
                                            ButtonTier::Live,
                                            vec2(84.0, 32.0),
                                            12.5,
                                        )
                                        .clicked()
                                        {
                                            handle.send(HostCommand::ReplyPrompt {
                                                id: prompt.id,
                                                done: true,
                                                note: None,
                                            });
                                        }
                                        if machined_button(
                                            ui,
                                            p,
                                            "Skip",
                                            ButtonTier::Ghost,
                                            vec2(64.0, 32.0),
                                            12.5,
                                        )
                                        .clicked()
                                        {
                                            handle.send(HostCommand::ReplyPrompt {
                                                id: prompt.id,
                                                done: false,
                                                note: None,
                                            });
                                        }
                                    });
                                });
                            });
                        ui.add_space(14.0);
                    }

                    machined_card(ui, p, 150.0, 22, |ui| {
                        ui.with_layout(Layout::top_down(Align::LEFT), |ui| {
                            ui.horizontal(|ui| {
                                ui.label(
                                    RichText::new(format!("Connected to {}", peer.helper_name))
                                        .font(font_semibold(16.0))
                                        .color(p.ink_primary),
                                );
                                ui.label(
                                    RichText::new(format!("· {}", peer.sas_code))
                                        .font(font_mono(12.5))
                                        .color(p.ink_muted),
                                );
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    if machined_button(
                                        ui,
                                        p,
                                        "Disconnect",
                                        ButtonTier::Secondary,
                                        vec2(0.0, 28.0),
                                        12.0,
                                    )
                                    .clicked()
                                    {
                                        handle.send(HostCommand::DisconnectPeer);
                                    }
                                });
                            });
                            ui.add_space(16.0);
                            ui.horizontal(|ui| {
                                if let Some(new_perm) = segmented_track(
                                    ui,
                                    p,
                                    &[
                                        (PermissionLevel::ViewOnly, "View only"),
                                        (PermissionLevel::Guide, "Guide"),
                                        (PermissionLevel::Control, "Full control"),
                                    ],
                                    snap.permission,
                                    34.0,
                                    12.5,
                                ) {
                                    handle.send(HostCommand::SetPermission(new_perm));
                                }

                                ui.add_space(10.0);
                                let priv_tier = if snap.privacy_paused {
                                    ButtonTier::Amber
                                } else {
                                    ButtonTier::Secondary
                                };
                                if machined_button(
                                    ui,
                                    p,
                                    if snap.privacy_paused {
                                        "Resume screen"
                                    } else {
                                        "Pause screen"
                                    },
                                    priv_tier,
                                    vec2(0.0, 34.0),
                                    12.5,
                                )
                                .clicked()
                                {
                                    handle
                                        .send(HostCommand::SetPrivacyPaused(!snap.privacy_paused));
                                }

                                let ai_tier = if snap.ai_paused {
                                    ButtonTier::Danger
                                } else {
                                    ButtonTier::Secondary
                                };
                                if machined_button(
                                    ui,
                                    p,
                                    if snap.ai_paused {
                                        "Resume AI"
                                    } else {
                                        "Pause AI"
                                    },
                                    ai_tier,
                                    vec2(0.0, 34.0),
                                    12.5,
                                )
                                .clicked()
                                {
                                    handle.send(HostCommand::SetAiPaused(!snap.ai_paused));
                                }
                            });
                            ui.add_space(10.0);
                            ui.label(
                                RichText::new("Press Esc twice anytime to drop back to View only.")
                                    .font(font_regular(11.5))
                                    .color(p.ink_muted),
                            );
                        });
                    });

                    ui.add_space(14.0);
                    machined_card(ui, p, 180.0, 20, |ui| {
                        ui.with_layout(Layout::top_down(Align::LEFT), |ui| {
                            ui.label(
                                RichText::new("Activity")
                                    .font(font_semibold(13.5))
                                    .color(p.ink_secondary),
                            );
                            ui.add_space(8.0);
                            if snap.audit.is_empty() {
                                ui.label(
                                    RichText::new("No actions yet.")
                                        .font(font_regular(12.5))
                                        .color(p.ink_muted),
                                );
                            } else {
                                egui::ScrollArea::vertical()
                                    .max_height(175.0)
                                    .show(ui, |ui| {
                                        for entry in snap.audit.iter().rev().take(25) {
                                            ui.horizontal(|ui| {
                                                let dot = if entry.blocked {
                                                    p.danger_dot
                                                } else if entry.actor.is_ai() {
                                                    p.indigo
                                                } else {
                                                    p.ink_secondary
                                                };
                                                status_pill(
                                                    ui,
                                                    p,
                                                    dot,
                                                    &entry.actor.display_name(),
                                                );
                                                ui.label(
                                                    RichText::new(&entry.summary)
                                                        .font(font_regular(12.5))
                                                        .color(if entry.blocked {
                                                            p.danger_text
                                                        } else {
                                                            p.ink_primary
                                                        }),
                                                );
                                            });
                                            ui.add_space(4.0);
                                        }
                                    });
                            }
                        });
                    });
                });
            }
            HostPhase::Error(err) => {
                ui.vertical_centered(|ui| {
                    ui.add_space(80.0);
                    ui.set_max_width(480.0);
                    machined_card(ui, p, 140.0, 24, |ui| {
                        ui.label(
                            RichText::new(&err)
                                .font(font_semibold(13.5))
                                .color(p.danger_text),
                        );
                        ui.add_space(16.0);
                        if machined_button(
                            ui,
                            p,
                            "Back to home",
                            ButtonTier::Secondary,
                            vec2(140.0, 34.0),
                            12.5,
                        )
                        .clicked()
                        {
                            self.return_home();
                        }
                    });
                });
            }
            HostPhase::Stopped => {
                self.return_home();
            }
        }
    }

    fn render_viewer(&mut self, ui: &mut egui::Ui, handle: ViewerHandle) {
        let p = self.palette();
        let snap = handle.snapshot();

        if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
            if let Some(first) = snap.pending_approvals.first() {
                handle.reject_ai_action(first.id);
                self.set_toast("Rejected AI action");
            } else if snap.ai_mode == AiMode::Autonomous {
                handle.emergency_freeze_ai();
                self.set_toast("AI frozen (Copilot mode)");
            }
        }
        if !snap.pending_approvals.is_empty() && ui.input(|i| i.key_pressed(egui::Key::Space)) {
            handle.approve_ai_action(snap.pending_approvals[0].id);
        }

        let bar = Frame::new()
            .fill(p.bg_chrome)
            .inner_margin(Margin::symmetric(14, 8))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    let (mark_rect, _) = ui.allocate_exact_size(vec2(20.0, 20.0), Sense::hover());
                    draw_logo_mark(ui.painter(), p, mark_rect.center(), 20.0);
                    ui.label(
                        RichText::new(if snap.host_label.is_empty() {
                            "Remote session"
                        } else {
                            &snap.host_label
                        })
                        .font(font_semibold(13.0))
                        .color(p.ink_primary),
                    );
                    if !snap.path_info.label.is_empty() {
                        status_pill(
                            ui,
                            p,
                            if snap.path_info.is_direct {
                                p.live_dot
                            } else {
                                p.indigo
                            },
                            &snap.path_info.label,
                        );
                    }
                    Frame::new()
                        .fill(p.bg_well)
                        .stroke(Stroke::new(1.0, p.hairline))
                        .corner_radius(CornerRadius::same(16))
                        .inner_margin(Margin::symmetric(9, 4))
                        .show(ui, |ui| {
                            ui.label(
                                RichText::new(snap.permission.label())
                                    .font(font_semibold(11.5))
                                    .color(p.ink_secondary),
                            );
                        });
                    if snap.ai_paused_by_host {
                        status_pill(ui, p, p.danger_dot, "AI paused");
                    }

                    ui.add_space(6.0);
                    if let Some(new_mode) = segmented_track(
                        ui,
                        p,
                        &[
                            (AiMode::Off, "Off"),
                            (AiMode::Copilot, "Copilot"),
                            (AiMode::Supervised, "Supervised"),
                            (AiMode::Autonomous, "Auto"),
                        ],
                        snap.ai_mode,
                        30.0,
                        11.5,
                    ) {
                        handle.set_ai_mode(new_mode);
                    }

                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let ctx = ui.ctx().clone();
                        if theme_toggle_button(ui, self.theme_mode).clicked() {
                            self.toggle_theme(&ctx);
                        }
                        if machined_button(
                            ui,
                            p,
                            "Leave",
                            ButtonTier::Danger,
                            vec2(0.0, 28.0),
                            12.0,
                        )
                        .clicked()
                        {
                            self.return_home();
                        }
                        if machined_button(
                            ui,
                            p,
                            "MCP",
                            ButtonTier::Secondary,
                            vec2(0.0, 28.0),
                            12.0,
                        )
                        .on_hover_text("Copy MCP config for Claude Code, Codex, or Glyphae")
                        .clicked()
                        {
                            ui.ctx().copy_text(mcp_config_snippet());
                            self.set_toast("Copied MCP server config");
                        }
                        if matches!(snap.ai_mode, AiMode::Autonomous | AiMode::Supervised)
                            && machined_button(
                                ui,
                                p,
                                "Freeze AI",
                                ButtonTier::Amber,
                                vec2(0.0, 28.0),
                                12.0,
                            )
                            .clicked()
                        {
                            handle.emergency_freeze_ai();
                            self.set_toast("AI frozen");
                        }
                    });
                });
            });
        let br = bar.response.rect;
        ui.painter().line_segment(
            [pos2(br.left(), br.bottom()), pos2(br.right(), br.bottom())],
            Stroke::new(1.0, p.hairline),
        );

        match snap.phase {
            ViewerPhase::Connecting => {
                ui.centered_and_justified(|ui| {
                    ui.label(
                        RichText::new("Connecting peer-to-peer...")
                            .font(font_regular(16.0))
                            .color(p.ink_secondary),
                    );
                });
            }
            ViewerPhase::AwaitingApproval {
                sas_code,
                host_label,
            } => {
                ui.vertical_centered(|ui| {
                    ui.add_space(90.0);
                    ui.set_max_width(480.0);
                    machined_card(ui, p, 190.0, 28, |ui| {
                        ui.vertical_centered(|ui| {
                            ui.label(
                                RichText::new(format!("Waiting for {host_label}"))
                                    .font(font_semibold(19.0))
                                    .color(p.ink_primary),
                            );
                            ui.add_space(6.0);
                            ui.label(
                                RichText::new("Confirm this check code matches on their screen:")
                                    .font(font_regular(13.0))
                                    .color(p.ink_secondary),
                            );
                            ui.add_space(18.0);
                            ui.horizontal(|ui| {
                                let total_w = 4.0 * 52.0 + 3.0 * 10.0;
                                let lead = ((ui.available_width() - total_w) * 0.5).max(0.0);
                                ui.add_space(lead);
                                ui.spacing_mut().item_spacing.x = 10.0;
                                for ch in sas_code.chars() {
                                    let (rect, _) =
                                        ui.allocate_exact_size(vec2(52.0, 58.0), Sense::hover());
                                    let painter = ui.painter();
                                    painter.rect_filled(rect, CornerRadius::same(10), p.bg_well);
                                    painter.rect_stroke(
                                        rect,
                                        CornerRadius::same(10),
                                        Stroke::new(1.0, p.indigo),
                                        StrokeKind::Inside,
                                    );
                                    painter.text(
                                        rect.center(),
                                        Align2::CENTER_CENTER,
                                        ch.to_string(),
                                        font_mono(25.0),
                                        p.indigo_text,
                                    );
                                }
                            });
                        });
                    });
                });
            }
            ViewerPhase::Rejected(reason) | ViewerPhase::Disconnected(reason) => {
                ui.vertical_centered(|ui| {
                    ui.add_space(90.0);
                    ui.set_max_width(440.0);
                    machined_card(ui, p, 150.0, 26, |ui| {
                        ui.vertical_centered(|ui| {
                            ui.label(
                                RichText::new("Session ended")
                                    .font(font_semibold(18.0))
                                    .color(p.ink_primary),
                            );
                            ui.add_space(8.0);
                            ui.label(
                                RichText::new(reason)
                                    .font(font_regular(13.0))
                                    .color(p.ink_secondary),
                            );
                            ui.add_space(18.0);
                            if machined_button(
                                ui,
                                p,
                                "Back to home",
                                ButtonTier::Secondary,
                                vec2(150.0, 36.0),
                                13.0,
                            )
                            .clicked()
                            {
                                self.return_home();
                            }
                        });
                    });
                });
            }
            ViewerPhase::Connected => {
                if let Some(frame) = handle.latest_frame()
                    && frame.captured_us != self.last_frame_us
                {
                    let img = ColorImage::from_rgba_unmultiplied(
                        [frame.width as usize, frame.height as usize],
                        &frame.rgba,
                    );
                    match &mut self.remote_tex {
                        Some(tex) => tex.set(img, TextureOptions::LINEAR),
                        None => {
                            self.remote_tex = Some(ui.ctx().load_texture(
                                "remote_screen",
                                img,
                                TextureOptions::LINEAR,
                            ));
                        }
                    }
                    self.last_frame_us = frame.captured_us;
                }

                let avail = ui.available_rect_before_wrap();
                ui.painter().rect_filled(avail, 0.0, p.bg_canvas);

                if let Some(tex) = &self.remote_tex {
                    let tex_size = tex.resolution_vec2();
                    let pad = 6.0;
                    let inner = avail.shrink(pad);
                    let scale = (inner.width() / tex_size.x.max(1.0))
                        .min(inner.height() / tex_size.y.max(1.0));
                    let draw_size = tex_size * scale;
                    let draw_rect = Rect::from_center_size(inner.center(), draw_size);

                    ui.painter().image(
                        tex.id(),
                        draw_rect,
                        Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)),
                        Color32::WHITE,
                    );
                    ui.painter().rect_stroke(
                        draw_rect,
                        CornerRadius::same(2),
                        Stroke::new(1.0, p.hairline),
                        StrokeKind::Outside,
                    );

                    let resp = ui.interact(
                        draw_rect,
                        ui.scope_id().with("remote_canvas"),
                        Sense::click_and_drag(),
                    );
                    if snap.permission.allows_input() && snap.pending_approvals.is_empty() {
                        let human = Actor::Human {
                            name: self.helper_name_input.clone(),
                        };
                        if let Some(pos) = resp.hover_pos() {
                            let nx = ((pos.x - draw_rect.left()) / draw_rect.width()) as f64;
                            let ny = ((pos.y - draw_rect.top()) / draw_rect.height()) as f64;
                            if self.last_pointer_sent.elapsed() >= Duration::from_millis(16) {
                                handle.send_control(ControlMessage::PointerMove {
                                    x: nx.clamp(0.0, 1.0),
                                    y: ny.clamp(0.0, 1.0),
                                    actor: human.clone(),
                                });
                                self.last_pointer_sent = Instant::now();
                            }
                            ui.input(|inp| {
                                for ev in &inp.events {
                                    match ev {
                                        egui::Event::PointerButton {
                                            button, pressed, ..
                                        } => {
                                            let b = match button {
                                                egui::PointerButton::Primary => MouseBtn::Left,
                                                egui::PointerButton::Secondary => MouseBtn::Right,
                                                egui::PointerButton::Middle => MouseBtn::Middle,
                                                _ => continue,
                                            };
                                            handle.send_control(ControlMessage::MouseButton {
                                                button: b,
                                                down: *pressed,
                                                x: Some(nx.clamp(0.0, 1.0)),
                                                y: Some(ny.clamp(0.0, 1.0)),
                                                actor: human.clone(),
                                            });
                                        }
                                        egui::Event::MouseWheel { delta, .. } => {
                                            handle.send_control(ControlMessage::Scroll {
                                                dx: delta.x / 40.0,
                                                dy: delta.y / 40.0,
                                                x: Some(nx.clamp(0.0, 1.0)),
                                                y: Some(ny.clamp(0.0, 1.0)),
                                                actor: human.clone(),
                                            });
                                        }
                                        egui::Event::Text(text) if !text.is_empty() => {
                                            handle.send_control(ControlMessage::TypeText {
                                                text: text.clone(),
                                                actor: human.clone(),
                                            });
                                        }
                                        egui::Event::Key { key, pressed, .. } => {
                                            if let Some(tok) = egui_key_to_token(*key) {
                                                handle.send_control(ControlMessage::Key {
                                                    key: tok,
                                                    down: *pressed,
                                                    actor: human.clone(),
                                                });
                                            }
                                        }
                                        _ => {}
                                    }
                                }
                            });
                        }
                    }

                    // Always-high-contrast Obsidian floating pills over any remote screen content
                    let overlay_bg = Color32::from_rgb(0x0E, 0x10, 0x15);
                    let overlay_ink = Color32::from_rgb(0xF4, 0xF5, 0xF7);
                    let overlay_rim = Color32::from_rgba_unmultiplied(0xFF, 0xFF, 0xFF, 0x24);
                    let painter = ui.painter();

                    for item in &snap.annotations {
                        let a = &item.annotation;
                        let r = Rect::from_min_size(
                            pos2(
                                draw_rect.left() + (a.x as f32) * draw_rect.width(),
                                draw_rect.top() + (a.y as f32) * draw_rect.height(),
                            ),
                            vec2(
                                (a.w as f32) * draw_rect.width(),
                                (a.h as f32) * draw_rect.height(),
                            ),
                        );
                        painter.rect_filled(
                            r,
                            CornerRadius::same(7),
                            Color32::from_rgba_unmultiplied(0x63, 0x66, 0xF1, 0x16),
                        );
                        painter.rect_stroke(
                            r,
                            CornerRadius::same(7),
                            Stroke::new(1.75, p.indigo),
                            StrokeKind::Outside,
                        );
                        let text = format!("{}  ·  {}", a.actor.display_name(), a.label);
                        let galley = painter.layout_no_wrap(text, font_semibold(11.5), overlay_ink);
                        let pill_w = galley.size().x + 26.0;
                        let pill_h = 22.0;
                        let badge_pos = pos2(
                            r.left(),
                            (r.top() - pill_h - 6.0).max(draw_rect.top() + 4.0),
                        );
                        let bg = Rect::from_min_size(badge_pos, vec2(pill_w, pill_h));
                        painter.rect_filled(
                            bg.translate(vec2(0.0, 2.0)),
                            CornerRadius::same(6),
                            Color32::from_rgba_unmultiplied(0x00, 0x00, 0x00, 0x70),
                        );
                        painter.rect_filled(bg, CornerRadius::same(6), overlay_bg);
                        painter.rect_stroke(
                            bg,
                            CornerRadius::same(6),
                            Stroke::new(1.0, overlay_rim),
                            StrokeKind::Inside,
                        );
                        painter.circle_filled(
                            pos2(bg.left() + 10.0, bg.center().y),
                            3.0,
                            Color32::from_rgb(0xA5, 0xB4, 0xFC),
                        );
                        painter.galley(
                            pos2(bg.left() + 18.0, bg.center().y - galley.size().y * 0.5),
                            galley,
                            overlay_ink,
                        );
                    }

                    if let Some(cur) = &snap.ai_cursor {
                        let pt = pos2(
                            draw_rect.left() + (cur.x as f32) * draw_rect.width(),
                            draw_rect.top() + (cur.y as f32) * draw_rect.height(),
                        );
                        painter.circle_filled(
                            pt + vec2(0.0, 1.5),
                            8.5,
                            Color32::from_rgba_unmultiplied(0x00, 0x00, 0x00, 0x60),
                        );
                        painter.circle_filled(pt, 7.0, Color32::WHITE);
                        painter.circle_filled(pt, 4.8, p.indigo);

                        let galley = painter.layout_no_wrap(
                            cur.agent.clone(),
                            font_semibold(11.0),
                            overlay_ink,
                        );
                        let tag_rect = Rect::from_min_size(
                            pt + vec2(12.0, -10.0),
                            vec2(galley.size().x + 22.0, 20.0),
                        );
                        painter.rect_filled(
                            tag_rect.translate(vec2(0.0, 2.0)),
                            CornerRadius::same(6),
                            Color32::from_rgba_unmultiplied(0x00, 0x00, 0x00, 0x70),
                        );
                        painter.rect_filled(tag_rect, CornerRadius::same(6), overlay_bg);
                        painter.rect_stroke(
                            tag_rect,
                            CornerRadius::same(6),
                            Stroke::new(1.0, overlay_rim),
                            StrokeKind::Inside,
                        );
                        painter.circle_filled(
                            pos2(tag_rect.left() + 9.0, tag_rect.center().y),
                            2.8,
                            Color32::from_rgb(0x34, 0xD3, 0x99),
                        );
                        painter.galley(
                            pos2(
                                tag_rect.left() + 16.0,
                                tag_rect.center().y - galley.size().y * 0.5,
                            ),
                            galley,
                            overlay_ink,
                        );
                    }

                    if let Some(pending) = snap.pending_approvals.first() {
                        if let Some((tx, ty)) = pending.target_norm {
                            let pt = pos2(
                                draw_rect.left() + (tx as f32) * draw_rect.width(),
                                draw_rect.top() + (ty as f32) * draw_rect.height(),
                            );
                            painter.circle_stroke(pt, 16.0, Stroke::new(2.5, p.warn_dot));
                            painter.circle_filled(pt, 3.5, p.warn_dot);
                        }
                        egui::Area::new(egui::Id::unique("supervised_ai_card"))
                            .anchor(Align2::CENTER_BOTTOM, vec2(0.0, -24.0))
                            .show(ui.ctx(), |ui| {
                                let res = Frame::new()
                                    .fill(p.bg_card_elevated)
                                    .stroke(Stroke::new(1.0, p.warn_dot))
                                    .corner_radius(CornerRadius::same(12))
                                    .inner_margin(Margin::symmetric(16, 12))
                                    .show(ui, |ui| {
                                        ui.horizontal(|ui| {
                                            status_pill(ui, p, p.warn_dot, &pending.agent);
                                            ui.label(
                                                RichText::new(&pending.summary)
                                                    .font(font_semibold(13.0))
                                                    .color(p.ink_primary),
                                            );
                                            ui.add_space(10.0);
                                            if machined_button(
                                                ui,
                                                p,
                                                "Approve (Space)",
                                                ButtonTier::Live,
                                                vec2(0.0, 30.0),
                                                12.0,
                                            )
                                            .clicked()
                                            {
                                                handle.approve_ai_action(pending.id);
                                            }
                                            if machined_button(
                                                ui,
                                                p,
                                                "Reject (Esc)",
                                                ButtonTier::Secondary,
                                                vec2(0.0, 30.0),
                                                12.0,
                                            )
                                            .clicked()
                                            {
                                                handle.reject_ai_action(pending.id);
                                            }
                                        });
                                    });
                                paint_top_catchlight(
                                    ui.painter(),
                                    res.response.rect,
                                    10.0,
                                    p.rim_top,
                                );
                            });
                    }
                } else {
                    ui.centered_and_justified(|ui| {
                        ui.label(
                            RichText::new("Waiting for first frame...")
                                .font(font_regular(15.0))
                                .color(p.ink_muted),
                        );
                    });
                }
            }
        }
    }

    fn render_overlays(&mut self, ctx: &egui::Context) {
        let p = self.palette();
        if matches!(self.mode, AppMode::Home) {
            egui::Area::new(egui::Id::unique("mcp_corner"))
                .anchor(Align2::LEFT_BOTTOM, vec2(14.0, -10.0))
                .show(ctx, |ui| {
                    if ui
                        .add(
                            egui::Button::new(
                                RichText::new("AI / MCP setup")
                                    .font(font_regular(11.5))
                                    .color(p.ink_muted),
                            )
                            .frame(false),
                        )
                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                        .clicked()
                    {
                        self.show_about_modal = true;
                    }
                });
        }

        let in_viewer = matches!(self.mode, AppMode::Viewer { .. });
        egui::Area::new(egui::Id::unique("version_corner"))
            .anchor(Align2::RIGHT_BOTTOM, vec2(-12.0, -9.0))
            .show(ctx, |ui| {
                let label = format!("ShowScreen {}", crate::version());
                let badge = if in_viewer {
                    Frame::new()
                        .fill(if p.dark {
                            Color32::from_rgba_unmultiplied(0x0E, 0x10, 0x15, 0xDC)
                        } else {
                            Color32::from_rgba_unmultiplied(0xFF, 0xFF, 0xFF, 0xE6)
                        })
                        .stroke(Stroke::new(1.0, p.hairline))
                        .corner_radius(CornerRadius::same(6))
                        .inner_margin(Margin::symmetric(8, 3))
                } else {
                    Frame::NONE
                };
                badge.show(ui, |ui| {
                    if ui
                        .add(
                            egui::Button::new(RichText::new(label).font(font_mono(11.0)).color(
                                if in_viewer {
                                    p.ink_secondary
                                } else {
                                    p.ink_muted
                                },
                            ))
                            .frame(false),
                        )
                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                        .on_hover_text("Settings & AI MCP setup")
                        .clicked()
                    {
                        self.show_about_modal = !self.show_about_modal;
                    }
                });
            });

        if let Some((msg, until)) = &self.status_toast {
            if Instant::now() < *until {
                egui::Area::new(egui::Id::unique("status_toast"))
                    .anchor(Align2::CENTER_BOTTOM, vec2(0.0, -16.0))
                    .show(ctx, |ui| {
                        Frame::new()
                            .fill(p.bg_card_elevated)
                            .stroke(Stroke::new(1.0, p.rim))
                            .corner_radius(CornerRadius::same(8))
                            .inner_margin(Margin::symmetric(14, 7))
                            .show(ui, |ui| {
                                ui.label(
                                    RichText::new(msg)
                                        .font(font_semibold(12.0))
                                        .color(p.ink_primary),
                                );
                            });
                    });
            } else {
                self.status_toast = None;
            }
        }

        if self.show_about_modal {
            let mut open = self.show_about_modal;
            egui::Window::new(format!("ShowScreen {}", crate::version()))
                .open(&mut open)
                .collapsible(false)
                .resizable(false)
                .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
                .show(ctx, |ui| {
                    ui.set_max_width(450.0);
                    ui.label(
                        RichText::new("Your display name")
                            .font(font_semibold(12.0))
                            .color(p.ink_secondary),
                    );
                    ui.add_space(4.0);
                    let _ = recessed_input(ui, p, &mut self.helper_name_input, "Alex", 34.0, false);
                    ui.add_space(12.0);
                    ui.label(
                        RichText::new("Device label when sharing")
                            .font(font_semibold(12.0))
                            .color(p.ink_secondary),
                    );
                    ui.add_space(4.0);
                    let _ = recessed_input(
                        ui,
                        p,
                        &mut self.host_label_input,
                        "My computer",
                        34.0,
                        false,
                    );
                    ui.add_space(14.0);
                    ui.label(
                        RichText::new("Connect Claude Code, Codex, or Glyphae (MCP)")
                            .font(font_semibold(12.0))
                            .color(p.ink_secondary),
                    );
                    ui.add_space(6.0);
                    let mut snippet = mcp_config_snippet();
                    Frame::new()
                        .fill(p.bg_well)
                        .stroke(Stroke::new(1.0, p.hairline))
                        .corner_radius(CornerRadius::same(8))
                        .inner_margin(Margin::same(10))
                        .show(ui, |ui| {
                            ui.add(
                                egui::TextEdit::multiline(&mut snippet)
                                    .frame(Frame::NONE)
                                    .font(font_mono(11.5))
                                    .text_color(p.ink_primary)
                                    .desired_rows(7)
                                    .desired_width(420.0)
                                    .interactive(false),
                            );
                        });
                    ui.add_space(10.0);
                    if machined_button(
                        ui,
                        p,
                        "Copy MCP config",
                        ButtonTier::Primary,
                        vec2(150.0, 34.0),
                        12.5,
                    )
                    .clicked()
                    {
                        ctx.copy_text(mcp_config_snippet());
                        self.set_toast("Copied MCP config");
                    }
                });
            self.show_about_modal = open;
        }
    }
}

impl eframe::App for ShowScreenApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        let p = self.palette();
        if !matches!(self.mode, AppMode::Home) || self.copied_until.is_some() {
            ctx.request_repaint_after(Duration::from_millis(33));
        }

        egui::CentralPanel::default()
            .frame(Frame::new().fill(p.bg_shell))
            .show(ui, |ui| {
                if !matches!(self.mode, AppMode::Viewer { .. }) {
                    let full = ui.max_rect();
                    paint_ambient_backdrop(ui.painter(), full, p);
                }
                match self.mode {
                    AppMode::Home => self.render_home(ui),
                    AppMode::Host(ref h) => {
                        let cloned = h.clone();
                        self.render_host(ui, cloned);
                    }
                    AppMode::Viewer { ref handle, .. } => {
                        let cloned = handle.clone();
                        self.render_viewer(ui, cloned);
                    }
                }
            });

        self.render_overlays(&ctx);
    }
}

fn load_app_icon() -> Option<egui::IconData> {
    let bytes = include_bytes!("../assets/icon-128.png");
    let img = image::load_from_memory_with_format(bytes, image::ImageFormat::Png).ok()?;
    let rgba = img.to_rgba8();
    let (width, height) = rgba.dimensions();
    Some(egui::IconData {
        rgba: rgba.into_raw(),
        width,
        height,
    })
}

pub fn run_gui(rt: Arc<tokio::runtime::Runtime>, opts: GuiLaunchOptions) -> Result<()> {
    let mut viewport = egui::ViewportBuilder::default()
        .with_title("ShowScreen")
        .with_app_id("showscreen")
        .with_inner_size([960.0, 620.0])
        .with_min_inner_size([680.0, 460.0]);
    if let Some(icon) = load_app_icon() {
        viewport = viewport.with_icon(icon);
    }
    let native_options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };
    eframe::run_native(
        "ShowScreen",
        native_options,
        Box::new(move |cc| Ok(Box::new(ShowScreenApp::new(cc, rt, opts)))),
    )
    .map_err(|e| anyhow::anyhow!("GUI error: {e}"))
}

fn egui_key_to_token(k: egui::Key) -> Option<KeyToken> {
    use egui::Key;
    Some(match k {
        Key::Enter => KeyToken::Enter,
        Key::Tab => KeyToken::Tab,
        Key::Escape => KeyToken::Escape,
        Key::Backspace => KeyToken::Backspace,
        Key::Delete => KeyToken::Delete,
        Key::Space => KeyToken::Space,
        Key::ArrowUp => KeyToken::Up,
        Key::ArrowDown => KeyToken::Down,
        Key::ArrowLeft => KeyToken::Left,
        Key::ArrowRight => KeyToken::Right,
        Key::Home => KeyToken::Home,
        Key::End => KeyToken::End,
        Key::PageUp => KeyToken::PageUp,
        Key::PageDown => KeyToken::PageDown,
        Key::F1 => KeyToken::F(1),
        Key::F2 => KeyToken::F(2),
        Key::F3 => KeyToken::F(3),
        Key::F4 => KeyToken::F(4),
        Key::F5 => KeyToken::F(5),
        Key::F6 => KeyToken::F(6),
        Key::F7 => KeyToken::F(7),
        Key::F8 => KeyToken::F(8),
        Key::F9 => KeyToken::F(9),
        Key::F10 => KeyToken::F(10),
        Key::F11 => KeyToken::F(11),
        Key::F12 => KeyToken::F(12),
        _ => return None,
    })
}
