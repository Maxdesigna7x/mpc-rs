use libc::{c_char, c_double, c_int, c_void};
use std::ffi::CString;
use std::ptr;

#[repr(C)]
pub struct MpvHandle {
    _private: [u8; 0],
}

#[repr(C)]
pub struct MpvRenderContext {
    _private: [u8; 0],
}

#[repr(C)]
pub struct MpvRenderParam {
    pub param_type: c_int,
    pub data: *mut c_void,
}

#[repr(C)]
pub struct MpvOpenglInitParams {
    pub get_proc_address:
        Option<unsafe extern "C" fn(ctx: *mut c_void, name: *const c_char) -> *mut c_void>,
    pub get_proc_address_ctx: *mut c_void,
}

#[repr(C)]
pub struct MpvOpenglFbo {
    pub fbo: c_int,
    pub w: c_int,
    pub h: c_int,
    pub internal_format: c_int,
}

#[repr(C)]
pub struct MpvEvent {
    pub event_id: c_int,
    pub error: c_int,
    pub reply_userdata: u64,
    pub data: *mut c_void,
}

pub const MPV_FORMAT_FLAG: c_int = 3;
pub const MPV_FORMAT_DOUBLE: c_int = 5;

pub const MPV_EVENT_NONE: c_int = 0;
pub const MPV_EVENT_FILE_LOADED: c_int = 8;
pub const MPV_EVENT_SEEK: c_int = 20;
pub const MPV_EVENT_PLAYBACK_RESTART: c_int = 21;

pub const MPV_RENDER_PARAM_INVALID: c_int = 0;
pub const MPV_RENDER_PARAM_API_TYPE: c_int = 1;
pub const MPV_RENDER_PARAM_OPENGL_INIT_PARAMS: c_int = 2;
pub const MPV_RENDER_PARAM_OPENGL_FBO: c_int = 3;
pub const MPV_RENDER_PARAM_FLIP_Y: c_int = 4;
pub const MPV_RENDER_PARAM_X11_DISPLAY: c_int = 8;
pub const MPV_RENDER_PARAM_BLOCK_FOR_TARGET_TIME: c_int = 12;

extern "C" {
    fn mpv_create() -> *mut MpvHandle;
    fn mpv_initialize(ctx: *mut MpvHandle) -> c_int;
    fn mpv_terminate_destroy(ctx: *mut MpvHandle);
    fn mpv_set_option_string(
        ctx: *mut MpvHandle,
        name: *const c_char,
        data: *const c_char,
    ) -> c_int;
    fn mpv_set_property_string(
        ctx: *mut MpvHandle,
        name: *const c_char,
        data: *const c_char,
    ) -> c_int;
    fn mpv_get_property(
        ctx: *mut MpvHandle,
        name: *const c_char,
        format: c_int,
        data: *mut c_void,
    ) -> c_int;
    fn mpv_command(ctx: *mut MpvHandle, args: *const *const c_char) -> c_int;
    fn mpv_command_async(
        ctx: *mut MpvHandle,
        reply_userdata: u64,
        args: *const *const c_char,
    ) -> c_int;
    fn mpv_wait_event(ctx: *mut MpvHandle, timeout: c_double) -> *mut MpvEvent;

    fn mpv_render_context_create(
        res: *mut *mut MpvRenderContext,
        mpv: *mut MpvHandle,
        params: *mut MpvRenderParam,
    ) -> c_int;
    fn mpv_render_context_set_update_callback(
        ctx: *mut MpvRenderContext,
        callback: Option<unsafe extern "C" fn(cb_ctx: *mut c_void)>,
        callback_ctx: *mut c_void,
    );
    fn mpv_render_context_render(
        ctx: *mut MpvRenderContext,
        params: *mut MpvRenderParam,
    ) -> c_int;
    fn mpv_render_context_report_swap(ctx: *mut MpvRenderContext);
    fn mpv_render_context_free(ctx: *mut MpvRenderContext);
}

pub struct MpvPlayer {
    handle: *mut MpvHandle,
    render_ctx: *mut MpvRenderContext,
    wakeup_box: *mut c_void,
    wakeup_drop: Option<unsafe fn(*mut c_void)>,
}

impl MpvPlayer {
    fn configure_common(&self, vo: &str) {
        self.set_option("vo", vo);
        self.set_option("hwdec", "auto-safe");
        self.set_option("keep-open", "yes");
        self.set_option("osc", "no");
        self.set_option("osd-level", "0");
        self.set_option("input-default-bindings", "no");
        self.set_option("input-vo-keyboard", "no");
        self.set_option("video-timing-offset", "0");

        // Instant seek & near-zero-gap loop: keep local video in RAM demuxer cache
        self.set_option("cache", "yes");
        self.set_option("demuxer-seekable-cache", "yes");
        self.set_option("demuxer-max-bytes", "128MiB");
        self.set_option("demuxer-max-back-bytes", "128MiB");
        self.set_option("demuxer-readahead-secs", "20");

        // Stable low-latency audio under concurrent PipeWire/GStreamer streams (avoids mpv 0.37 ao_pipewire stall)
        self.set_option("ao", "pulse,pipewire,alsa");
        self.set_option("audio-buffer", "0.08");
        self.set_option("audio-fallback-to-null", "yes");
        self.set_option("gapless-audio", "yes");
        self.set_option("initial-audio-sync", "no");

        // Fast seeking & decode without deadlock-prone latency hacks
        self.set_option("hr-seek", "no");
        self.set_option("hr-seek-framedrop", "yes");
        self.set_option("vd-lavc-fast", "yes");
    }

    pub fn new() -> Result<Self, String> {
        Self::new_with_vo("libmpv", false)
    }

    pub fn new_headless() -> Result<Self, String> {
        Self::new_with_vo("null", true)
    }

    pub fn new_headless_real_audio() -> Result<Self, String> {
        Self::new_with_vo("null", false)
    }

    fn new_with_vo(vo: &str, silent_audio: bool) -> Result<Self, String> {
        unsafe {
            let c_locale = CString::new("C").unwrap();
            libc::setlocale(libc::LC_NUMERIC, c_locale.as_ptr());

            let handle = mpv_create();
            if handle.is_null() {
                return Err("mpv_create() failed".into());
            }

            let player = Self {
                handle,
                render_ctx: ptr::null_mut(),
                wakeup_box: ptr::null_mut(),
                wakeup_drop: None,
            };

            player.configure_common(vo);
            if silent_audio {
                player.set_option("ao", "null");
            }

            let err = mpv_initialize(handle);
            if err < 0 {
                mpv_terminate_destroy(handle);
                return Err(format!("mpv_initialize() failed with error {err}"));
            }

            Ok(player)
        }
    }

    pub fn init_gl(
        &mut self,
        get_proc_address: unsafe extern "C" fn(*mut c_void, *const c_char) -> *mut c_void,
        proc_ctx: *mut c_void,
        x11_display: Option<*mut c_void>,
    ) -> Result<(), String> {
        unsafe {
            let api_type = CString::new("opengl").unwrap();
            let mut gl_init = MpvOpenglInitParams {
                get_proc_address: Some(get_proc_address),
                get_proc_address_ctx: proc_ctx,
            };

            let mut params = vec![
                MpvRenderParam {
                    param_type: MPV_RENDER_PARAM_API_TYPE,
                    data: api_type.as_ptr() as *mut c_void,
                },
                MpvRenderParam {
                    param_type: MPV_RENDER_PARAM_OPENGL_INIT_PARAMS,
                    data: &mut gl_init as *mut MpvOpenglInitParams as *mut c_void,
                },
            ];

            if let Some(dpy) = x11_display {
                if !dpy.is_null() {
                    params.push(MpvRenderParam {
                        param_type: MPV_RENDER_PARAM_X11_DISPLAY,
                        data: dpy,
                    });
                }
            }

            params.push(MpvRenderParam {
                param_type: MPV_RENDER_PARAM_INVALID,
                data: ptr::null_mut(),
            });

            let mut ctx: *mut MpvRenderContext = ptr::null_mut();
            let err = mpv_render_context_create(&mut ctx, self.handle, params.as_mut_ptr());
            if err < 0 || ctx.is_null() {
                return Err(format!("mpv_render_context_create() failed with error {err}"));
            }
            self.render_ctx = ctx;
            Ok(())
        }
    }

    pub fn set_update_callback<F>(&mut self, callback: F)
    where
        F: Fn() + Send + Sync + 'static,
    {
        unsafe extern "C" fn trampoline<F: Fn() + Send + Sync + 'static>(ctx: *mut c_void) {
            if !ctx.is_null() {
                let f = &*(ctx as *const F);
                f();
            }
        }
        unsafe fn drop_fn<F>(ptr: *mut c_void) {
            drop(Box::from_raw(ptr as *mut F));
        }

        if self.render_ctx.is_null() {
            return;
        }

        let boxed = Box::into_raw(Box::new(callback)) as *mut c_void;
        self.wakeup_box = boxed;
        self.wakeup_drop = Some(drop_fn::<F>);

        unsafe {
            mpv_render_context_set_update_callback(
                self.render_ctx,
                Some(trampoline::<F>),
                boxed,
            );
        }
    }

    pub fn render_gl(&self, width: i32, height: i32) {
        if self.render_ctx.is_null() || width <= 0 || height <= 0 {
            return;
        }
        unsafe {
            let mut fbo = MpvOpenglFbo {
                fbo: 0,
                w: width,
                h: height,
                internal_format: 0,
            };
            let mut flip_y: c_int = 1;
            let mut block_for_target_time: c_int = 0;

            let mut params = [
                MpvRenderParam {
                    param_type: MPV_RENDER_PARAM_OPENGL_FBO,
                    data: &mut fbo as *mut MpvOpenglFbo as *mut c_void,
                },
                MpvRenderParam {
                    param_type: MPV_RENDER_PARAM_FLIP_Y,
                    data: &mut flip_y as *mut c_int as *mut c_void,
                },
                MpvRenderParam {
                    param_type: MPV_RENDER_PARAM_BLOCK_FOR_TARGET_TIME,
                    data: &mut block_for_target_time as *mut c_int as *mut c_void,
                },
                MpvRenderParam {
                    param_type: MPV_RENDER_PARAM_INVALID,
                    data: ptr::null_mut(),
                },
            ];
            mpv_render_context_render(self.render_ctx, params.as_mut_ptr());
        }
    }

    pub fn report_swap(&self) {
        if !self.render_ctx.is_null() {
            unsafe {
                mpv_render_context_report_swap(self.render_ctx);
            }
        }
    }

    pub fn drain_events(&self) {
        unsafe {
            loop {
                let ev = mpv_wait_event(self.handle, 0.0);
                if ev.is_null() || (*ev).event_id == 0 {
                    break;
                }
            }
        }
    }

    pub fn wait_event_id(&self, timeout_secs: f64) -> i32 {
        unsafe {
            let ev = mpv_wait_event(self.handle, timeout_secs);
            if ev.is_null() {
                0
            } else {
                (*ev).event_id
            }
        }
    }

    pub fn set_option(&self, name: &str, val: &str) {
        if let (Ok(n), Ok(v)) = (CString::new(name), CString::new(val)) {
            unsafe {
                mpv_set_option_string(self.handle, n.as_ptr(), v.as_ptr());
            }
        }
    }

    pub fn set_property_str(&self, name: &str, val: &str) {
        if let (Ok(n), Ok(v)) = (CString::new(name), CString::new(val)) {
            unsafe {
                mpv_set_property_string(self.handle, n.as_ptr(), v.as_ptr());
            }
        }
    }

    pub fn command(&self, args: &[&str]) {
        let cstrings: Vec<CString> = args
            .iter()
            .filter_map(|s| CString::new(*s).ok())
            .collect();
        let mut ptrs: Vec<*const c_char> = cstrings.iter().map(|s| s.as_ptr()).collect();
        ptrs.push(ptr::null());
        unsafe {
            mpv_command(self.handle, ptrs.as_ptr());
        }
    }

    pub fn command_async(&self, args: &[&str]) {
        let cstrings: Vec<CString> = args
            .iter()
            .filter_map(|s| CString::new(*s).ok())
            .collect();
        let mut ptrs: Vec<*const c_char> = cstrings.iter().map(|s| s.as_ptr()).collect();
        ptrs.push(ptr::null());
        unsafe {
            mpv_command_async(self.handle, 0, ptrs.as_ptr());
        }
    }

    pub fn load_file(&self, path: &str) {
        self.command(&["loadfile", path, "replace"]);
        self.set_property_str("pause", "no");
    }

    pub fn toggle_pause(&self) {
        let paused = self.get_flag("pause").unwrap_or(false);
        self.set_property_str("pause", if paused { "no" } else { "yes" });
    }

    pub fn seek_absolute(&self, secs: f64, exact: bool) {
        let s = format!("{:.3}", secs.max(0.0));
        let mode = if exact {
            "absolute+exact"
        } else {
            "absolute+keyframes"
        };
        self.command_async(&["seek", &s, mode]);
    }

    pub fn seek_relative(&self, delta: f64) {
        let s = format!("{:.2}", delta);
        self.command_async(&["seek", &s, "relative+exact"]);
    }

    pub fn set_volume(&self, vol: f64) {
        let v = format!("{:.0}", vol.clamp(0.0, 150.0));
        self.set_property_str("volume", &v);
    }

    pub fn toggle_mute(&self) {
        let muted = self.get_flag("mute").unwrap_or(false);
        self.set_property_str("mute", if muted { "no" } else { "yes" });
    }

    pub fn set_speed(&self, speed: f64) {
        let s = format!("{:.2}", speed.clamp(0.25, 4.0));
        self.set_property_str("speed", &s);
    }

    pub fn set_video_scale(&self, sx: f64, sy: f64) {
        let x = format!("{:.3}", sx.clamp(0.2, 4.0));
        let y = format!("{:.3}", sy.clamp(0.2, 4.0));
        self.set_property_str("video-scale-x", &x);
        self.set_property_str("video-scale-y", &y);
    }

    pub fn reset_video_scale(&self) {
        self.set_property_str("video-scale-x", "1.0");
        self.set_property_str("video-scale-y", "1.0");
        self.set_property_str("video-zoom", "0.0");
        self.set_property_str("video-pan-x", "0.0");
        self.set_property_str("video-pan-y", "0.0");
    }

    pub fn get_double(&self, name: &str) -> Option<f64> {
        let n = CString::new(name).ok()?;
        let mut val: c_double = 0.0;
        let err = unsafe {
            mpv_get_property(
                self.handle,
                n.as_ptr(),
                MPV_FORMAT_DOUBLE,
                &mut val as *mut c_double as *mut c_void,
            )
        };
        if err >= 0 {
            Some(val)
        } else {
            None
        }
    }

    pub fn get_flag(&self, name: &str) -> Option<bool> {
        let n = CString::new(name).ok()?;
        let mut val: c_int = 0;
        let err = unsafe {
            mpv_get_property(
                self.handle,
                n.as_ptr(),
                MPV_FORMAT_FLAG,
                &mut val as *mut c_int as *mut c_void,
            )
        };
        if err >= 0 {
            Some(val != 0)
        } else {
            None
        }
    }
}

impl Drop for MpvPlayer {
    fn drop(&mut self) {
        unsafe {
            if !self.render_ctx.is_null() {
                mpv_render_context_set_update_callback(self.render_ctx, None, ptr::null_mut());
                mpv_render_context_free(self.render_ctx);
                self.render_ctx = ptr::null_mut();
            }
            if !self.handle.is_null() {
                mpv_terminate_destroy(self.handle);
                self.handle = ptr::null_mut();
            }
            if !self.wakeup_box.is_null() {
                if let Some(drop_fn) = self.wakeup_drop.take() {
                    drop_fn(self.wakeup_box);
                }
                self.wakeup_box = ptr::null_mut();
            }
        }
    }
}
