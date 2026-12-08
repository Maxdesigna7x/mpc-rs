use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ControlItem {
    Volume,
    Loop,
    Playlist,
    Open,
    Aspect,
    Speed,
}

impl ControlItem {
    /// Width in logical pixels required on the bottom bar (including spacing).
    pub const fn bar_width(self) -> f32 {
        match self {
            ControlItem::Volume => 104.0, // speaker (24) + gap (6) + slider (62) + gap (12)
            ControlItem::Loop => 30.0,
            ControlItem::Playlist => 30.0,
            ControlItem::Open => 30.0,
            ControlItem::Aspect => 30.0,
            ControlItem::Speed => 38.0,
        }
    }
}

/// Priority order for progressive overflow: highest priority stays on the bar longest;
/// lower-priority items move into the `...` overflow popup first as width shrinks.
pub const PROGRESSIVE_PRIORITY: [ControlItem; 6] = [
    ControlItem::Volume,
    ControlItem::Loop,
    ControlItem::Playlist,
    ControlItem::Open,
    ControlItem::Aspect,
    ControlItem::Speed,
];

/// Display order on the bar (left-to-right among right-aligned controls).
pub const BAR_DISPLAY_ORDER: [ControlItem; 6] = [
    ControlItem::Loop,
    ControlItem::Volume,
    ControlItem::Aspect,
    ControlItem::Speed,
    ControlItem::Open,
    ControlItem::Playlist,
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BarLayout {
    pub visible_on_bar: Vec<ControlItem>,
    pub overflow_items: Vec<ControlItem>,
}

impl BarLayout {
    pub fn has_overflow(&self) -> bool {
        !self.overflow_items.is_empty()
    }
}

/// Progressively decides which controls stay on the bottom bar and which move into
/// the `...` overflow popup based on `available_w` (space between time readout and Fullscreen button).
pub fn compute_bar_layout(available_w: f32) -> BarLayout {
    let total_all: f32 = PROGRESSIVE_PRIORITY.iter().map(|c| c.bar_width()).sum();
    if available_w >= total_all {
        return BarLayout {
            visible_on_bar: BAR_DISPLAY_ORDER.to_vec(),
            overflow_items: Vec::new(),
        };
    }

    // Reserve space for the `...` overflow toggle button (28px)
    let budget = (available_w - 28.0).max(0.0);
    let mut used = 0.0_f32;
    let mut kept = [false; 6];

    for (i, item) in PROGRESSIVE_PRIORITY.iter().enumerate() {
        let w = item.bar_width();
        if used + w <= budget {
            used += w;
            kept[i] = true;
        }
    }

    let is_kept = |target: ControlItem| -> bool {
        PROGRESSIVE_PRIORITY
            .iter()
            .position(|&c| c == target)
            .map(|idx| kept[idx])
            .unwrap_or(false)
    };

    let mut visible_on_bar = Vec::with_capacity(6);
    let mut overflow_items = Vec::with_capacity(6);
    for &item in &BAR_DISPLAY_ORDER {
        if is_kept(item) {
            visible_on_bar.push(item);
        } else {
            overflow_items.push(item);
        }
    }

    BarLayout {
        visible_on_bar,
        overflow_items,
    }
}

/// Computes initial window (width, height) fitting inside `max_dim x max_dim`
/// while preserving `aspect` and respecting `(min_w, min_h)`.
pub fn compute_initial_window_size(aspect: f64, max_dim: f64, min_w: u32, min_h: u32) -> (u32, u32) {
    let safe_ar = if aspect > 0.15 && aspect < 6.0 {
        aspect
    } else {
        16.0 / 9.0
    };
    if safe_ar >= 1.0 {
        let w = max_dim.round().max(min_w as f64) as u32;
        let h = (max_dim / safe_ar).round().max(min_h as f64) as u32;
        (w, h)
    } else {
        let h = max_dim.round().max(min_h as f64) as u32;
        let w = (max_dim * safe_ar).round().max(min_w as f64) as u32;
        (w, h)
    }
}

/// Computes even-aligned `(width, height)` for thumbnail preview decoding inside `max_dim x max_dim`.
pub fn compute_preview_dimensions(aspect: f64, max_dim: f64) -> (usize, usize) {
    let safe_ar = if aspect > 0.15 && aspect < 6.0 {
        aspect
    } else {
        16.0 / 9.0
    };
    if safe_ar >= 1.0 {
        let w = (max_dim.round() as usize) & !1;
        let h = (((max_dim / safe_ar).round() as usize).max(64)) & !1;
        (w.max(64), h.max(64))
    } else {
        let h = (max_dim.round() as usize) & !1;
        let w = (((max_dim * safe_ar).round() as usize).max(64)) & !1;
        (w.max(64), h.max(64))
    }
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

pub fn is_image_ext(path: &Path) -> bool {
    let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
        return false;
    };
    matches!(
        ext.to_ascii_lowercase().as_str(),
        "png" | "jpg" | "jpeg" | "webp" | "gif" | "bmp" | "tif" | "tiff" | "avif" | "jxl" | "ico"
    )
}

pub fn is_video_or_audio_ext(path: &Path) -> bool {
    let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
        return false;
    };
    matches!(
        ext.to_ascii_lowercase().as_str(),
        "mp4" | "mkv" | "webm" | "avi" | "mov" | "flv" | "wmv" | "m4v" | "ts" | "mpg" | "mpeg"
            | "ogv" | "3gp" | "mp3" | "flac" | "wav" | "ogg" | "m4a"
    )
}

pub fn is_media_ext(path: &Path) -> bool {
    is_video_or_audio_ext(path) || is_image_ext(path)
}

pub fn normalize_drop_path(raw: &str) -> String {
    let trimmed = raw.trim();
    if let Some(rest) = trimmed.strip_prefix("file://") {
        let mut bytes = Vec::with_capacity(rest.len());
        let b = rest.as_bytes();
        let mut i = 0;
        while i < b.len() {
            if b[i] == b'%' && i + 2 < b.len() {
                if let Ok(hex_str) = std::str::from_utf8(&b[i + 1..i + 3]) {
                    if let Ok(val) = u8::from_str_radix(hex_str, 16) {
                        bytes.push(val);
                        i += 3;
                        continue;
                    }
                }
            }
            bytes.push(b[i]);
            i += 1;
        }
        String::from_utf8_lossy(&bytes).into_owned()
    } else {
        trimmed.to_string()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EdgeZone {
    None,
    Left,
    Right,
    Top,
    Bottom,
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
}

pub fn detect_edge_zone(x: i32, y: i32, w: i32, h: i32, border: i32) -> EdgeZone {
    if w <= 0 || h <= 0 {
        return EdgeZone::None;
    }
    let left = x < border;
    let right = x >= w - border;
    let top = y < border;
    let bottom = y >= h - border;
    match (left, right, top, bottom) {
        (true, _, true, _) => EdgeZone::TopLeft,
        (_, true, true, _) => EdgeZone::TopRight,
        (true, _, _, true) => EdgeZone::BottomLeft,
        (_, true, _, true) => EdgeZone::BottomRight,
        (true, _, _, _) => EdgeZone::Left,
        (_, true, _, _) => EdgeZone::Right,
        (_, _, true, _) => EdgeZone::Top,
        (_, _, _, true) => EdgeZone::Bottom,
        _ => EdgeZone::None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_initial_window_size_landscape() {
        let (w, h) = compute_initial_window_size(16.0 / 9.0, 600.0, 220, 200);
        assert_eq!(w, 600);
        assert_eq!(h, 338);
    }

    #[test]
    fn test_initial_window_size_vertical() {
        let (w, h) = compute_initial_window_size(9.0 / 16.0, 600.0, 220, 200);
        assert_eq!(h, 600);
        assert_eq!(w, 338);
    }

    #[test]
    fn test_initial_window_size_square_and_invalid() {
        assert_eq!(compute_initial_window_size(1.0, 600.0, 220, 200), (600, 600));
        assert_eq!(compute_initial_window_size(0.0, 600.0, 220, 200), (600, 338));
        assert_eq!(compute_initial_window_size(-2.0, 600.0, 220, 200), (600, 338));
    }

    #[test]
    fn test_preview_dimensions_preserve_aspect_and_even() {
        let (lw, lh) = compute_preview_dimensions(16.0 / 9.0, 220.0);
        assert_eq!(lw, 220);
        assert_eq!(lh % 2, 0);
        assert!((lw as f64 / lh as f64 - 16.0 / 9.0).abs() < 0.05);

        let (vw, vh) = compute_preview_dimensions(9.0 / 16.0, 220.0);
        assert_eq!(vh, 220);
        assert_eq!(vw % 2, 0);
        assert!((vw as f64 / vh as f64 - 9.0 / 16.0).abs() < 0.05);
    }

    #[test]
    fn test_progressive_bar_layout_all_fit() {
        let layout = compute_bar_layout(400.0);
        assert!(!layout.has_overflow());
        assert_eq!(layout.visible_on_bar.len(), 6);
        assert!(layout.overflow_items.is_empty());
    }

    #[test]
    fn test_progressive_bar_layout_gradual_collapse() {
        // Total = 104 + 30 + 30 + 30 + 30 + 38 = 262.
        // At 250px, budget = 222px -> Volume(104)+Loop(30)+Playlist(30)+Open(30) = 194, Aspect(30) doesn't fit (224 > 222)
        let l1 = compute_bar_layout(250.0);
        assert!(l1.has_overflow());
        assert!(l1.visible_on_bar.contains(&ControlItem::Volume));
        assert!(l1.visible_on_bar.contains(&ControlItem::Loop));
        assert!(l1.overflow_items.contains(&ControlItem::Speed));
        assert_eq!(l1.visible_on_bar.len() + l1.overflow_items.len(), 6);

        // At 150px, budget = 122px -> only Volume(104) fits
        let l2 = compute_bar_layout(150.0);
        assert_eq!(l2.visible_on_bar, vec![ControlItem::Volume]);
        assert_eq!(l2.overflow_items.len(), 5);

        // At 80px, budget = 52px -> Loop(30) fits even though Volume(104) didn't!
        let l3 = compute_bar_layout(80.0);
        assert!(l3.overflow_items.contains(&ControlItem::Volume));
        assert!(l3.visible_on_bar.contains(&ControlItem::Loop));
        assert_eq!(l3.visible_on_bar.len() + l3.overflow_items.len(), 6);

        // At 20px -> everything overflows
        let l4 = compute_bar_layout(20.0);
        assert!(l4.visible_on_bar.is_empty());
        assert_eq!(l4.overflow_items.len(), 6);
    }

    #[test]
    fn test_format_time() {
        assert_eq!(format_time(-5.0), "00:00");
        assert_eq!(format_time(0.0), "00:00");
        assert_eq!(format_time(59.9), "00:59");
        assert_eq!(format_time(60.0), "01:00");
        assert_eq!(format_time(3661.0), "1:01:01");
    }

    #[test]
    fn test_is_media_ext() {
        assert!(is_media_ext(Path::new("movie.mp4")));
        assert!(is_media_ext(Path::new("VIDEO.MKV")));
        assert!(is_media_ext(Path::new("clip.WebM")));
        assert!(is_image_ext(Path::new("photo.jpg")));
        assert!(is_image_ext(Path::new("SCREENSHOT.PNG")));
        assert!(is_image_ext(Path::new("pic.webp")));
        assert!(is_media_ext(Path::new("pic.webp")));
        assert!(!is_image_ext(Path::new("movie.mp4")));
        assert!(!is_media_ext(Path::new("notes.txt")));
        assert!(!is_media_ext(Path::new("no_extension")));
    }

    #[test]
    fn test_detect_edge_zone() {
        assert_eq!(detect_edge_zone(2, 2, 600, 400, 10), EdgeZone::TopLeft);
        assert_eq!(detect_edge_zone(595, 2, 600, 400, 10), EdgeZone::TopRight);
        assert_eq!(detect_edge_zone(2, 395, 600, 400, 10), EdgeZone::BottomLeft);
        assert_eq!(detect_edge_zone(595, 395, 600, 400, 10), EdgeZone::BottomRight);
        assert_eq!(detect_edge_zone(300, 200, 600, 400, 10), EdgeZone::None);
    }

    #[test]
    fn test_normalize_drop_path_file_uri_and_utf8() {
        assert_eq!(
            normalize_drop_path("file:///home/randy/My%20Videos/clip%20%231.mp4\n"),
            "/home/randy/My Videos/clip #1.mp4"
        );
        // UTF-8 percent-encoded Spanish characters (ó = %C3%B3)
        assert_eq!(
            normalize_drop_path("file:///home/randy/v%C3%ADdeo.mp4"),
            "/home/randy/vídeo.mp4"
        );
        assert_eq!(
            normalize_drop_path("  /home/randy/plain.mkv  "),
            "/home/randy/plain.mkv"
        );
    }

    #[test]
    fn test_ultrawide_and_tall_window_bounds() {
        // 21:9 ultrawide respects min_h = 200
        let (w, h) = compute_initial_window_size(21.0 / 9.0, 600.0, 220, 200);
        assert_eq!(w, 600);
        assert!(h >= 200 && h <= 600);

        // Extremely tall 1:4 respects min_w = 220
        let (tw, th) = compute_initial_window_size(0.25, 600.0, 220, 200);
        assert_eq!(th, 600);
        assert_eq!(tw, 220);
    }
}
