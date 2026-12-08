use std::hint::black_box;
use std::time::{Duration, Instant};

use mpc_rs::layout::{
    compute_bar_layout, compute_initial_window_size, compute_preview_dimensions, detect_edge_zone,
    format_time, is_media_ext, normalize_drop_path,
};
use mpc_rs::mpv_ffi::{MpvPlayer, MPV_EVENT_FILE_LOADED, MPV_EVENT_PLAYBACK_RESTART, MPV_EVENT_SEEK};
use mpc_rs::preview::{decode_preview_frame, decode_preview_strip, PreviewManager};
use mpc_rs::ui::{draw_hud, OsdKind, OsdToast, PlaybackState};

struct Stats {
    name: String,
    iters: usize,
    mean_us: f64,
    p50_us: f64,
    p95_us: f64,
    p99_us: f64,
}

fn measure<F: FnMut()>(name: &str, warmup: usize, iters: usize, mut f: F) -> Stats {
    for _ in 0..warmup {
        f();
    }
    let mut samples = Vec::with_capacity(iters);
    for _ in 0..iters {
        let t0 = Instant::now();
        f();
        samples.push(t0.elapsed().as_nanos() as f64 / 1000.0);
    }
    samples.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let sum: f64 = samples.iter().sum();
    let mean_us = sum / (iters as f64);
    let p50_us = samples[(iters * 50 / 100).min(iters - 1)];
    let p95_us = samples[(iters * 95 / 100).min(iters - 1)];
    let p99_us = samples[(iters * 99 / 100).min(iters - 1)];
    Stats {
        name: name.to_string(),
        iters,
        mean_us,
        p50_us,
        p95_us,
        p99_us,
    }
}

fn print_stats(s: &Stats) {
    println!(
        "| {:<44} | {:>7} | {:>9.2} µs | {:>9.2} µs | {:>9.2} µs | {:>9.2} µs |",
        s.name, s.iters, s.mean_us, s.p50_us, s.p95_us, s.p99_us
    );
}

fn make_state(playlist_len: usize, show_playlist: bool, show_overflow: bool) -> PlaybackState {
    let playlist = (0..playlist_len)
        .map(|i| format!("/home/randy/Descargas/videos/clip_{i:04}.mp4"))
        .collect();
    PlaybackState {
        has_file: true,
        is_image: false,
        current_path: "/home/randy/Descargas/videos/clip_0000.mp4".into(),
        title: "clip_0000.mp4".into(),
        paused: false,
        time_pos: 12.34,
        duration: 185.0,
        volume: 85.0,
        muted: false,
        speed: 1.0,
        aspect: 16.0 / 9.0,
        fullscreen: false,
        lock_aspect: true,
        loop_mode: true,
        scale_x: 1.0,
        scale_y: 1.0,
        show_playlist,
        show_overflow_menu: show_overflow,
        playlist,
    }
}

fn main() {
    let video_arg = std::env::args().nth(1);

    println!("=== MPC-RS Performance Benchmark Suite ===");
    println!(
        "| {:<44} | {:>7} | {:>12} | {:>12} | {:>12} | {:>12} |",
        "Benchmark", "Iters", "Mean", "p50", "p95", "p99"
    );
    println!("|{}|{}|{}|{}|{}|{}|", "-".repeat(46), "-".repeat(9), "-".repeat(14), "-".repeat(14), "-".repeat(14), "-".repeat(14));

    // 1. Progressive bar layout solver (per-frame)
    let mut w_idx = 0usize;
    let widths = [180.0_f32, 240.0, 300.0, 360.0, 460.0, 600.0, 1280.0];
    print_stats(&measure("layout::compute_bar_layout", 500, 10_000, || {
        let w = widths[w_idx % widths.len()];
        w_idx += 1;
        black_box(compute_bar_layout(black_box(w)));
    }));

    // 2. Time formatting + window/preview aspect math
    print_stats(&measure("layout::format_time + aspect math", 500, 10_000, || {
        black_box(format_time(black_box(3725.4)));
        black_box(compute_initial_window_size(black_box(9.0 / 16.0), 600.0, 220, 200));
        black_box(compute_preview_dimensions(black_box(9.0 / 16.0), 220.0));
        black_box(detect_edge_zone(black_box(5), black_box(395), 600, 400, 10));
    }));

    // 3. Full egui HUD pass + tessellation (wide 1280x720, all controls inline)
    {
        let ctx = egui::Context::default();
        let mut preview = PreviewManager::new(|| {});
        let state = make_state(10, false, false);
        let mut scrubbing = false;
        let osd = OsdToast::new(OsdKind::Volume {
            volume: 85.0,
            muted: false,
        });
        print_stats(&measure("ui::draw_hud + tessellate (1280x720 full)", 20, 500, || {
            let raw = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1280.0, 720.0),
                )),
                ..Default::default()
            };
            let out = ctx.run(raw, |c| {
                black_box(draw_hud(c, &state, &mut preview, true, true, Some(&osd), &mut scrubbing));
            });
            black_box(ctx.tessellate(out.shapes, 1.0));
        }));
    }

    // 4. Full egui HUD pass + tessellation (vertical 338x600 + overflow popup open)
    {
        let ctx = egui::Context::default();
        let mut preview = PreviewManager::new(|| {});
        let state = make_state(10, false, true);
        let mut scrubbing = false;
        print_stats(&measure("ui::draw_hud + tessellate (338x600 + popup)", 20, 500, || {
            let raw = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(338.0, 600.0),
                )),
                ..Default::default()
            };
            let out = ctx.run(raw, |c| {
                black_box(draw_hud(c, &state, &mut preview, true, true, None, &mut scrubbing));
            });
            black_box(ctx.tessellate(out.shapes, 1.0));
        }));
    }

    // 5. Full egui HUD pass + tessellation (200-item playlist panel open)
    {
        let ctx = egui::Context::default();
        let mut preview = PreviewManager::new(|| {});
        let state = make_state(200, true, false);
        let mut scrubbing = false;
        print_stats(&measure("ui::draw_hud + tessellate (200-item list)", 20, 300, || {
            let raw = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1280.0, 720.0),
                )),
                ..Default::default()
            };
            let out = ctx.run(raw, |c| {
                black_box(draw_hud(c, &state, &mut preview, true, true, None, &mut scrubbing));
            });
            black_box(ctx.tessellate(out.shapes, 1.0));
        }));
    }

    // 5b. Full egui HUD pass + tessellation (5,000-item virtualized playlist!)
    {
        let ctx = egui::Context::default();
        let mut preview = PreviewManager::new(|| {});
        let state = make_state(5_000, true, false);
        let mut scrubbing = false;
        print_stats(&measure("ui::draw_hud + tessellate (5000-item list)", 20, 300, || {
            let raw = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1280.0, 720.0),
                )),
                ..Default::default()
            };
            let out = ctx.run(raw, |c| {
                black_box(draw_hud(c, &state, &mut preview, true, true, None, &mut scrubbing));
            });
            black_box(ctx.tessellate(out.shapes, 1.0));
        }));
    }

    // 5c. Image mode HUD pass (minimalist, video bar hidden)
    {
        let ctx = egui::Context::default();
        let mut preview = PreviewManager::new(|| {});
        let mut state = make_state(50, false, false);
        state.is_image = true;
        let mut scrubbing = false;
        print_stats(&measure("ui::draw_hud + tessellate (image mode)", 20, 500, || {
            let raw = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(800.0, 600.0),
                )),
                ..Default::default()
            };
            let out = ctx.run(raw, |c| {
                black_box(draw_hud(c, &state, &mut preview, true, true, None, &mut scrubbing));
            });
            black_box(ctx.tessellate(out.shapes, 1.0));
        }));
    }

    // 5d. Drag-and-drop file:// URI normalization
    print_stats(&measure("layout::normalize_drop_path (file:// UTF-8)", 500, 10_000, || {
        black_box(normalize_drop_path(black_box(
            "file:///home/randy/Descargas/v%C3%ADdeos/My%20Clip%20%231.mp4\n",
        )));
    }));

    // 6. Real folder playlist scan (if ~/Descargas/videos exists)
    let videos_dir = std::path::PathBuf::from(
        std::env::var("HOME").unwrap_or_else(|_| "/home/randy".into()),
    )
    .join("Descargas/videos");
    if videos_dir.is_dir() {
        print_stats(&measure("fs::scan_folder_playlist (real dir)", 5, 100, || {
            let mut items: Vec<String> = std::fs::read_dir(&videos_dir)
                .ok()
                .into_iter()
                .flatten()
                .filter_map(|e| e.ok().map(|entry| entry.path()))
                .filter(|p| p.is_file() && is_media_ext(p))
                .filter_map(|p| p.to_str().map(|s| s.to_string()))
                .collect();
            items.sort_by_key(|s| s.to_ascii_lowercase());
            black_box(items);
        }));
    }

    // 7. Real ffmpeg preview frame decode (cold single-frame vs single-pass 16-frame strip)
    if let Some(video_path) = video_arg {
        let mut ts = 1.0_f64;
        print_stats(&measure("preview::decode_preview_frame (ffmpeg cold)", 1, 8, || {
            black_box(decode_preview_frame(&video_path, ts, 4.0 / 3.0));
            ts += 2.0;
        }));

        let mut last_count = 0usize;
        let strip_stats = measure("preview::decode_preview_strip (16f batch)", 1, 5, || {
            let frames = decode_preview_strip(&video_path, 27.0, 4.0 / 3.0, 16);
            last_count = frames.len();
            black_box(frames);
        });
        print_stats(&strip_stats);
        if last_count > 0 {
            println!(
                "  -> Batch strip decoded {last_count} frames in {:.2} ms p50 ({:.2} ms/frame amortized!)",
                strip_stats.p50_us / 1000.0,
                (strip_stats.p50_us / 1000.0) / last_count as f64
            );
        }

        // 8. Real libmpv seek & loop-file wraparound latency (exact, keyframes, relative, EOF->0s loop)
        if let Ok(mpv) = MpvPlayer::new_headless() {
            mpv.set_property_str("loop-file", "inf");
            mpv.load_file(&video_path);
            let deadline = Instant::now() + Duration::from_secs(5);
            let mut loaded = false;
            while Instant::now() < deadline {
                let ev = mpv.wait_event_id(0.05);
                if ev == MPV_EVENT_PLAYBACK_RESTART || ev == MPV_EVENT_FILE_LOADED {
                    if mpv.get_double("duration").unwrap_or(0.0) > 1.0 {
                        loaded = true;
                        break;
                    }
                }
            }
            if loaded {
                let dur = mpv.get_double("duration").unwrap_or(20.0);
                let wait_restart = |mpv: &MpvPlayer| {
                    let dl = Instant::now() + Duration::from_secs(3);
                    while Instant::now() < dl {
                        if mpv.wait_event_id(0.05) == MPV_EVENT_PLAYBACK_RESTART {
                            break;
                        }
                    }
                };
                mpv.drain_events();

                // 8a. Seek absolute (exact)
                let mut i = 0usize;
                let targets = [0.2, 0.55, 0.85, 0.15, 0.7, 0.4, 0.9, 0.3];
                print_stats(&measure("mpv::seek_absolute (exact)", 2, 12, || {
                    let t = (dur * targets[i % targets.len()]).clamp(0.5, (dur - 0.5).max(0.5));
                    i += 1;
                    mpv.drain_events();
                    mpv.seek_absolute(t, true);
                    wait_restart(&mpv);
                }));

                // 8b. Seek absolute (keyframes / fast)
                i = 0;
                print_stats(&measure("mpv::seek_absolute (keyframes/fast)", 2, 12, || {
                    let t = (dur * targets[i % targets.len()]).clamp(0.5, (dur - 0.5).max(0.5));
                    i += 1;
                    mpv.drain_events();
                    mpv.seek_absolute(t, false);
                    wait_restart(&mpv);
                }));

                // 8c. Seek relative (+5s / -5s, arrows & timeline scroll)
                let mut dir = 1.0_f64;
                mpv.seek_absolute(dur * 0.5, false);
                wait_restart(&mpv);
                print_stats(&measure("mpv::seek_relative (+5s / -5s)", 2, 12, || {
                    dir = -dir;
                    mpv.drain_events();
                    mpv.seek_relative(dir * 5.0);
                    wait_restart(&mpv);
                }));

                // 8d. Loop-file wraparound latency (seek near EOF, measure SEEK -> PLAYBACK_RESTART at 0s)
                let mut loop_samples = Vec::new();
                for _ in 0..5 {
                    mpv.drain_events();
                    mpv.seek_absolute((dur - 0.15).max(0.0), true);
                    wait_restart(&mpv);
                    // Wait for natural EOF loop seek to start, then time until PLAYBACK_RESTART
                    let dl = Instant::now() + Duration::from_secs(2);
                    let mut seek_start: Option<Instant> = None;
                    while Instant::now() < dl {
                        let ev = mpv.wait_event_id(0.05);
                        if ev == MPV_EVENT_SEEK && seek_start.is_none() {
                            seek_start = Some(Instant::now());
                        } else if ev == MPV_EVENT_PLAYBACK_RESTART {
                            if let Some(t0) = seek_start {
                                loop_samples.push(t0.elapsed().as_nanos() as f64 / 1000.0);
                                break;
                            }
                        }
                    }
                }
                if !loop_samples.is_empty() {
                    loop_samples.sort_by(|a, b| a.partial_cmp(b).unwrap());
                    let n = loop_samples.len();
                    let mean_us = loop_samples.iter().sum::<f64>() / n as f64;
                    let s = Stats {
                        name: "mpv::loop_file wraparound (EOF -> 0s)".into(),
                        iters: n,
                        mean_us,
                        p50_us: loop_samples[(n * 50 / 100).min(n - 1)],
                        p95_us: loop_samples[(n * 95 / 100).min(n - 1)],
                        p99_us: loop_samples[n - 1],
                    };
                    print_stats(&s);
                }
            }
        }
    }

    // 9. Frame budget summary (60 FPS = 16,667 us, 144 FPS = 6,944 us)
    let _ = Duration::from_millis(16);
}
