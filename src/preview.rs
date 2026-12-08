use std::collections::HashMap;
use std::process::{Command, Stdio};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread;

const MAX_PREVIEW_DIM: f64 = 220.0;
const MAX_CACHE_ENTRIES: usize = 160;

#[derive(Clone)]
pub struct PreviewImage {
    pub width: usize,
    pub height: usize,
    pub rgba: Vec<u8>,
}

struct PreviewRequest {
    path: String,
    bucket: i64,
    time_secs: f64,
    aspect: f64,
}

struct PreviewResult {
    key: (String, i64),
    image: PreviewImage,
}

pub struct PreviewManager {
    tx: Sender<PreviewRequest>,
    rx: Receiver<PreviewResult>,
    cache: HashMap<(String, i64), PreviewImage>,
    pending_key: Option<(String, i64)>,
    current_path: String,
    texture: Option<egui::TextureHandle>,
    texture_key: Option<(String, i64)>,
    wakeup: Arc<Mutex<Option<Box<dyn Fn() + Send + Sync>>>>,
}

impl PreviewManager {
    pub fn new(on_ready: impl Fn() + Send + Sync + 'static) -> Self {
        let (req_tx, req_rx) = mpsc::channel::<PreviewRequest>();
        let (res_tx, res_rx) = mpsc::channel::<PreviewResult>();
        let wakeup: Arc<Mutex<Option<Box<dyn Fn() + Send + Sync>>>> =
            Arc::new(Mutex::new(Some(Box::new(on_ready))));
        let wakeup_clone = Arc::clone(&wakeup);

        thread::spawn(move || {
            while let Ok(mut req) = req_rx.recv() {
                // Coalesce: always skip stale queued hover requests and decode only the latest
                while let Ok(newer) = req_rx.try_recv() {
                    req = newer;
                }
                if let Some(image) = decode_preview_frame(&req.path, req.time_secs, req.aspect) {
                    let _ = res_tx.send(PreviewResult {
                        key: (req.path, req.bucket),
                        image,
                    });
                    if let Ok(guard) = wakeup_clone.lock() {
                        if let Some(cb) = guard.as_ref() {
                            cb();
                        }
                    }
                }
            }
        });

        Self {
            tx: req_tx,
            rx: res_rx,
            cache: HashMap::new(),
            pending_key: None,
            current_path: String::new(),
            texture: None,
            texture_key: None,
            wakeup,
        }
    }

    pub fn set_file(&mut self, path: &str) {
        if self.current_path != path {
            self.current_path = path.to_string();
            self.cache.clear();
            self.pending_key = None;
            self.texture = None;
            self.texture_key = None;
        }
    }

    pub fn poll(&mut self) {
        while let Ok(res) = self.rx.try_recv() {
            if self.cache.len() >= MAX_CACHE_ENTRIES {
                self.cache.clear();
            }
            if self.pending_key.as_ref() == Some(&res.key) {
                self.pending_key = None;
            }
            self.cache.insert(res.key, res.image);
        }
    }

    /// Returns the GPU texture for the hovered timestamp (quantized into buckets),
    /// queuing an async fast keyframe decode if not yet cached.
    pub fn get_or_request(
        &mut self,
        ctx: &egui::Context,
        time_secs: f64,
        duration: f64,
        aspect: f64,
    ) -> Option<&egui::TextureHandle> {
        if self.current_path.is_empty() || duration <= 0.1 {
            return None;
        }

        // Quantize to ~120 buckets across the video (min 0.5s per bucket)
        let step = (duration / 120.0).clamp(0.5, 5.0);
        let bucket = (time_secs / step).round() as i64;
        let bucket_time = (bucket as f64 * step).clamp(0.0, (duration - 0.1).max(0.0));
        let key = (self.current_path.clone(), bucket);

        if let Some(img) = self.cache.get(&key) {
            if self.texture_key.as_ref() != Some(&key) {
                let color_img =
                    egui::ColorImage::from_rgba_unmultiplied([img.width, img.height], &img.rgba);
                let handle = ctx.load_texture(
                    "seek_preview",
                    color_img,
                    egui::TextureOptions::LINEAR,
                );
                self.texture = Some(handle);
                self.texture_key = Some(key);
            }
            return self.texture.as_ref();
        }

        if self.pending_key.as_ref() != Some(&key) {
            self.pending_key = Some(key);
            let _ = self.tx.send(PreviewRequest {
                path: self.current_path.clone(),
                bucket,
                time_secs: bucket_time,
                aspect: if aspect > 0.2 && aspect < 5.0 {
                    aspect
                } else {
                    16.0 / 9.0
                },
            });
        }

        // Show the most recent texture while the new bucket decodes (~20ms) so it never flickers
        self.texture.as_ref()
    }
}

impl Drop for PreviewManager {
    fn drop(&mut self) {
        if let Ok(mut guard) = self.wakeup.lock() {
            *guard = None;
        }
    }
}

fn decode_preview_frame(path: &str, time_secs: f64, aspect: f64) -> Option<PreviewImage> {
    let safe_aspect = if aspect > 0.15 && aspect < 6.0 {
        aspect
    } else {
        16.0 / 9.0
    };
    let (w, h) = if safe_aspect >= 1.0 {
        let w = MAX_PREVIEW_DIM.round() as usize;
        let h = ((MAX_PREVIEW_DIM / safe_aspect).round() as usize).max(64);
        (w & !1, h & !1)
    } else {
        let h = MAX_PREVIEW_DIM.round() as usize;
        let w = ((MAX_PREVIEW_DIM * safe_aspect).round() as usize).max(64);
        (w & !1, h & !1)
    };
    let expected_bytes = w * h * 4;
    let ss = format!("{:.2}", time_secs.max(0.0));
    let scale = format!("scale={w}:{h}");

    let output = Command::new("ffmpeg")
        .args([
            "-hide_banner",
            "-loglevel",
            "error",
            "-ss",
            &ss,
            "-i",
            path,
            "-an",
            "-sn",
            "-frames:v",
            "1",
            "-vf",
            &scale,
            "-f",
            "rawvideo",
            "-pix_fmt",
            "rgba",
            "pipe:1",
        ])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .stdout(Stdio::piped())
        .output()
        .ok()?;

    if output.status.success() && output.stdout.len() >= expected_bytes {
        let mut rgba = output.stdout;
        rgba.truncate(expected_bytes);
        Some(PreviewImage {
            width: w,
            height: h,
            rgba,
        })
    } else {
        None
    }
}
