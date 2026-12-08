use std::path::Path;
use std::time::{Duration, Instant};

use mpc_rs::mpv_ffi::{MpvPlayer, MPV_EVENT_FILE_LOADED, MPV_EVENT_PLAYBACK_RESTART, MPV_EVENT_SEEK};

const SAMPLE_VIDEO: &str = "/home/randy/Vídeos/Video by merymercy-DQnHlxXD82d.mp4";

fn wait_restart(mpv: &MpvPlayer) -> Duration {
    let t0 = Instant::now();
    let dl = t0 + Duration::from_secs(3);
    while Instant::now() < dl {
        if mpv.wait_event_id(0.02) == MPV_EVENT_PLAYBACK_RESTART {
            return t0.elapsed();
        }
    }
    t0.elapsed()
}

#[test]
fn test_mpv_fast_seek_and_loop_latency() {
    if !Path::new(SAMPLE_VIDEO).is_file() {
        eprintln!("Skipping mpv playback test: sample video not found at {SAMPLE_VIDEO}");
        return;
    }

    let mpv = MpvPlayer::new_headless().expect("Failed to initialize headless libmpv");
    mpv.set_property_str("loop-file", "inf");
    mpv.load_file(SAMPLE_VIDEO);

    // Wait for file load
    let dl = Instant::now() + Duration::from_secs(5);
    let mut dur = 0.0;
    while Instant::now() < dl {
        let ev = mpv.wait_event_id(0.02);
        if ev == MPV_EVENT_FILE_LOADED || ev == MPV_EVENT_PLAYBACK_RESTART {
            dur = mpv.get_double("duration").unwrap_or(0.0);
            if dur > 1.0 {
                break;
            }
        }
    }
    assert!(dur > 1.0, "Expected valid video duration > 1s, got {dur}");

    // 1. Exact absolute seek (timeline click) — must be BOTH fast (<150ms) and accurate (<0.35s)
    mpv.drain_events();
    let target = (dur * 0.5).clamp(0.5, dur - 0.5);
    mpv.seek_absolute(target, true);
    let abs_elapsed = wait_restart(&mpv);
    let landed = mpv.get_double("time-pos").unwrap_or(-1.0);
    assert!(
        abs_elapsed < Duration::from_millis(150),
        "Exact absolute seek too slow: {:?}",
        abs_elapsed
    );
    assert!(
        (landed - target).abs() < 0.35,
        "Exact seek missed target! target={target:.2}s, landed={landed:.2}s"
    );

    // 2. Relative seek (arrow keys & timeline scroll)
    mpv.drain_events();
    let before = mpv.get_double("time-pos").unwrap_or(0.0);
    mpv.seek_relative(2.0);
    let rel_elapsed = wait_restart(&mpv);
    let after = mpv.get_double("time-pos").unwrap_or(0.0);
    assert!(
        rel_elapsed < Duration::from_millis(150),
        "Relative seek too slow: {:?}",
        rel_elapsed
    );
    assert!(
        (after - before).abs() > 0.1 || after > 0.0,
        "Expected time-pos to move after relative seek: {before} -> {after}"
    );

    // 3. Loop wraparound (EOF -> 0s)
    mpv.drain_events();
    mpv.seek_absolute((dur - 0.12).max(0.0), true);
    let _ = wait_restart(&mpv);

    let loop_dl = Instant::now() + Duration::from_secs(2);
    let mut seek_t0: Option<Instant> = None;
    let mut loop_latency: Option<Duration> = None;
    while Instant::now() < loop_dl {
        let ev = mpv.wait_event_id(0.02);
        if ev == MPV_EVENT_SEEK && seek_t0.is_none() {
            seek_t0 = Some(Instant::now());
        } else if ev == MPV_EVENT_PLAYBACK_RESTART {
            if let Some(t0) = seek_t0 {
                loop_latency = Some(t0.elapsed());
                break;
            }
        }
    }
    let lat = loop_latency.expect("Video did not loop back to 0s within 2s");
    let pos_after_loop = mpv.get_double("time-pos").unwrap_or(999.0);
    assert!(
        pos_after_loop < 1.5,
        "Expected loop to wrap back near 0s, got {pos_after_loop:.2}s"
    );
    assert!(
        lat < Duration::from_millis(180),
        "Loop wraparound too slow: {:?}",
        lat
    );
}
