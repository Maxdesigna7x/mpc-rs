use mpc_rs::preview::PreviewManager;
use mpc_rs::ui::{draw_hud, OsdKind, OsdToast, PlaybackState};

fn sample_state(width_playlist: usize) -> PlaybackState {
    let playlist = (0..width_playlist)
        .map(|i| format!("/tmp/video_{i:03}.mp4"))
        .collect();
    PlaybackState {
        has_file: true,
        is_image: false,
        current_path: "/tmp/video_000.mp4".into(),
        title: "video_000.mp4".into(),
        paused: false,
        time_pos: 42.5,
        duration: 180.0,
        volume: 80.0,
        muted: false,
        speed: 1.0,
        aspect: 16.0 / 9.0,
        fullscreen: false,
        lock_aspect: true,
        loop_mode: true,
        scale_x: 1.0,
        scale_y: 1.0,
        show_playlist: false,
        show_overflow_menu: false,
        playlist,
    }
}

#[test]
fn test_hud_renders_cleanly_at_wide_and_narrow_widths() {
    let ctx = egui::Context::default();
    let mut preview = PreviewManager::new(|| {});
    let mut state = sample_state(10);
    let mut is_scrubbing = false;

    for (w, h, show_overflow) in [(1280.0, 720.0, false), (480.0, 400.0, true), (260.0, 600.0, true)] {
        state.show_overflow_menu = show_overflow;
        let mut prim_count = 0;
        for _ in 0..2 {
            let raw = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(w, h),
                )),
                ..Default::default()
            };
            let out = ctx.run(raw, |c| {
                let _ = draw_hud(c, &state, &mut preview, true, true, None, &mut is_scrubbing);
            });
            prim_count = ctx.tessellate(out.shapes, 1.0).len();
        }
        assert!(prim_count > 0, "Expected rendered primitives at {w}x{h}");
    }
}

#[test]
fn test_timeline_scroll_emits_seek_relative() {
    let ctx = egui::Context::default();
    let mut preview = PreviewManager::new(|| {});
    let state = sample_state(2);
    let mut is_scrubbing = false;

    // bar_h = 74, margin_bottom = 14 -> bar top = 600 - 88 = 512, timeline_cy = 512 + 18 = 530
    let hover_pos = egui::pos2(400.0, 530.0);

    // 2 warmup frames so egui Area registers its rect and hover state
    for _ in 0..2 {
        let raw = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(800.0, 600.0),
            )),
            events: vec![egui::Event::PointerMoved(hover_pos)],
            ..Default::default()
        };
        let _ = ctx.run(raw, |c| {
            let _ = draw_hud(c, &state, &mut preview, true, true, None, &mut is_scrubbing);
        });
    }

    // Frame 3: scroll up over timeline -> should emit seek_relative = Some(+5.0)
    let raw_scroll = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(800.0, 600.0),
        )),
        events: vec![
            egui::Event::PointerMoved(hover_pos),
            egui::Event::MouseWheel {
                unit: egui::MouseWheelUnit::Line,
                delta: egui::vec2(0.0, 1.0),
                modifiers: egui::Modifiers::NONE,
            },
        ],
        ..Default::default()
    };
    let mut captured_seek = None;
    let _ = ctx.run(raw_scroll, |c| {
        let actions = draw_hud(c, &state, &mut preview, true, true, None, &mut is_scrubbing);
        captured_seek = actions.seek_relative;
    });
    assert_eq!(captured_seek, Some(5.0));
}

#[test]
fn test_osd_toast_alpha_starts_opaque() {
    let toast = OsdToast::new(OsdKind::Volume {
        volume: 75.0,
        muted: false,
    });
    assert!((toast.alpha() - 1.0).abs() < 1e-3);
}

#[test]
fn test_image_mode_hides_video_bottom_bar() {
    let ctx = egui::Context::default();
    let mut preview = PreviewManager::new(|| {});
    let mut state = sample_state(5);
    state.is_image = true;
    state.current_path = "/tmp/photo_000.png".into();
    let mut is_scrubbing = false;

    let hover_pos = egui::pos2(400.0, 530.0);
    let mut over_controls = true;
    let mut seek_emitted = None;

    for _ in 0..3 {
        let raw = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(800.0, 600.0),
            )),
            events: vec![
                egui::Event::PointerMoved(hover_pos),
                egui::Event::MouseWheel {
                    unit: egui::MouseWheelUnit::Line,
                    delta: egui::vec2(0.0, 1.0),
                    modifiers: egui::Modifiers::NONE,
                },
            ],
            ..Default::default()
        };
        let _ = ctx.run(raw, |c| {
            let actions = draw_hud(c, &state, &mut preview, true, true, None, &mut is_scrubbing);
            over_controls = actions.pointer_over_controls;
            seek_emitted = actions.seek_relative;
        });
    }
    assert!(!over_controls, "Image mode must hide bottom video controls");
    assert_eq!(seek_emitted, None, "Image mode must not emit timeline seeks");
}

#[test]
fn test_virtualized_5000_item_playlist_renders_bounded_primitives() {
    let ctx = egui::Context::default();
    let mut preview = PreviewManager::new(|| {});
    let mut state = sample_state(5_000);
    state.show_playlist = true;
    let mut is_scrubbing = false;

    let mut shape_count = 0;
    let mut prim_count = 0;
    for _ in 0..2 {
        let raw = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1280.0, 720.0),
            )),
            ..Default::default()
        };
        let out = ctx.run(raw, |c| {
            let _ = draw_hud(c, &state, &mut preview, true, true, None, &mut is_scrubbing);
        });
        shape_count = out.shapes.len();
        prim_count = ctx.tessellate(out.shapes, 1.0).len();
    }
    // Virtualized ScrollArea::show_rows only builds ~20 visible rows instead of 5,000!
    assert!(prim_count > 0, "Expected at least 1 draw primitive");
    assert!(
        shape_count > 10 && shape_count < 400,
        "Expected virtualized shape count for 5,000-item list, got {shape_count}"
    );
}

#[test]
fn test_empty_state_renders_cleanly() {
    let ctx = egui::Context::default();
    let mut preview = PreviewManager::new(|| {});
    let mut state = sample_state(0);
    state.has_file = false;
    let mut is_scrubbing = false;

    let mut prim_count = 0;
    for _ in 0..2 {
        let raw = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(600.0, 400.0),
            )),
            ..Default::default()
        };
        let out = ctx.run(raw, |c| {
            let _ = draw_hud(c, &state, &mut preview, true, true, None, &mut is_scrubbing);
        });
        prim_count = ctx.tessellate(out.shapes, 1.0).len();
    }
    assert!(prim_count > 0);
}
