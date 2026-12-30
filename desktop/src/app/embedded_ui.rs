//! Embedded Live TV player session: resolve -> play -> auto re-resolve on drops, plus the
//! full-window video view with auto-hiding controls and volume shortcuts.

use std::time::{Duration, Instant};

use eframe::egui;
use egui::{Color32, Key, ViewportCommand};

use super::MovieBoxApp;
use crate::embedded::{EmbeddedPlayer, PlayerEvent};
use crate::engine::EngineCommand;
use crate::livetv::models::LiveChannel;
use crate::ui::theme;

const MAX_RETRIES: usize = 3;
const RETRY_DELAY: Duration = Duration::from_millis(3500);
/// A stream that played at least this long before dying gets a fresh retry budget.
const HEALTHY_AFTER: Duration = Duration::from_secs(30);
const CONTROLS_HIDE_AFTER: Duration = Duration::from_secs(3);

pub struct EmbedSession {
    pub channel: LiveChannel,
    retries: usize,
    retry_at: Option<Instant>,
    playing_since: Option<Instant>,
    /// Text shown in the middle of the video ("Resolving…", "Reconnecting (2/3)…", errors).
    status: Option<String>,
    failed: bool,
    last_input: Instant,
}

enum Action {
    Stop,
    Pause,
    Mute,
    Volume(i64),
    Fullscreen,
    Retry,
}

impl MovieBoxApp {
    /// True when Live TV should play inside the app instead of launching mpv/VLC.
    pub(super) fn embedded_enabled(&self) -> bool {
        self.embedded.is_some() && self.state.prefs.get_bool("livetv_embedded", true)
    }

    pub(super) fn start_embedded(&mut self, channel: LiveChannel) {
        self.embed_seq += 1;
        if let Some(p) = self.embedded.as_mut() {
            p.stop();
        }
        self.embed = Some(EmbedSession {
            channel: channel.clone(),
            retries: 0,
            retry_at: None,
            playing_since: None,
            status: Some(format!("Resolving {}…", channel.name)),
            failed: false,
            last_input: Instant::now(),
        });
        self.engine.send(EngineCommand::ResolveLiveChannel {
            seq: self.embed_seq,
            channel,
            attempt: 1,
        });
    }

    pub(super) fn stop_embedded(&mut self) {
        self.embed_seq += 1; // invalidates any in-flight resolve
        self.embed = None;
        if let Some(p) = self.embedded.as_mut() {
            p.stop();
        }
    }

    pub(super) fn on_live_stream_resolved(&mut self, seq: u64, url: String) {
        if seq != self.embed_seq || self.embed.is_none() {
            return;
        }
        if let Some(s) = self.embed.as_mut() {
            s.status = Some("Buffering…".to_string());
        }
        if let Some(p) = self.embedded.as_mut() {
            p.load(&url);
        }
    }

    pub(super) fn on_live_stream_failed(&mut self, seq: u64, error: String) {
        if seq != self.embed_seq || self.embed.is_none() {
            return;
        }
        self.schedule_embedded_retry(error);
    }

    fn schedule_embedded_retry(&mut self, reason: String) {
        let Some(s) = self.embed.as_mut() else { return };
        s.playing_since = None;
        if s.retries >= MAX_RETRIES {
            s.failed = true;
            s.retry_at = None;
            let short: String = reason.chars().take(120).collect();
            s.status = Some(format!(
                "Couldn't play {} ({short}). Press R to retry, Esc to go back.",
                s.channel.name
            ));
            return;
        }
        s.retries += 1;
        s.retry_at = Some(Instant::now() + RETRY_DELAY);
        s.status = Some(format!(
            "Stream dropped — reconnecting ({}/{MAX_RETRIES})…",
            s.retries
        ));
    }

    /// Per-frame housekeeping: drain player events and fire due retries.
    pub(super) fn tick_embedded(&mut self, ctx: &egui::Context) {
        if self.embed.is_none() {
            return;
        }
        let events = self
            .embedded
            .as_mut()
            .map(EmbeddedPlayer::poll)
            .unwrap_or_default();
        for ev in events {
            match ev {
                PlayerEvent::Playing => {
                    if let Some(s) = self.embed.as_mut() {
                        s.playing_since = Some(Instant::now());
                        s.status = None;
                    }
                }
                PlayerEvent::Dropped(reason) => {
                    if let Some(s) = self.embed.as_mut() {
                        if s.playing_since
                            .is_some_and(|t| t.elapsed() >= HEALTHY_AFTER)
                        {
                            s.retries = 0;
                        }
                    }
                    self.schedule_embedded_retry(reason.unwrap_or_else(|| "stream ended".into()));
                }
            }
        }

        let due = self
            .embed
            .as_ref()
            .and_then(|s| s.retry_at)
            .is_some_and(|t| Instant::now() >= t);
        if due {
            self.embed_seq += 1;
            let (channel, attempt) = match self.embed.as_mut() {
                Some(s) => {
                    s.retry_at = None;
                    (s.channel.clone(), s.retries + 1)
                }
                None => return,
            };
            self.engine.send(EngineCommand::ResolveLiveChannel {
                seq: self.embed_seq,
                channel,
                attempt,
            });
        } else if self.embed.as_ref().is_some_and(|s| s.retry_at.is_some()) {
            ctx.request_repaint_after(Duration::from_millis(250));
        }
    }

    /// Keyboard handling while the embedded player is on screen.
    pub(super) fn handle_embedded_keys(&mut self, ctx: &egui::Context) {
        let mut actions = Vec::new();
        let mut touched = false;
        ctx.input(|i| {
            let wheel = i.raw_scroll_delta.y;
            touched = i.pointer.delta() != egui::Vec2::ZERO
                || wheel != 0.0
                || i.events
                    .iter()
                    .any(|e| matches!(e, egui::Event::Key { pressed: true, .. }));
            if i.key_pressed(Key::Escape) || i.key_pressed(Key::Backspace) {
                actions.push(Action::Stop);
            }
            if i.key_pressed(Key::Space) || i.key_pressed(Key::K) {
                actions.push(Action::Pause);
            }
            if i.key_pressed(Key::M) {
                actions.push(Action::Mute);
            }
            if i.key_pressed(Key::F) || i.key_pressed(Key::F11) {
                actions.push(Action::Fullscreen);
            }
            if i.key_pressed(Key::R) {
                actions.push(Action::Retry);
            }
            // Volume: Up/Down arrows or the mouse wheel.
            if i.key_pressed(Key::ArrowUp) || wheel > 0.0 {
                actions.push(Action::Volume(5));
            }
            if i.key_pressed(Key::ArrowDown) || wheel < 0.0 {
                actions.push(Action::Volume(-5));
            }
        });
        if touched {
            if let Some(s) = self.embed.as_mut() {
                s.last_input = Instant::now();
            }
        }
        for a in actions {
            self.apply_embedded_action(ctx, a);
        }
    }

    fn apply_embedded_action(&mut self, ctx: &egui::Context, action: Action) {
        match action {
            Action::Stop => self.stop_embedded(),
            Action::Pause => {
                if let Some(p) = self.embedded.as_mut() {
                    p.toggle_pause();
                }
            }
            Action::Mute => {
                if let Some(p) = self.embedded.as_mut() {
                    p.toggle_mute();
                }
            }
            Action::Volume(delta) => {
                if let Some(p) = self.embedded.as_mut() {
                    // Turning the volume up should also unmute.
                    if delta > 0 && p.is_muted() {
                        p.toggle_mute();
                    }
                    p.set_volume(p.volume() + delta);
                }
            }
            Action::Fullscreen => {
                self.state.is_fullscreen = !self.state.is_fullscreen;
                ctx.send_viewport_cmd(ViewportCommand::Fullscreen(self.state.is_fullscreen));
            }
            Action::Retry => {
                if let Some(ch) = self.embed.as_ref().map(|s| s.channel.clone()) {
                    self.start_embedded(ch);
                }
            }
        }
    }

    /// Draws the video plus overlay controls. Call inside the CentralPanel.
    pub(super) fn render_embedded(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx().clone();
        let Some(session) = self.embed.as_ref() else {
            return;
        };
        let Some(player) = self.embedded.as_ref() else {
            return;
        };

        player.paint(ui);

        let rect = ui.max_rect();
        let paused = player.is_paused();
        let muted = player.is_muted();
        let volume = player.volume();
        let buffering = player.is_buffering();
        let height = player.video_height();
        let name = session.channel.name.clone();
        let status = session.status.clone();
        let failed = session.failed;
        let show_controls = failed
            || paused
            || session.last_input.elapsed() < CONTROLS_HIDE_AFTER
            || status.is_some();
        if !show_controls {
            // Keep waking up so the controls can fade back in on mouse movement.
            ctx.request_repaint_after(Duration::from_millis(500));
        }

        // Centered status / spinner.
        let center_text = status
            .clone()
            .or_else(|| buffering.then(|| "Buffering…".to_string()));
        if let Some(text) = center_text {
            egui::Area::new("embed_status".into())
                .order(egui::Order::Foreground)
                .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
                .show(&ctx, |ui| {
                    egui::Frame::NONE
                        .fill(Color32::from_black_alpha(205))
                        .stroke(egui::Stroke::new(1.0_f32, Color32::from_white_alpha(28)))
                        .corner_radius(12.0)
                        .inner_margin(egui::Margin::symmetric(18, 12))
                        .show(ui, |ui| {
                            ui.set_max_width(440.0);
                            ui.horizontal(|ui| {
                                if !failed {
                                    ui.add(egui::Spinner::new());
                                }
                                ui.label(
                                    egui::RichText::new(text)
                                        .size(18.0)
                                        .color(theme::TEXT_WHITE),
                                );
                            });
                        });
                });
        }

        if !show_controls {
            return;
        }

        let mut action: Option<Action> = None;

        // Top bar: channel name + LIVE badge + resolution.
        egui::Area::new("embed_top".into())
            .order(egui::Order::Foreground)
            .fixed_pos(rect.min)
            .show(&ctx, |ui| {
                let (r, _) =
                    ui.allocate_exact_size(egui::vec2(rect.width(), 96.0), egui::Sense::hover());
                scrim(ui.painter(), r, 210, 0);
                let mut child = ui.new_child(
                    egui::UiBuilder::new()
                        .max_rect(r.shrink2(egui::vec2(24.0, 22.0)))
                        .layout(egui::Layout::left_to_right(egui::Align::Center)),
                );
                glass_controls(&mut child);
                if child.button("← Back").clicked() {
                    action = Some(Action::Stop);
                }
                child.add_space(12.0);
                child.label(
                    egui::RichText::new(&name)
                        .font(theme::font_bold(20.0))
                        .color(theme::TEXT_WHITE),
                );
                if height > 0 {
                    child.add_space(10.0);
                    child.label(
                        egui::RichText::new(format!("{height}p"))
                            .size(14.0)
                            .color(theme::TEXT_MUTED),
                    );
                }
                if r.width() > 900.0 {
                    child.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(
                            egui::RichText::new(
                                "↑ ↓ Volume  ·  Space Pause  ·  M Mute  ·  F Fullscreen  ·  Esc Back",
                            )
                            .size(13.0)
                            .color(theme::TEXT_MUTED),
                        );
                    });
                }
            });

        // Bottom bar: one row. Play and volume on the left, LIVE and fullscreen on the right.
        egui::Area::new("embed_bottom".into())
            .order(egui::Order::Foreground)
            .fixed_pos(egui::pos2(rect.min.x, rect.max.y - 96.0))
            .show(&ctx, |ui| {
                let (r, _) =
                    ui.allocate_exact_size(egui::vec2(rect.width(), 96.0), egui::Sense::hover());
                scrim(ui.painter(), r, 0, 225);
                let mut row = ui.new_child(
                    egui::UiBuilder::new()
                        .max_rect(r.shrink2(egui::vec2(24.0, 18.0)))
                        .layout(egui::Layout::left_to_right(egui::Align::Center)),
                );
                glass_controls(&mut row);

                let play = egui::Button::new(
                    egui::RichText::new(if paused { "▶ Play" } else { "⏸ Pause" })
                        .color(theme::ON_PRIMARY),
                )
                .fill(theme::PRIMARY)
                .min_size(egui::vec2(110.0, 40.0));
                if row.add(play).clicked() {
                    action = Some(Action::Pause);
                }
                row.add_space(16.0);
                let mute = egui::Button::new(if muted { "Unmute" } else { "Mute" })
                    .min_size(egui::vec2(88.0, 36.0));
                if row.add(mute).clicked() {
                    action = Some(Action::Mute);
                }
                row.add_space(8.0);
                if let Some(v) = volume_bar(&mut row, if muted { 0 } else { volume }) {
                    action = Some(Action::Volume(v - volume));
                }
                row.add_space(8.0);
                row.label(
                    egui::RichText::new(if muted {
                        "Muted".to_string()
                    } else {
                        format!("{volume}%")
                    })
                    .size(15.0)
                    .color(theme::TEXT_WHITE),
                );

                row.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button("Fullscreen").clicked() {
                        action = Some(Action::Fullscreen);
                    }
                    if failed && ui.button("Retry").clicked() {
                        action = Some(Action::Retry);
                    }
                    ui.add_space(12.0);
                    ui.label(
                        egui::RichText::new("● LIVE")
                            .size(14.0)
                            .color(theme::LIVE_RED),
                    );
                });
            });

        if let Some(a) = action {
            if let Some(s) = self.embed.as_mut() {
                s.last_input = Instant::now();
            }
            self.apply_embedded_action(&ctx, a);
        }
    }
}

/// Volume bar (0-130) with a clearly filled part. Returns the new value on click or drag.
fn volume_bar(ui: &mut egui::Ui, volume: i64) -> Option<i64> {
    let (r, resp) =
        ui.allocate_exact_size(egui::vec2(160.0, 36.0), egui::Sense::click_and_drag());
    let track = egui::Rect::from_center_size(r.center(), egui::vec2(r.width(), 6.0));
    let x = track.left() + track.width() * (volume as f32 / 130.0).clamp(0.0, 1.0);
    let filled = egui::Rect::from_min_max(track.min, egui::pos2(x, track.max.y));
    let painter = ui.painter();
    painter.rect_filled(track, 3.0, Color32::from_white_alpha(60));
    painter.rect_filled(filled, 3.0, theme::PRIMARY);
    painter.circle_filled(egui::pos2(x, track.center().y), 8.0, Color32::WHITE);

    if !(resp.clicked() || resp.dragged()) {
        return None;
    }
    let pos = resp.interact_pointer_pos()?;
    let part = ((pos.x - track.left()) / track.width()).clamp(0.0, 1.0);
    Some((part * 130.0).round() as i64)
}

/// Vertical black fade behind the player controls, so video stays visible.
fn scrim(painter: &egui::Painter, r: egui::Rect, top: u8, bottom: u8) {
    let mut mesh = egui::Mesh::default();
    for (pos, alpha) in [
        (r.left_top(), top),
        (r.right_top(), top),
        (r.right_bottom(), bottom),
        (r.left_bottom(), bottom),
    ] {
        mesh.colored_vertex(pos, Color32::from_black_alpha(alpha));
    }
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(0, 2, 3);
    painter.add(egui::Shape::mesh(mesh));
}

/// Translucent buttons sized for use over video.
fn glass_controls(ui: &mut egui::Ui) {
    let style = ui.style_mut();
    style.spacing.button_padding = egui::vec2(16.0, 9.0);
    style.spacing.interact_size.y = 36.0;
    let w = &mut style.visuals.widgets;
    for (state, alpha) in [(&mut w.inactive, 22), (&mut w.hovered, 48), (&mut w.active, 70)] {
        state.weak_bg_fill = Color32::from_white_alpha(alpha);
        state.bg_fill = Color32::from_white_alpha(alpha);
        state.bg_stroke = egui::Stroke::NONE;
        state.corner_radius = theme::corner_radius(theme::RADIUS_PILL);
    }
}
