use std::time::{Duration, Instant};

use crate::preview::PreviewManager;
use egui::{
    Align2, Color32, CornerRadius, FontId, Pos2, Rect, Sense, Shape, Stroke, StrokeKind, Vec2,
};

// Warm Liquid-Glass palette (properly premultiplied: r,g,b <= a)
const ACCENT_AMBER: Color32 = Color32::from_rgb(244, 166, 92);
const ACCENT_GLOW: Color32 = Color32::from_rgba_premultiplied(40, 25, 12, 42);
const THUMB_CREAM: Color32 = Color32::from_rgb(255, 240, 218);
const GLASS_FILL: Color32 = Color32::from_rgba_premultiplied(10, 8, 8, 165);
const GLASS_BORDER: Color32 = Color32::from_rgba_premultiplied(38, 35, 31, 38);
const GLASS_HIGHLIGHT: Color32 = Color32::from_rgba_premultiplied(14, 13, 12, 14);
const ICON_COLOR: Color32 = Color32::from_rgb(235, 228, 220);
const ICON_MUTED: Color32 = Color32::from_rgb(155, 148, 140);

pub struct PlaybackState {
    pub has_file: bool,
    pub current_path: String,
    pub title: String,
    pub paused: bool,
    pub time_pos: f64,
    pub duration: f64,
    pub volume: f64,
    pub muted: bool,
    pub speed: f64,
    pub aspect: f64,
    pub fullscreen: bool,
    pub lock_aspect: bool,
    pub loop_mode: bool,
    pub scale_x: f64,
    pub scale_y: f64,
    pub show_playlist: bool,
    pub show_overflow_menu: bool,
    pub playlist: Vec<String>,
}

#[derive(Clone)]
pub enum OsdKind {
    Volume { volume: f64, muted: bool },
    Timeline { time_pos: f64, duration: f64, delta: Option<f64> },
    Message(String),
}

pub struct OsdToast {
    pub kind: OsdKind,
    pub shown_at: Instant,
    pub duration: Duration,
}

impl OsdToast {
    pub fn new(kind: OsdKind) -> Self {
        Self {
            kind,
            shown_at: Instant::now(),
            duration: Duration::from_millis(1500),
        }
    }

    pub fn alpha(&self) -> f32 {
        let elapsed = self.shown_at.elapsed().as_secs_f32();
        let total = self.duration.as_secs_f32();
        if elapsed >= total {
            0.0
        } else if elapsed > total - 0.35 {
            ((total - elapsed) / 0.35).clamp(0.0, 1.0)
        } else {
            1.0
        }
    }
}

#[derive(Default)]
pub struct UiActions {
    pub toggle_pause: bool,
    pub seek_to: Option<(f64, bool)>,
    pub set_volume: Option<f64>,
    pub toggle_mute: bool,
    pub set_speed: Option<f64>,
    pub toggle_aspect_lock: bool,
    pub toggle_loop: bool,
    pub toggle_playlist: bool,
    pub toggle_overflow_menu: bool,
    pub play_index: Option<usize>,
    pub toggle_fullscreen: bool,
    pub open_file_dialog: bool,
    pub minimize_window: bool,
    pub close_window: bool,
    pub pointer_over_controls: bool,
}

pub fn format_time(secs: f64) -> String {
    let total = secs.max(0.0).floor() as u64;
    let h = total / 3600;
    let m = (total % 3600) / 60;
    let s = total % 60;
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m:02}:{s:02}")
    }
}

pub fn draw_hud(
    ctx: &egui::Context,
    state: &PlaybackState,
    preview: &mut PreviewManager,
    show_controls: bool,
    show_close: bool,
    osd: Option<&OsdToast>,
    is_scrubbing: &mut bool,
) -> UiActions {
    let mut actions = UiActions::default();
    let screen = ctx.screen_rect();

    // Empty state when no file is loaded
    if !state.has_file {
        egui::CentralPanel::default()
            .frame(egui::Frame::NONE.fill(Color32::from_rgb(13, 12, 12)))
            .show(ctx, |ui| {
                ui.vertical_centered(|ui| {
                    ui.add_space(ui.available_height() * 0.38);
                    ui.label(
                        egui::RichText::new("MPC-RS")
                            .size(30.0)
                            .strong()
                            .color(Color32::from_rgb(245, 236, 224)),
                    );
                    ui.add_space(8.0);
                    ui.label(
                        egui::RichText::new("Arrastra un video aquí o presiona O para abrir")
                            .size(13.5)
                            .color(ICON_MUTED),
                    );
                    ui.add_space(18.0);
                    if ui
                        .add(
                            egui::Button::new(
                                egui::RichText::new("  Abrir video...  ")
                                    .size(14.5)
                                    .color(THUMB_CREAM),
                            )
                            .fill(Color32::from_rgba_unmultiplied(244, 166, 92, 42))
                            .stroke(Stroke::new(1.0, ACCENT_AMBER))
                            .corner_radius(CornerRadius::same(18)),
                        )
                        .clicked()
                    {
                        actions.open_file_dialog = true;
                    }
                });
            });
    }

    // --- HOVER-ONLY TOP-RIGHT MINIMIZE & CLOSE BUTTONS (icon-only, circle fades in/out on hover) ---
    if show_close {
        let btn_size = 24.0;
        let gap = 8.0;
        let margin = 10.0;
        let total_w = btn_size * 2.0 + gap;
        let group_rect = Rect::from_min_size(
            Pos2::new(screen.right() - total_w - margin, screen.top() + margin),
            Vec2::new(total_w, btn_size),
        );
        if let Some(pos) = ctx.input(|i| i.pointer.hover_pos()) {
            if group_rect.expand(8.0).contains(pos) {
                actions.pointer_over_controls = true;
            }
        }
        egui::Area::new(egui::Id::new("pip_window_btns"))
            .order(egui::Order::Foreground)
            .fixed_pos(group_rect.min)
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = gap;

                    // Minimize button (-): icon-only, smooth circle fade-in/out on hover
                    let (min_rect, min_resp) =
                        ui.allocate_exact_size(Vec2::splat(btn_size), Sense::click());
                    let min_t = ctx.animate_bool_with_time(
                        ui.id().with("min_hover_anim"),
                        min_resp.hovered(),
                        0.16,
                    );
                    let p = ui.painter();
                    if min_t > 0.01 {
                        p.circle_filled(
                            min_rect.center(),
                            btn_size * 0.5,
                            Color32::from_rgba_unmultiplied(20, 17, 16, (160.0 * min_t) as u8),
                        );
                        p.circle_stroke(
                            min_rect.center(),
                            btn_size * 0.5,
                            Stroke::new(
                                0.8,
                                Color32::from_rgba_unmultiplied(255, 232, 208, (65.0 * min_t) as u8),
                            ),
                        );
                    }
                    let mc = min_rect.center();
                    let min_alpha = (165.0 + 85.0 * min_t) as u8;
                    p.line_segment(
                        [Pos2::new(mc.x - 4.2, mc.y + 0.5), Pos2::new(mc.x + 4.2, mc.y + 0.5)],
                        Stroke::new(
                            1.4,
                            Color32::from_rgba_unmultiplied(245, 238, 232, min_alpha),
                        ),
                    );
                    if min_resp.clicked() {
                        actions.minimize_window = true;
                    }

                    // Close button (x): icon-only, smooth red glass circle fade-in/out on hover
                    let (cls_rect, cls_resp) =
                        ui.allocate_exact_size(Vec2::splat(btn_size), Sense::click());
                    let cls_t = ctx.animate_bool_with_time(
                        ui.id().with("cls_hover_anim"),
                        cls_resp.hovered(),
                        0.16,
                    );
                    let p = ui.painter();
                    if cls_t > 0.01 {
                        p.circle_filled(
                            cls_rect.center(),
                            btn_size * 0.5,
                            Color32::from_rgba_unmultiplied(205, 62, 58, (185.0 * cls_t) as u8),
                        );
                        p.circle_stroke(
                            cls_rect.center(),
                            btn_size * 0.5,
                            Stroke::new(
                                0.8,
                                Color32::from_rgba_unmultiplied(255, 220, 215, (70.0 * cls_t) as u8),
                            ),
                        );
                    }
                    let cc = cls_rect.center();
                    let r = 4.0;
                    let cls_alpha = (165.0 + 90.0 * cls_t) as u8;
                    let stroke = Stroke::new(
                        1.4,
                        Color32::from_rgba_unmultiplied(248, 240, 236, cls_alpha),
                    );
                    p.line_segment(
                        [Pos2::new(cc.x - r, cc.y - r), Pos2::new(cc.x + r, cc.y + r)],
                        stroke,
                    );
                    p.line_segment(
                        [Pos2::new(cc.x + r, cc.y - r), Pos2::new(cc.x - r, cc.y + r)],
                        stroke,
                    );
                    if cls_resp.clicked() {
                        actions.close_window = true;
                    }
                });
            });
    }

    // --- VISUAL OSD (Volume / Timeline / Scale toast) ---
    if let Some(toast) = osd {
        let alpha = toast.alpha();
        if alpha > 0.01 {
            draw_osd_pill(ctx, screen, &toast.kind, alpha);
        }
    }

    // --- LIQUID GLASS FLOATING PLAYLIST PANEL (Key L) ---
    if state.show_playlist {
        let panel_w = (screen.width() * 0.32).clamp(220.0, 320.0);
        let top_y = 46.0;
        let bottom_y = screen.bottom() - 104.0;
        let panel_h = (bottom_y - top_y).max(120.0);
        let panel_rect = Rect::from_min_size(
            Pos2::new(screen.right() - panel_w - 14.0, top_y),
            Vec2::new(panel_w, panel_h),
        );
        if let Some(pos) = ctx.input(|i| i.pointer.hover_pos()) {
            if panel_rect.expand(6.0).contains(pos) {
                actions.pointer_over_controls = true;
            }
        }
        egui::Area::new(egui::Id::new("liquid_glass_playlist"))
            .order(egui::Order::Foreground)
            .fixed_pos(panel_rect.min)
            .show(ctx, |ui| {
                let frame = egui::Frame::NONE
                    .fill(Color32::from_rgba_unmultiplied(15, 13, 12, 218))
                    .stroke(Stroke::new(1.0, GLASS_BORDER))
                    .corner_radius(CornerRadius::same(14))
                    .inner_margin(egui::Margin::symmetric(12, 10));
                frame.show(ui, |ui| {
                    ui.set_width(panel_w - 24.0);
                    ui.set_height(panel_h - 20.0);
                    ui.horizontal(|ui| {
                        ui.label(
                            egui::RichText::new(format!("Lista ({})", state.playlist.len()))
                                .size(13.0)
                                .strong()
                                .color(THUMB_CREAM),
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui
                                .add(
                                    egui::Button::new(
                                        egui::RichText::new("✕").size(11.5).color(ICON_MUTED),
                                    )
                                    .frame(false),
                                )
                                .clicked()
                            {
                                actions.toggle_playlist = true;
                            }
                        });
                    });
                    ui.add_space(6.0);
                    egui::ScrollArea::vertical()
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            if state.playlist.is_empty() {
                                ui.label(
                                    egui::RichText::new("Sin videos en la lista")
                                        .size(12.0)
                                        .color(ICON_MUTED),
                                );
                            }
                            for (idx, path) in state.playlist.iter().enumerate() {
                                let name = std::path::Path::new(path)
                                    .file_name()
                                    .and_then(|n| n.to_str())
                                    .unwrap_or(path);
                                let is_cur = path == &state.current_path;
                                let text_col = if is_cur { ACCENT_AMBER } else { ICON_COLOR };
                                let btn = egui::Button::new(
                                    egui::RichText::new(name).size(12.0).color(text_col),
                                )
                                .fill(if is_cur {
                                    Color32::from_rgba_unmultiplied(244, 166, 92, 28)
                                } else {
                                    Color32::TRANSPARENT
                                })
                                .corner_radius(CornerRadius::same(7))
                                .min_size(Vec2::new(ui.available_width(), 26.0))
                                .truncate();
                                if ui.add(btn).clicked() {
                                    actions.play_index = Some(idx);
                                }
                            }
                        });
                });
            });
    }

    if !state.has_file || (!show_controls && !*is_scrubbing) {
        return actions;
    }

    // --- 2-TIER LIQUID GLASS FLOATING BOTTOM BAR ---
    // Top tier: full-width seek timeline
    // Bottom tier: Play/Pause, time, loop/next on left; volume, aspect, speed, open, list, fullscreen on right
    let bar_h = 74.0;
    let margin_x = (screen.width() * 0.035).clamp(10.0, 42.0);
    let margin_bottom = 14.0;
    let bar_w = (screen.width() - margin_x * 2.0).max(180.0);
    let bar_rect = Rect::from_min_size(
        Pos2::new((screen.width() - bar_w) * 0.5, screen.bottom() - bar_h - margin_bottom),
        Vec2::new(bar_w, bar_h),
    );

    if let Some(pos) = ctx.input(|i| i.pointer.hover_pos()) {
        if bar_rect.expand(12.0).contains(pos) {
            actions.pointer_over_controls = true;
        }
    }

    egui::Area::new(egui::Id::new("liquid_glass_bar"))
        .order(egui::Order::Middle)
        .fixed_pos(bar_rect.min)
        .show(ctx, |ui| {
            let (full_rect, _) = ui.allocate_exact_size(bar_rect.size(), Sense::hover());
            let painter = ui.painter();
            let radius = CornerRadius::same(18);

            // Liquid glass layers: translucent body + subtle top specular sheen + delicate rim
            painter.rect_filled(full_rect, radius, GLASS_FILL);
            let sheen_rect = Rect::from_min_max(
                Pos2::new(full_rect.left() + 14.0, full_rect.top() + 1.0),
                Pos2::new(full_rect.right() - 14.0, full_rect.top() + bar_h * 0.36),
            );
            painter.rect_filled(
                sheen_rect,
                CornerRadius {
                    nw: 16,
                    ne: 16,
                    sw: 4,
                    se: 4,
                },
                GLASS_HIGHLIGHT,
            );
            painter.rect_stroke(
                full_rect,
                radius,
                Stroke::new(1.0, GLASS_BORDER),
                StrokeKind::Inside,
            );

            let inner = full_rect.shrink2(Vec2::new(14.0, 0.0));

            // === TIER 1 (TOP): FULL-WIDTH SEEK TIMELINE ===
            let timeline_cy = full_rect.top() + 18.0;
            let seek_rect = Rect::from_min_max(
                Pos2::new(inner.left(), timeline_cy - 10.0),
                Pos2::new(inner.right(), timeline_cy + 10.0),
            );
            let seek_resp = ui.interact(
                seek_rect,
                ui.id().with("seek_bar"),
                Sense::click_and_drag(),
            );
            let duration = state.duration.max(0.001);
            let progress = (state.time_pos / duration).clamp(0.0, 1.0) as f32;
            let seek_hovered = seek_resp.hovered() || seek_resp.dragged();

            let track_h = if seek_hovered { 4.8 } else { 3.4 };
            let track_rect = Rect::from_center_size(
                seek_rect.center(),
                Vec2::new(seek_rect.width(), track_h),
            );
            let fill_rect = Rect::from_min_max(
                track_rect.min,
                Pos2::new(
                    track_rect.left() + track_rect.width() * progress,
                    track_rect.bottom(),
                ),
            );

            painter.rect_filled(
                track_rect,
                CornerRadius::same(2),
                Color32::from_rgba_unmultiplied(255, 238, 220, 42),
            );
            painter.rect_filled(fill_rect, CornerRadius::same(2), ACCENT_AMBER);

            let mut hover_frac: Option<f32> = None;
            if let Some(pointer) = seek_resp.hover_pos().or(seek_resp.interact_pointer_pos()) {
                let frac = ((pointer.x - track_rect.left()) / track_rect.width()).clamp(0.0, 1.0);
                if seek_hovered {
                    hover_frac = Some(frac);
                }
                if seek_resp.drag_started() {
                    *is_scrubbing = true;
                }
                if seek_resp.dragged() {
                    actions.seek_to = Some((frac as f64 * duration, false));
                } else if seek_resp.clicked() {
                    actions.seek_to = Some((frac as f64 * duration, true));
                }
            }
            if seek_resp.drag_stopped() {
                if let Some(pointer) = seek_resp.interact_pointer_pos() {
                    let frac =
                        ((pointer.x - track_rect.left()) / track_rect.width()).clamp(0.0, 1.0);
                    actions.seek_to = Some((frac as f64 * duration, true));
                }
                *is_scrubbing = false;
            }

            let thumb_pos = Pos2::new(track_rect.left() + track_rect.width() * progress, timeline_cy);
            painter.circle_filled(
                thumb_pos,
                if seek_hovered { 8.5 } else { 6.2 },
                Color32::from_rgba_unmultiplied(244, 166, 92, 65),
            );
            painter.circle_filled(
                thumb_pos,
                if seek_hovered { 5.0 } else { 4.0 },
                THUMB_CREAM,
            );

            if let Some(frac) = hover_frac {
                let hover_time = frac as f64 * duration;
                let hx = track_rect.left() + track_rect.width() * frac;
                draw_preview_popup(
                    ctx,
                    preview,
                    screen,
                    hx,
                    bar_rect.top() - 10.0,
                    hover_time,
                    duration,
                    state.aspect,
                );
            }

            // === TIER 2 (BOTTOM): ALL CONTROLS ===
            let cy = full_rect.bottom() - 24.0;

            // Left: Play/Pause circle
            let play_d = 34.0;
            let play_rect = Rect::from_center_size(
                Pos2::new(inner.left() + play_d * 0.5, cy),
                Vec2::splat(play_d),
            );
            let play_resp = ui.interact(play_rect, ui.id().with("play_btn"), Sense::click());
            let play_fill = if play_resp.hovered() {
                Color32::from_rgba_unmultiplied(244, 166, 92, 64)
            } else {
                ACCENT_GLOW
            };
            painter.circle_filled(play_rect.center(), play_d * 0.5, play_fill);
            painter.circle_stroke(
                play_rect.center(),
                play_d * 0.5,
                Stroke::new(1.0, Color32::from_rgba_unmultiplied(244, 180, 120, 75)),
            );
            draw_play_pause_icon(painter, play_rect.center(), state.paused);
            if play_resp.clicked() {
                actions.toggle_pause = true;
            }

            // Left: Time readout
            let time_str = format!(
                "{} / {}",
                format_time(state.time_pos),
                format_time(state.duration)
            );
            let time_left = play_rect.right() + 12.0;
            let time_galley = painter.layout_no_wrap(
                time_str,
                FontId::monospace(12.2),
                Color32::from_rgb(232, 224, 214),
            );
            let time_w = time_galley.size().x;
            let time_h = time_galley.size().y;
            painter.galley(
                Pos2::new(time_left, cy - time_h * 0.5),
                time_galley,
                Color32::from_rgb(232, 224, 214),
            );

            let compact = inner.width() < 460.0;

            if compact {
                // Compact mode (narrow/vertical videos): show only [...] summary button + Fullscreen on the right
                let fs_rect = Rect::from_center_size(
                    Pos2::new(inner.right() - 12.0, cy),
                    Vec2::splat(24.0),
                );
                let fs_resp = ui
                    .interact(fs_rect, ui.id().with("fs_btn"), Sense::click())
                    .on_hover_text("Pantalla completa (F / Enter)");
                draw_fullscreen_icon(
                    painter,
                    fs_rect.center(),
                    if fs_resp.hovered() { THUMB_CREAM } else { ICON_COLOR },
                );
                if fs_resp.clicked() {
                    actions.toggle_fullscreen = true;
                }

                let more_rect = Rect::from_center_size(
                    Pos2::new(fs_rect.left() - 18.0, cy),
                    Vec2::splat(24.0),
                );
                let more_resp = ui
                    .interact(more_rect, ui.id().with("more_btn"), Sense::click())
                    .on_hover_text("Más controles");
                let dot_col = if state.show_overflow_menu {
                    ACCENT_AMBER
                } else if more_resp.hovered() {
                    THUMB_CREAM
                } else {
                    ICON_COLOR
                };
                let mc = more_rect.center();
                for dx in [-5.0_f32, 0.0, 5.0] {
                    painter.circle_filled(Pos2::new(mc.x + dx, mc.y), 1.8, dot_col);
                }
                if more_resp.clicked() {
                    actions.toggle_overflow_menu = true;
                }
            } else {
                // Full mode: show all controls inline cleanly
                let loop_x = time_left + time_w + 14.0;
                let loop_rect =
                    Rect::from_center_size(Pos2::new(loop_x + 11.0, cy), Vec2::splat(24.0));
                let loop_resp = ui
                    .interact(loop_rect, ui.id().with("loop_btn"), Sense::click())
                    .on_hover_text(if state.loop_mode {
                        "Repetir video actual (clic para pasar al siguiente)"
                    } else {
                        "Siguiente video en lista al terminar (clic para repetir)"
                    });
                let loop_col = if state.loop_mode {
                    ACCENT_AMBER
                } else if loop_resp.hovered() {
                    THUMB_CREAM
                } else {
                    ICON_MUTED
                };
                draw_loop_or_next_icon(painter, loop_rect.center(), state.loop_mode, loop_col);
                if loop_resp.clicked() {
                    actions.toggle_loop = true;
                }

                let right_w =
                    24.0 + 6.0 + 62.0 + 12.0 + 26.0 + 6.0 + 34.0 + 6.0 + 26.0 + 4.0 + 26.0 + 4.0 + 26.0;
                let mut x = (inner.right() - right_w).max(loop_rect.right() + 10.0);

                // Speaker / Mute
                let spk_rect = Rect::from_center_size(Pos2::new(x + 12.0, cy), Vec2::splat(24.0));
                let spk_resp = ui
                    .interact(spk_rect, ui.id().with("mute_btn"), Sense::click())
                    .on_hover_text("Silenciar (M)");
                draw_speaker_icon(
                    painter,
                    spk_rect.center(),
                    state.muted || state.volume <= 0.1,
                    if spk_resp.hovered() { THUMB_CREAM } else { ICON_COLOR },
                );
                if spk_resp.clicked() {
                    actions.toggle_mute = true;
                }
                x += 30.0;

                // Volume slider
                let vol_rect =
                    Rect::from_min_max(Pos2::new(x, cy - 11.0), Pos2::new(x + 62.0, cy + 11.0));
                let vol_resp =
                    ui.interact(vol_rect, ui.id().with("vol_slider"), Sense::click_and_drag());
                let vol_frac = if state.muted {
                    0.0
                } else {
                    (state.volume / 150.0).clamp(0.0, 1.0) as f32
                };
                let vtrack =
                    Rect::from_center_size(vol_rect.center(), Vec2::new(vol_rect.width(), 3.2));
                painter.rect_filled(
                    vtrack,
                    CornerRadius::same(2),
                    Color32::from_rgba_unmultiplied(255, 238, 220, 42),
                );
                painter.rect_filled(
                    Rect::from_min_max(
                        vtrack.min,
                        Pos2::new(vtrack.left() + vtrack.width() * vol_frac, vtrack.bottom()),
                    ),
                    CornerRadius::same(2),
                    ACCENT_AMBER,
                );
                let vthumb = Pos2::new(vtrack.left() + vtrack.width() * vol_frac, cy);
                painter.circle_filled(
                    vthumb,
                    if vol_resp.hovered() || vol_resp.dragged() { 4.6 } else { 3.6 },
                    THUMB_CREAM,
                );
                if vol_resp.clicked() || vol_resp.dragged() {
                    if let Some(p) = vol_resp.interact_pointer_pos() {
                        let f = ((p.x - vtrack.left()) / vtrack.width()).clamp(0.0, 1.0);
                        actions.set_volume = Some((f * 150.0) as f64);
                    }
                }
                x += 74.0;

                // Aspect ratio icon: 2 nested rounded squares (A)
                let ar_rect = Rect::from_center_size(Pos2::new(x + 13.0, cy), Vec2::splat(24.0));
                let ar_resp = ui
                    .interact(ar_rect, ui.id().with("ar_btn"), Sense::click())
                    .on_hover_text(if state.lock_aspect {
                        "Aspect ratio bloqueado (A para libre)"
                    } else {
                        "Resize libre (A para bloquear aspect ratio)"
                    });
                let ar_col = if state.lock_aspect {
                    ACCENT_AMBER
                } else if ar_resp.hovered() {
                    THUMB_CREAM
                } else {
                    ICON_MUTED
                };
                draw_aspect_nested_icon(painter, ar_rect.center(), ar_col);
                if ar_resp.clicked() {
                    actions.toggle_aspect_lock = true;
                }
                x += 32.0;

                // Speed button
                let spd_rect =
                    Rect::from_center_size(Pos2::new(x + 17.0, cy), Vec2::new(34.0, 24.0));
                let spd_resp = ui
                    .interact(spd_rect, ui.id().with("spd_btn"), Sense::click())
                    .on_hover_text("Velocidad de reproducción");
                let mut spd_str = format!("{:.2}", state.speed);
                while spd_str.ends_with('0') {
                    spd_str.pop();
                }
                if spd_str.ends_with('.') {
                    spd_str.pop();
                }
                spd_str.push('x');
                painter.text(
                    spd_rect.center(),
                    Align2::CENTER_CENTER,
                    spd_str,
                    FontId::monospace(11.5),
                    if spd_resp.hovered() { THUMB_CREAM } else { ICON_MUTED },
                );
                if spd_resp.clicked() {
                    let next = match state.speed {
                        s if s < 0.9 => 1.0,
                        s if s < 1.2 => 1.25,
                        s if s < 1.45 => 1.5,
                        s if s < 1.9 => 2.0,
                        _ => 0.5,
                    };
                    actions.set_speed = Some(next);
                }
                x += 40.0;

                // Open file button (O) — discreet
                let open_rect = Rect::from_center_size(Pos2::new(x + 13.0, cy), Vec2::splat(24.0));
                let open_resp = ui
                    .interact(open_rect, ui.id().with("open_btn"), Sense::click())
                    .on_hover_text("Abrir video (O)");
                draw_open_icon(
                    painter,
                    open_rect.center(),
                    if open_resp.hovered() { THUMB_CREAM } else { ICON_MUTED },
                );
                if open_resp.clicked() {
                    actions.open_file_dialog = true;
                }
                x += 30.0;

                // Playlist button (L) — discreet
                let list_rect = Rect::from_center_size(Pos2::new(x + 13.0, cy), Vec2::splat(24.0));
                let list_resp = ui
                    .interact(list_rect, ui.id().with("list_btn"), Sense::click())
                    .on_hover_text("Lista de videos (L)");
                let list_col = if state.show_playlist {
                    ACCENT_AMBER
                } else if list_resp.hovered() {
                    THUMB_CREAM
                } else {
                    ICON_MUTED
                };
                draw_playlist_icon(painter, list_rect.center(), list_col);
                if list_resp.clicked() {
                    actions.toggle_playlist = true;
                }
                x += 30.0;

                // Fullscreen button (F / Enter) — discreet 4 corner brackets
                let fs_rect = Rect::from_center_size(Pos2::new(x + 13.0, cy), Vec2::splat(24.0));
                let fs_resp = ui
                    .interact(fs_rect, ui.id().with("fs_btn"), Sense::click())
                    .on_hover_text("Pantalla completa (F / Enter)");
                draw_fullscreen_icon(
                    painter,
                    fs_rect.center(),
                    if fs_resp.hovered() { THUMB_CREAM } else { ICON_COLOR },
                );
                if fs_resp.clicked() {
                    actions.toggle_fullscreen = true;
                }
            }
        });

    // --- COMPACT OVERFLOW POPUP MENU (...) ---
    if state.show_overflow_menu && (bar_rect.width() - 28.0) < 460.0 {
        let menu_w = 196.0_f32.min(screen.width() - 20.0);
        let menu_h = 204.0;
        let menu_pos = Pos2::new(
            (bar_rect.right() - menu_w).max(10.0),
            (bar_rect.top() - menu_h - 8.0).max(10.0),
        );
        let menu_rect = Rect::from_min_size(menu_pos, Vec2::new(menu_w, menu_h));
        if let Some(pos) = ctx.input(|i| i.pointer.hover_pos()) {
            if menu_rect.expand(8.0).contains(pos) {
                actions.pointer_over_controls = true;
            }
        }
        egui::Area::new(egui::Id::new("compact_overflow_menu"))
            .order(egui::Order::Foreground)
            .fixed_pos(menu_pos)
            .show(ctx, |ui| {
                let frame = egui::Frame::NONE
                    .fill(Color32::from_rgba_unmultiplied(16, 13, 12, 228))
                    .stroke(Stroke::new(1.0, GLASS_BORDER))
                    .corner_radius(CornerRadius::same(14))
                    .inner_margin(egui::Margin::symmetric(12, 10));
                frame.show(ui, |ui| {
                    ui.set_width(menu_w - 24.0);

                    // Volume row
                    ui.horizontal(|ui| {
                        let mut vol = if state.muted { 0.0 } else { state.volume as f32 };
                        if ui
                            .add(
                                egui::Button::new(
                                    egui::RichText::new(if state.muted || state.volume <= 0.1 {
                                        "Mute"
                                    } else {
                                        "Vol"
                                    })
                                    .size(11.5)
                                    .color(ACCENT_AMBER),
                                )
                                .frame(false),
                            )
                            .clicked()
                        {
                            actions.toggle_mute = true;
                        }
                        ui.spacing_mut().slider_width = (menu_w - 86.0).max(60.0);
                        if ui
                            .add(
                                egui::Slider::new(&mut vol, 0.0..=150.0)
                                    .show_value(false)
                                    .trailing_fill(true),
                            )
                            .changed()
                        {
                            actions.set_volume = Some(vol as f64);
                        }
                    });

                    ui.add_space(4.0);

                    let row_btn = |ui: &mut egui::Ui, label: &str, active: bool| -> bool {
                        let col = if active { ACCENT_AMBER } else { ICON_COLOR };
                        ui.add(
                            egui::Button::new(egui::RichText::new(label).size(12.2).color(col))
                                .fill(if active {
                                    Color32::from_rgba_unmultiplied(244, 166, 92, 24)
                                } else {
                                    Color32::TRANSPARENT
                                })
                                .corner_radius(CornerRadius::same(7))
                                .min_size(Vec2::new(ui.available_width(), 26.0)),
                        )
                        .clicked()
                    };

                    if row_btn(
                        ui,
                        if state.loop_mode {
                            "Repetir video: ON"
                        } else {
                            "Siguiente en lista"
                        },
                        state.loop_mode,
                    ) {
                        actions.toggle_loop = true;
                    }
                    if row_btn(
                        ui,
                        if state.lock_aspect {
                            "Aspect ratio: Bloqueado"
                        } else {
                            "Aspect ratio: Libre"
                        },
                        state.lock_aspect,
                    ) {
                        actions.toggle_aspect_lock = true;
                    }
                    if row_btn(
                        ui,
                        &format!("Velocidad: {:.2}x", state.speed)
                            .replace(".00x", "x")
                            .replace("0x", "x"),
                        (state.speed - 1.0).abs() > 0.01,
                    ) {
                        let next = match state.speed {
                            s if s < 0.9 => 1.0,
                            s if s < 1.2 => 1.25,
                            s if s < 1.45 => 1.5,
                            s if s < 1.9 => 2.0,
                            _ => 0.5,
                        };
                        actions.set_speed = Some(next);
                    }
                    if row_btn(ui, "Abrir video (O)", false) {
                        actions.open_file_dialog = true;
                        actions.toggle_overflow_menu = true;
                    }
                    if row_btn(ui, "Lista de videos (L)", state.show_playlist) {
                        actions.toggle_playlist = true;
                        actions.toggle_overflow_menu = true;
                    }
                });
            });
    }

    actions
}

fn draw_play_pause_icon(painter: &egui::Painter, c: Pos2, paused: bool) {
    if paused {
        let pts = vec![
            Pos2::new(c.x - 4.0, c.y - 6.0),
            Pos2::new(c.x + 6.0, c.y),
            Pos2::new(c.x - 4.0, c.y + 6.0),
        ];
        painter.add(Shape::convex_polygon(pts, THUMB_CREAM, Stroke::NONE));
    } else {
        let bar_w = 3.0;
        let bar_h = 11.0;
        painter.rect_filled(
            Rect::from_center_size(Pos2::new(c.x - 3.3, c.y), Vec2::new(bar_w, bar_h)),
            CornerRadius::same(1),
            THUMB_CREAM,
        );
        painter.rect_filled(
            Rect::from_center_size(Pos2::new(c.x + 3.3, c.y), Vec2::new(bar_w, bar_h)),
            CornerRadius::same(1),
            THUMB_CREAM,
        );
    }
}

fn draw_loop_or_next_icon(painter: &egui::Painter, c: Pos2, loop_mode: bool, color: Color32) {
    let s = Stroke::new(1.4, color);
    if loop_mode {
        // Rounded loop rectangle with tiny arrowheads
        let r = Rect::from_center_size(c, Vec2::new(13.0, 9.0));
        painter.rect_stroke(r, CornerRadius::same(4), s, StrokeKind::Inside);
        // Top-right arrow tick
        painter.line_segment(
            [Pos2::new(r.right() - 2.5, r.top() - 2.0), Pos2::new(r.right() + 0.5, r.top() + 0.5)],
            s,
        );
        painter.line_segment(
            [Pos2::new(r.right() - 2.5, r.top() + 2.5), Pos2::new(r.right() + 0.5, r.top() + 0.5)],
            s,
        );
    } else {
        // Next-track icon (play triangle + vertical bar)
        let tri = vec![
            Pos2::new(c.x - 5.5, c.y - 4.8),
            Pos2::new(c.x + 1.5, c.y),
            Pos2::new(c.x - 5.5, c.y + 4.8),
        ];
        painter.add(Shape::convex_polygon(tri, color, Stroke::NONE));
        painter.line_segment(
            [Pos2::new(c.x + 4.5, c.y - 4.8), Pos2::new(c.x + 4.5, c.y + 4.8)],
            Stroke::new(1.7, color),
        );
    }
}

fn draw_aspect_nested_icon(painter: &egui::Painter, c: Pos2, color: Color32) {
    // Two concentric rounded squares/rectangles (outer + inner)
    let outer = Rect::from_center_size(c, Vec2::new(15.0, 11.0));
    let inner = Rect::from_center_size(c, Vec2::new(7.5, 5.5));
    painter.rect_stroke(outer, CornerRadius::same(3), Stroke::new(1.3, color), StrokeKind::Inside);
    painter.rect_stroke(inner, CornerRadius::same(2), Stroke::new(1.2, color), StrokeKind::Inside);
}

fn draw_speaker_icon(painter: &egui::Painter, c: Pos2, muted: bool, color: Color32) {
    let body = vec![
        Pos2::new(c.x - 7.0, c.y - 3.0),
        Pos2::new(c.x - 3.5, c.y - 3.0),
        Pos2::new(c.x + 0.5, c.y - 6.5),
        Pos2::new(c.x + 0.5, c.y + 6.5),
        Pos2::new(c.x - 3.5, c.y + 3.0),
        Pos2::new(c.x - 7.0, c.y + 3.0),
    ];
    painter.add(Shape::convex_polygon(body, color, Stroke::NONE));
    let stroke = Stroke::new(1.5, color);
    if muted {
        painter.line_segment(
            [Pos2::new(c.x + 3.0, c.y - 3.0), Pos2::new(c.x + 7.5, c.y + 3.0)],
            stroke,
        );
        painter.line_segment(
            [Pos2::new(c.x + 7.5, c.y - 3.0), Pos2::new(c.x + 3.0, c.y + 3.0)],
            stroke,
        );
    } else {
        painter.line_segment(
            [Pos2::new(c.x + 3.5, c.y - 3.0), Pos2::new(c.x + 3.5, c.y + 3.0)],
            stroke,
        );
        painter.line_segment(
            [Pos2::new(c.x + 6.5, c.y - 5.0), Pos2::new(c.x + 6.5, c.y + 5.0)],
            stroke,
        );
    }
}

fn draw_open_icon(painter: &egui::Painter, c: Pos2, color: Color32) {
    let stroke = Stroke::new(1.4, color);
    let r = Rect::from_center_size(Pos2::new(c.x, c.y + 1.0), Vec2::new(14.0, 10.0));
    painter.rect_stroke(r, CornerRadius::same(2), stroke, StrokeKind::Inside);
    painter.line_segment(
        [Pos2::new(r.left() + 1.0, r.top()), Pos2::new(r.left() + 5.5, r.top() - 2.5)],
        stroke,
    );
}

fn draw_playlist_icon(painter: &egui::Painter, c: Pos2, color: Color32) {
    let s = Stroke::new(1.5, color);
    painter.line_segment([Pos2::new(c.x - 6.0, c.y - 4.0), Pos2::new(c.x + 6.0, c.y - 4.0)], s);
    painter.line_segment([Pos2::new(c.x - 6.0, c.y), Pos2::new(c.x + 6.0, c.y)], s);
    painter.line_segment([Pos2::new(c.x - 6.0, c.y + 4.0), Pos2::new(c.x + 3.0, c.y + 4.0)], s);
}

fn draw_fullscreen_icon(painter: &egui::Painter, c: Pos2, color: Color32) {
    let s = Stroke::new(1.6, color);
    let r = 6.5;
    let l = 4.0;
    painter.line_segment([Pos2::new(c.x - r, c.y - r), Pos2::new(c.x - r + l, c.y - r)], s);
    painter.line_segment([Pos2::new(c.x - r, c.y - r), Pos2::new(c.x - r, c.y - r + l)], s);
    painter.line_segment([Pos2::new(c.x + r, c.y - r), Pos2::new(c.x + r - l, c.y - r)], s);
    painter.line_segment([Pos2::new(c.x + r, c.y - r), Pos2::new(c.x + r, c.y - r + l)], s);
    painter.line_segment([Pos2::new(c.x - r, c.y + r), Pos2::new(c.x - r + l, c.y + r)], s);
    painter.line_segment([Pos2::new(c.x - r, c.y + r), Pos2::new(c.x - r, c.y + r - l)], s);
    painter.line_segment([Pos2::new(c.x + r, c.y + r), Pos2::new(c.x + r - l, c.y + r)], s);
    painter.line_segment([Pos2::new(c.x + r, c.y + r), Pos2::new(c.x + r, c.y + r - l)], s);
}

fn draw_osd_pill(ctx: &egui::Context, screen: Rect, kind: &OsdKind, alpha: f32) {
    let layer = egui::LayerId::new(egui::Order::Foreground, egui::Id::new("osd_pill"));
    let painter = ctx.layer_painter(layer);

    let bg = Color32::from_rgba_unmultiplied(16, 13, 12, (195.0 * alpha) as u8);
    let border = Color32::from_rgba_unmultiplied(255, 232, 208, (48.0 * alpha) as u8);
    let text_col = Color32::from_rgba_unmultiplied(248, 240, 228, (255.0 * alpha) as u8);
    let track_bg = Color32::from_rgba_unmultiplied(255, 238, 220, (42.0 * alpha) as u8);
    let fill_col = Color32::from_rgba_unmultiplied(244, 166, 92, (255.0 * alpha) as u8);

    match kind {
        OsdKind::Volume { volume, muted } => {
            let w = 186.0;
            let h = 42.0;
            let rect = Rect::from_center_size(Pos2::new(screen.center().x, screen.top() + 44.0), Vec2::new(w, h));
            painter.rect_filled(rect, CornerRadius::same(21), bg);
            painter.rect_stroke(rect, CornerRadius::same(21), Stroke::new(1.0, border), StrokeKind::Inside);

            draw_speaker_icon(
                &painter,
                Pos2::new(rect.left() + 22.0, rect.center().y),
                *muted || *volume <= 0.1,
                text_col,
            );

            let bar = Rect::from_min_max(
                Pos2::new(rect.left() + 40.0, rect.center().y - 2.5),
                Pos2::new(rect.right() - 52.0, rect.center().y + 2.5),
            );
            let frac = if *muted { 0.0 } else { (*volume / 150.0).clamp(0.0, 1.0) as f32 };
            painter.rect_filled(bar, CornerRadius::same(2), track_bg);
            painter.rect_filled(
                Rect::from_min_max(bar.min, Pos2::new(bar.left() + bar.width() * frac, bar.bottom())),
                CornerRadius::same(2),
                fill_col,
            );

            let label = if *muted {
                "Mute".to_string()
            } else {
                format!("{:.0}%", volume)
            };
            painter.text(
                Pos2::new(rect.right() - 14.0, rect.center().y),
                Align2::RIGHT_CENTER,
                label,
                FontId::monospace(12.0),
                text_col,
            );
        }
        OsdKind::Timeline { time_pos, duration, delta } => {
            let w = 232.0;
            let h = 48.0;
            let rect = Rect::from_center_size(Pos2::new(screen.center().x, screen.top() + 46.0), Vec2::new(w, h));
            painter.rect_filled(rect, CornerRadius::same(16), bg);
            painter.rect_stroke(rect, CornerRadius::same(16), Stroke::new(1.0, border), StrokeKind::Inside);

            let label = if let Some(d) = delta {
                let sign = if *d >= 0.0 { "+" } else { "" };
                format!(
                    "{} / {}  ({sign}{:.0}s)",
                    format_time(*time_pos),
                    format_time(*duration),
                    d
                )
            } else {
                format!("{} / {}", format_time(*time_pos), format_time(*duration))
            };
            painter.text(
                Pos2::new(rect.center().x, rect.top() + 17.0),
                Align2::CENTER_CENTER,
                label,
                FontId::monospace(12.5),
                text_col,
            );

            let bar = Rect::from_min_max(
                Pos2::new(rect.left() + 16.0, rect.bottom() - 13.0),
                Pos2::new(rect.right() - 16.0, rect.bottom() - 9.0),
            );
            let frac = (*time_pos / duration.max(0.001)).clamp(0.0, 1.0) as f32;
            painter.rect_filled(bar, CornerRadius::same(2), track_bg);
            painter.rect_filled(
                Rect::from_min_max(bar.min, Pos2::new(bar.left() + bar.width() * frac, bar.bottom())),
                CornerRadius::same(2),
                fill_col,
            );
        }
        OsdKind::Message(msg) => {
            let w = (msg.len() as f32 * 8.2 + 34.0).clamp(130.0, 320.0);
            let h = 36.0;
            let rect = Rect::from_center_size(Pos2::new(screen.center().x, screen.top() + 42.0), Vec2::new(w, h));
            painter.rect_filled(rect, CornerRadius::same(18), bg);
            painter.rect_stroke(rect, CornerRadius::same(18), Stroke::new(1.0, border), StrokeKind::Inside);
            painter.text(
                rect.center(),
                Align2::CENTER_CENTER,
                msg,
                FontId::proportional(13.0),
                text_col,
            );
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_preview_popup(
    ctx: &egui::Context,
    preview: &mut PreviewManager,
    screen: Rect,
    center_x: f32,
    bottom_y: f32,
    hover_time: f64,
    duration: f64,
    aspect: f64,
) {
    let tex = preview.get_or_request(ctx, hover_time, duration, aspect);
    let safe_aspect = if aspect > 0.2 && aspect < 5.0 {
        aspect as f32
    } else {
        16.0 / 9.0
    };
    let max_dim = 200.0_f32;
    let (img_w, img_h) = if safe_aspect >= 1.0 {
        (max_dim, (max_dim / safe_aspect).max(60.0))
    } else {
        ((max_dim * safe_aspect).max(60.0), max_dim)
    };
    let pad = 6.0;
    let label_h = 20.0;
    let card_w = img_w + pad * 2.0;
    let card_h = img_h + pad * 2.0 + label_h;

    let half_w = card_w * 0.5;
    let clamped_cx = center_x.clamp(screen.left() + half_w + 8.0, screen.right() - half_w - 8.0);
    let card_rect = Rect::from_min_size(
        Pos2::new(clamped_cx - half_w, (bottom_y - card_h).max(screen.top() + 8.0)),
        Vec2::new(card_w, card_h),
    );

    let layer = egui::LayerId::new(egui::Order::Foreground, egui::Id::new("preview_popup"));
    let painter = ctx.layer_painter(layer);

    painter.rect_filled(
        card_rect,
        CornerRadius::same(12),
        Color32::from_rgba_unmultiplied(16, 13, 12, 232),
    );
    painter.rect_stroke(
        card_rect,
        CornerRadius::same(12),
        Stroke::new(1.0, GLASS_BORDER),
        StrokeKind::Inside,
    );

    let img_rect = Rect::from_min_size(
        Pos2::new(card_rect.left() + pad, card_rect.top() + pad),
        Vec2::new(img_w, img_h),
    );

    if let Some(handle) = tex {
        painter.image(
            handle.id(),
            img_rect,
            Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
            Color32::WHITE,
        );
    } else {
        painter.rect_filled(
            img_rect,
            CornerRadius::same(6),
            Color32::from_rgb(24, 21, 20),
        );
        painter.text(
            img_rect.center(),
            Align2::CENTER_CENTER,
            "...",
            FontId::proportional(14.0),
            ICON_MUTED,
        );
    }

    painter.text(
        Pos2::new(card_rect.center().x, card_rect.bottom() - label_h * 0.5 - 2.0),
        Align2::CENTER_CENTER,
        format_time(hover_time),
        FontId::monospace(12.0),
        THUMB_CREAM,
    );
}
