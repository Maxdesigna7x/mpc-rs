use std::ffi::CStr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use glow::HasContext;
use sdl2::event::{Event, WindowEvent};
use sdl2::keyboard::{Keycode, Mod, Scancode};
use sdl2::mouse::{Cursor, MouseButton, SystemCursor};
use sdl2::sys;
use sdl2::video::{FullscreenType, GLProfile, SwapInterval};

use mpc_rs::layout::{
    compute_initial_window_size, is_image_ext, is_video_or_audio_ext, normalize_drop_path,
};
use mpc_rs::mpv_ffi::MpvPlayer;
use mpc_rs::preview::PreviewManager;
use mpc_rs::ui::{self, draw_hud, OsdKind, OsdToast, PlaybackState};

// --- X11 WM_NORMAL_HINTS PAspect FFI (synced natively by SDL2's XSync backend) ---
#[repr(C)]
#[derive(Default)]
struct XAspect {
    x: libc::c_int,
    y: libc::c_int,
}

#[repr(C)]
#[derive(Default)]
struct XSizeHints {
    flags: libc::c_long,
    x: libc::c_int,
    y: libc::c_int,
    width: libc::c_int,
    height: libc::c_int,
    min_width: libc::c_int,
    min_height: libc::c_int,
    max_width: libc::c_int,
    max_height: libc::c_int,
    width_inc: libc::c_int,
    height_inc: libc::c_int,
    min_aspect: XAspect,
    max_aspect: XAspect,
    base_width: libc::c_int,
    base_height: libc::c_int,
    win_gravity: libc::c_int,
}

const P_ASPECT: libc::c_long = 1 << 7;

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct XSyncValue {
    hi: libc::c_int,
    lo: libc::c_uint,
}

#[repr(C)]
struct XClientMessageEventRaw {
    type_: libc::c_int,
    serial: libc::c_ulong,
    send_event: libc::c_int,
    display: *mut libc::c_void,
    window: libc::c_ulong,
    message_type: libc::c_ulong,
    format: libc::c_int,
    data: [libc::c_long; 5],
}

extern "C" {
    fn XGetWMNormalHints(
        display: *mut libc::c_void,
        w: libc::c_ulong,
        hints_return: *mut XSizeHints,
        supplied_return: *mut libc::c_long,
    ) -> libc::c_int;
    fn XSetWMNormalHints(
        display: *mut libc::c_void,
        w: libc::c_ulong,
        hints: *mut XSizeHints,
    );
    fn XInternAtom(
        display: *mut libc::c_void,
        atom_name: *const libc::c_char,
        only_if_exists: libc::c_int,
    ) -> libc::c_ulong;
    fn XChangeProperty(
        display: *mut libc::c_void,
        w: libc::c_ulong,
        property: libc::c_ulong,
        prop_type: libc::c_ulong,
        format: libc::c_int,
        mode: libc::c_int,
        data: *const libc::c_uchar,
        nelements: libc::c_int,
    ) -> libc::c_int;
    fn XGetWMProtocols(
        display: *mut libc::c_void,
        w: libc::c_ulong,
        protocols_return: *mut *mut libc::c_ulong,
        count_return: *mut libc::c_int,
    ) -> libc::c_int;
    fn XSetWMProtocols(
        display: *mut libc::c_void,
        w: libc::c_ulong,
        protocols: *mut libc::c_ulong,
        count: libc::c_int,
    ) -> libc::c_int;
    fn XSetInputFocus(
        display: *mut libc::c_void,
        focus: libc::c_ulong,
        revert_to: libc::c_int,
        time: libc::c_ulong,
    ) -> libc::c_int;
    fn XDefaultRootWindow(display: *mut libc::c_void) -> libc::c_ulong;
    fn XUngrabPointer(display: *mut libc::c_void, time: libc::c_ulong) -> libc::c_int;
    fn XSendEvent(
        display: *mut libc::c_void,
        w: libc::c_ulong,
        propagate: libc::c_int,
        event_mask: libc::c_long,
        event_send: *mut libc::c_void,
    ) -> libc::c_int;
    fn XFree(data: *mut libc::c_void) -> libc::c_int;
    fn XFlush(display: *mut libc::c_void) -> libc::c_int;

    fn XSyncCreateCounter(display: *mut libc::c_void, initial_value: XSyncValue) -> libc::c_ulong;
    fn XSyncSetCounter(
        display: *mut libc::c_void,
        counter: libc::c_ulong,
        value: XSyncValue,
    ) -> libc::c_int;
    fn XSyncDestroyCounter(display: *mut libc::c_void, counter: libc::c_ulong) -> libc::c_int;
}

struct XSyncState {
    display: *mut libc::c_void,
    counter: libc::c_ulong,
    wm_protocols_atom: libc::c_ulong,
    sync_request_atom: libc::c_ulong,
    user_event_type: u32,
    pending: std::sync::Mutex<Option<XSyncValue>>,
}

impl XSyncState {
    fn setup(
        handles: Option<(*mut libc::c_void, libc::c_ulong)>,
        user_event_type: u32,
    ) -> Option<Box<Self>> {
        let (dpy, win) = handles?;
        unsafe {
            // 1. Explicitly disable compositor unredirect (_NET_WM_BYPASS_COMPOSITOR = 2)
            let bypass_name = std::ffi::CString::new("_NET_WM_BYPASS_COMPOSITOR").unwrap();
            let cardinal_name = std::ffi::CString::new("CARDINAL").unwrap();
            let bypass_atom = XInternAtom(dpy, bypass_name.as_ptr(), 0);
            let cardinal_atom = XInternAtom(dpy, cardinal_name.as_ptr(), 0);
            let bypass_val: libc::c_ulong = 2;
            XChangeProperty(
                dpy,
                win,
                bypass_atom,
                cardinal_atom,
                32,
                0,
                &bypass_val as *const libc::c_ulong as *const libc::c_uchar,
                1,
            );

            // 2. Create XSync counter and advertise _NET_WM_SYNC_REQUEST_COUNTER
            let counter = XSyncCreateCounter(dpy, XSyncValue { hi: 0, lo: 0 });
            if counter == 0 {
                return None;
            }
            let counter_prop_name =
                std::ffi::CString::new("_NET_WM_SYNC_REQUEST_COUNTER").unwrap();
            let counter_prop_atom = XInternAtom(dpy, counter_prop_name.as_ptr(), 0);
            XChangeProperty(
                dpy,
                win,
                counter_prop_atom,
                cardinal_atom,
                32,
                0,
                &counter as *const libc::c_ulong as *const libc::c_uchar,
                1,
            );

            // 3. Append _NET_WM_SYNC_REQUEST to WM_PROTOCOLS
            let wm_protocols_name = std::ffi::CString::new("WM_PROTOCOLS").unwrap();
            let sync_req_name = std::ffi::CString::new("_NET_WM_SYNC_REQUEST").unwrap();
            let wm_protocols_atom = XInternAtom(dpy, wm_protocols_name.as_ptr(), 0);
            let sync_request_atom = XInternAtom(dpy, sync_req_name.as_ptr(), 0);

            let mut existing: *mut libc::c_ulong = std::ptr::null_mut();
            let mut count: libc::c_int = 0;
            let mut protos: Vec<libc::c_ulong> = Vec::new();
            if XGetWMProtocols(dpy, win, &mut existing, &mut count) != 0 && !existing.is_null() {
                let slice = std::slice::from_raw_parts(existing, count as usize);
                protos.extend_from_slice(slice);
                XFree(existing as *mut libc::c_void);
            }
            if !protos.contains(&sync_request_atom) {
                protos.push(sync_request_atom);
                XSetWMProtocols(dpy, win, protos.as_mut_ptr(), protos.len() as libc::c_int);
            }
            XFlush(dpy);

            Some(Box::new(Self {
                display: dpy,
                counter,
                wm_protocols_atom,
                sync_request_atom,
                user_event_type,
                pending: std::sync::Mutex::new(None),
            }))
        }
    }

    fn finish_frame(&self) {
        if let Ok(mut guard) = self.pending.lock() {
            if let Some(val) = guard.take() {
                unsafe {
                    XSyncSetCounter(self.display, self.counter, val);
                    XFlush(self.display);
                }
            }
        }
    }
}

impl Drop for XSyncState {
    fn drop(&mut self) {
        if !self.display.is_null() && self.counter != 0 {
            unsafe {
                XSyncDestroyCounter(self.display, self.counter);
                XFlush(self.display);
            }
        }
    }
}

unsafe extern "C" fn syswm_event_watch(
    userdata: *mut libc::c_void,
    event: *mut sys::SDL_Event,
) -> libc::c_int {
    if userdata.is_null() || event.is_null() {
        return 1;
    }
    if (*event).type_ == sys::SDL_EventType::SDL_SYSWMEVENT as u32 {
        let msg = (*event).syswm.msg;
        if !msg.is_null() && (*msg).subsystem == sys::SDL_SYSWM_TYPE::SDL_SYSWM_X11 {
            let xev_ptr = &(*msg).msg.x11.event as *const _ as *const XClientMessageEventRaw;
            let xev = &*xev_ptr;
            // ClientMessage == 33 in X11
            if xev.type_ == 33 {
                let sync = &*(userdata as *const XSyncState);
                if xev.message_type == sync.wm_protocols_atom
                    && (xev.data[0] as libc::c_ulong) == sync.sync_request_atom
                {
                    let val = XSyncValue {
                        lo: xev.data[2] as libc::c_uint,
                        hi: xev.data[3] as libc::c_int,
                    };
                    if let Ok(mut guard) = sync.pending.lock() {
                        *guard = Some(val);
                    }
                    push_sdl_wakeup(sync.user_event_type);
                }
            }
        }
    }
    1
}

fn get_sdl_x11_handles(window: &sdl2::video::Window) -> Option<(*mut libc::c_void, libc::c_ulong)> {
    unsafe {
        let mut info: sys::SDL_SysWMinfo = std::mem::zeroed();
        info.version.major = sys::SDL_MAJOR_VERSION as u8;
        info.version.minor = sys::SDL_MINOR_VERSION as u8;
        info.version.patch = sys::SDL_PATCHLEVEL as u8;
        if sys::SDL_GetWindowWMInfo(window.raw(), &mut info) == sys::SDL_bool::SDL_TRUE
            && info.subsystem == sys::SDL_SYSWM_TYPE::SDL_SYSWM_X11
        {
            let x11 = info.info.x11;
            if !x11.display.is_null() {
                return Some((x11.display as *mut libc::c_void, x11.window as libc::c_ulong));
            }
        }
    }
    None
}

fn set_x11_aspect_hint(
    handles: Option<(*mut libc::c_void, libc::c_ulong)>,
    aspect: Option<f64>,
) {
    let Some((dpy, win)) = handles else {
        return;
    };
    unsafe {
        let mut hints = XSizeHints::default();
        let mut supplied: libc::c_long = 0;
        XGetWMNormalHints(dpy, win, &mut hints, &mut supplied);
        if let Some(ar) = aspect {
            if ar > 0.1 && ar < 10.0 {
                let num = (ar * 1000.0).round() as libc::c_int;
                let den = 1000 as libc::c_int;
                hints.flags |= P_ASPECT;
                hints.min_aspect = XAspect { x: num, y: den };
                hints.max_aspect = XAspect { x: num, y: den };
            }
        } else {
            hints.flags &= !P_ASPECT;
        }
        XSetWMNormalHints(dpy, win, &mut hints);
        XFlush(dpy);
    }
}

// --- SDL2 HitTest for native frameless edge/corner resize (with SDL2 XSync!) ---
struct HitTestState {
    fullscreen: AtomicBool,
    over_controls: AtomicBool,
}

unsafe extern "C" fn sdl_hit_test(
    win: *mut sys::SDL_Window,
    area: *const sys::SDL_Point,
    data: *mut libc::c_void,
) -> sys::SDL_HitTestResult {
    if win.is_null() || area.is_null() || data.is_null() {
        return sys::SDL_HitTestResult::SDL_HITTEST_NORMAL;
    }
    let state = &*(data as *const HitTestState);
    if state.fullscreen.load(Ordering::Relaxed) || state.over_controls.load(Ordering::Relaxed) {
        return sys::SDL_HitTestResult::SDL_HITTEST_NORMAL;
    }

    let mut w: libc::c_int = 0;
    let mut h: libc::c_int = 0;
    sys::SDL_GetWindowSize(win, &mut w, &mut h);
    let x = (*area).x;
    let y = (*area).y;
    let b = 10;

    let left = x < b;
    let right = x >= w - b;
    let top = y < b;
    let bottom = y >= h - b;

    match (left, right, top, bottom) {
        (true, _, true, _) => sys::SDL_HitTestResult::SDL_HITTEST_RESIZE_TOPLEFT,
        (_, true, true, _) => sys::SDL_HitTestResult::SDL_HITTEST_RESIZE_TOPRIGHT,
        (true, _, _, true) => sys::SDL_HitTestResult::SDL_HITTEST_RESIZE_BOTTOMLEFT,
        (_, true, _, true) => sys::SDL_HitTestResult::SDL_HITTEST_RESIZE_BOTTOMRIGHT,
        (true, _, _, _) => sys::SDL_HitTestResult::SDL_HITTEST_RESIZE_LEFT,
        (_, true, _, _) => sys::SDL_HitTestResult::SDL_HITTEST_RESIZE_RIGHT,
        (_, _, true, _) => sys::SDL_HitTestResult::SDL_HITTEST_RESIZE_TOP,
        (_, _, _, true) => sys::SDL_HitTestResult::SDL_HITTEST_RESIZE_BOTTOM,
        _ => sys::SDL_HitTestResult::SDL_HITTEST_NORMAL,
    }
}

unsafe extern "C" fn mpv_get_proc_address(
    _ctx: *mut libc::c_void,
    name: *const libc::c_char,
) -> *mut libc::c_void {
    if name.is_null() {
        return std::ptr::null_mut();
    }
    sys::SDL_GL_GetProcAddress(name)
}

fn push_sdl_wakeup(user_event_type: u32) {
    unsafe {
        let mut ev: sys::SDL_Event = std::mem::zeroed();
        ev.type_ = user_event_type;
        sys::SDL_PushEvent(&mut ev);
    }
}

fn focus_x11_window(handles: Option<(*mut libc::c_void, libc::c_ulong)>) {
    if let Some((dpy, win)) = handles {
        unsafe {
            // RevertToParent = 2, CurrentTime = 0
            XSetInputFocus(dpy, win, 2, 0);
            XFlush(dpy);
        }
    }
}

/// Hand off window dragging natively to the X11 Window Manager (Mutter) via EWMH `_NET_WM_MOVERESIZE`.
/// Eliminates MotionNotify -> XMoveWindow feedback loops that freeze GNOME/Mutter at screen edges.
fn start_x11_wm_move(
    handles: Option<(*mut libc::c_void, libc::c_ulong)>,
    gx: i32,
    gy: i32,
) -> bool {
    let Some((dpy, win)) = handles else {
        return false;
    };
    unsafe {
        let root = XDefaultRootWindow(dpy);
        let atom_name = std::ffi::CString::new("_NET_WM_MOVERESIZE").unwrap();
        let move_resize_atom = XInternAtom(dpy, atom_name.as_ptr(), 0);
        if move_resize_atom == 0 {
            return false;
        }
        // Release X11's implicit button-press grab so Mutter immediately acquires the drag grab
        XUngrabPointer(dpy, 0);

        #[repr(C)]
        union XEventBuf {
            client: std::mem::ManuallyDrop<XClientMessageEventRaw>,
            pad: [libc::c_long; 24],
        }
        let mut ev = XEventBuf { pad: [0; 24] };
        ev.client = std::mem::ManuallyDrop::new(XClientMessageEventRaw {
            type_: 33, // ClientMessage
            serial: 0,
            send_event: 1,
            display: dpy,
            window: win,
            message_type: move_resize_atom,
            format: 32,
            data: [
                gx as libc::c_long,
                gy as libc::c_long,
                8, // _NET_WM_MOVERESIZE_MOVE
                1, // Button1
                1, // Source: normal application
            ],
        });
        // SubstructureRedirectMask (1 << 20) | SubstructureNotifyMask (1 << 19)
        let mask: libc::c_long = (1 << 20) | (1 << 19);
        XSendEvent(dpy, root, 0, mask, &mut ev as *mut _ as *mut libc::c_void);

        // Notify our own SDL2 window of a synthetic ButtonRelease(1) so SDL2's internal
        // mouse->buttonstate does not stay stuck at PRESSED when Mutter consumes the real release.
        #[repr(C)]
        struct XButtonEventRaw {
            type_: libc::c_int,
            serial: libc::c_ulong,
            send_event: libc::c_int,
            display: *mut libc::c_void,
            window: libc::c_ulong,
            root: libc::c_ulong,
            subwindow: libc::c_ulong,
            time: libc::c_ulong,
            x: libc::c_int,
            y: libc::c_int,
            x_root: libc::c_int,
            y_root: libc::c_int,
            state: libc::c_uint,
            button: libc::c_uint,
            same_screen: libc::c_int,
        }
        #[repr(C)]
        union XBtnBuf {
            btn: std::mem::ManuallyDrop<XButtonEventRaw>,
            pad: [libc::c_long; 24],
        }
        let mut rel = XBtnBuf { pad: [0; 24] };
        rel.btn = std::mem::ManuallyDrop::new(XButtonEventRaw {
            type_: 5, // ButtonRelease
            serial: 0,
            send_event: 1,
            display: dpy,
            window: win,
            root,
            subwindow: 0,
            time: 0,
            x: 0,
            y: 0,
            x_root: gx,
            y_root: gy,
            state: 1 << 8, // Button1Mask
            button: 1,     // Button1
            same_screen: 1,
        });
        // ButtonReleaseMask = 1 << 3
        XSendEvent(dpy, win, 0, 1 << 3, &mut rel as *mut _ as *mut libc::c_void);
        XFlush(dpy);
        true
    }
}

fn scan_folder_playlist(file_path: &str) -> Vec<String> {
    let p = std::path::Path::new(file_path);
    let image_mode = is_image_ext(p);
    let Some(dir) = p.parent() else {
        return vec![file_path.to_string()];
    };
    let mut items: Vec<String> = std::fs::read_dir(dir)
        .ok()
        .into_iter()
        .flatten()
        .filter_map(|e| e.ok().map(|entry| entry.path()))
        .filter(|path| {
            path.is_file()
                && if image_mode {
                    is_image_ext(path)
                } else {
                    is_video_or_audio_ext(path)
                }
        })
        .filter_map(|path| path.to_str().map(|s| s.to_string()))
        .collect();
    items.sort_by_key(|s| s.to_ascii_lowercase());
    if !items.iter().any(|s| s == file_path) {
        items.insert(0, file_path.to_string());
    }
    items
}

fn pick_video_file() -> Option<String> {
    rfd::FileDialog::new()
        .add_filter(
            "Video / Imagen / Audio",
            &[
                "mp4", "mkv", "webm", "avi", "mov", "flv", "wmv", "m4v", "ts", "mpg", "mpeg",
                "ogv", "3gp", "png", "jpg", "jpeg", "webp", "gif", "bmp", "tif", "tiff", "avif",
                "mp3", "flac", "wav", "ogg", "m4a",
            ],
        )
        .pick_file()
        .and_then(|f| f.to_str().map(|s| s.to_string()))
}

fn sdl_modifiers(m: Mod) -> egui::Modifiers {
    egui::Modifiers {
        alt: m.intersects(Mod::LALTMOD | Mod::RALTMOD),
        ctrl: m.intersects(Mod::LCTRLMOD | Mod::RCTRLMOD),
        shift: m.intersects(Mod::LSHIFTMOD | Mod::RSHIFTMOD),
        mac_cmd: false,
        command: m.intersects(Mod::LCTRLMOD | Mod::RCTRLMOD),
    }
}

fn sdl_global_mouse() -> (i32, i32) {
    let mut x: libc::c_int = 0;
    let mut y: libc::c_int = 0;
    unsafe {
        sys::SDL_GetGlobalMouseState(&mut x, &mut y);
    }
    (x, y)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum CursorKind {
    Arrow,
    We,
    Ns,
    Nwse,
    Nesw,
}

struct EdgeCursors {
    arrow: Option<Cursor>,
    we: Option<Cursor>,
    ns: Option<Cursor>,
    nwse: Option<Cursor>,
    nesw: Option<Cursor>,
    active: CursorKind,
}

impl EdgeCursors {
    fn new() -> Self {
        Self {
            arrow: Cursor::from_system(SystemCursor::Arrow).ok(),
            we: Cursor::from_system(SystemCursor::SizeWE).ok(),
            ns: Cursor::from_system(SystemCursor::SizeNS).ok(),
            nwse: Cursor::from_system(SystemCursor::SizeNWSE).ok(),
            nesw: Cursor::from_system(SystemCursor::SizeNESW).ok(),
            active: CursorKind::Arrow,
        }
    }

    fn update_for_pos(&mut self, x: i32, y: i32, w: i32, h: i32, enabled: bool) {
        let kind = if !enabled {
            CursorKind::Arrow
        } else {
            let b = 10;
            let left = x < b;
            let right = x >= w - b;
            let top = y < b;
            let bottom = y >= h - b;
            match (left, right, top, bottom) {
                (true, _, true, _) | (_, true, _, true) => CursorKind::Nwse,
                (_, true, true, _) | (true, _, _, true) => CursorKind::Nesw,
                (true, _, _, _) | (_, true, _, _) => CursorKind::We,
                (_, _, true, _) | (_, _, _, true) => CursorKind::Ns,
                _ => CursorKind::Arrow,
            }
        };
        if kind != self.active {
            self.active = kind;
            let cur = match kind {
                CursorKind::Arrow => &self.arrow,
                CursorKind::We => &self.we,
                CursorKind::Ns => &self.ns,
                CursorKind::Nwse => &self.nwse,
                CursorKind::Nesw => &self.nesw,
            };
            if let Some(c) = cur {
                c.set();
            }
        }
    }
}

fn main() {
    let initial_file = std::env::args().nth(1);

    // Prevent GNOME/Mutter from bypassing the compositor on frameless GL windows
    sdl2::hint::set("SDL_VIDEO_X11_NET_WM_BYPASS_COMPOSITOR", "0");
    sdl2::hint::set("SDL_VIDEO_MINIMIZE_ON_FOCUS_LOSS", "0");
    // Ensure first click/drag after dropping a file or switching focus is never swallowed
    sdl2::hint::set("SDL_MOUSE_FOCUS_CLICKTHROUGH", "1");

    let sdl = sdl2::init().expect("Failed to initialize SDL2");
    let video = sdl.video().expect("Failed to initialize SDL2 video");

    let gl_attr = video.gl_attr();
    gl_attr.set_context_profile(GLProfile::Core);
    gl_attr.set_context_version(3, 3);
    gl_attr.set_alpha_size(0);
    gl_attr.set_double_buffer(true);

    let mut window = video
        .window("MPC-RS", 600, 400)
        .opengl()
        .borderless()
        .resizable()
        .allow_highdpi()
        .position_centered()
        .build()
        .expect("Failed to create SDL2 window");

    let _ = window.set_minimum_size(220, 200);
    unsafe {
        sys::SDL_SetWindowAlwaysOnTop(window.raw(), sys::SDL_bool::SDL_TRUE);
        sys::SDL_EventState(sys::SDL_EventType::SDL_DROPFILE as u32, sys::SDL_ENABLE as i32);
    }

    let _gl_ctx = window
        .gl_create_context()
        .expect("Failed to create SDL2 OpenGL context");
    window
        .gl_make_current(&_gl_ctx)
        .expect("Failed to make SDL2 OpenGL context current");
    let _ = video.gl_set_swap_interval(SwapInterval::VSync);

    let gl = Arc::new(unsafe {
        glow::Context::from_loader_function(|s| video.gl_get_proc_address(s) as *const _)
    });

    let x11_handles = get_sdl_x11_handles(&window);
    let user_event_type = unsafe { sys::SDL_RegisterEvents(1) };

    // Setup real X11 _NET_WM_SYNC_REQUEST (XSync) + _NET_WM_BYPASS_COMPOSITOR=2 (same protocol as Chrome PiP & Qt/GTK!)
    let sync_state_ptr: *mut XSyncState = match XSyncState::setup(x11_handles, user_event_type) {
        Some(b) => {
            let ptr = Box::into_raw(b);
            unsafe {
                sys::SDL_EventState(sys::SDL_EventType::SDL_SYSWMEVENT as u32, sys::SDL_ENABLE as i32);
                sys::SDL_AddEventWatch(Some(syswm_event_watch), ptr as *mut libc::c_void);
            }
            ptr
        }
        None => std::ptr::null_mut(),
    };

    // Register native SDL2 HitTest for frameless edge/corner resize (now synchronized by XSync!)
    let hit_state = Box::new(HitTestState {
        fullscreen: AtomicBool::new(false),
        over_controls: AtomicBool::new(false),
    });
    let hit_state_ptr = Box::into_raw(hit_state);
    unsafe {
        sys::SDL_SetWindowHitTest(
            window.raw(),
            Some(sdl_hit_test),
            hit_state_ptr as *mut libc::c_void,
        );
    }

    let egui_ctx = egui::Context::default();
    let mut egui_glow = egui_glow::Painter::new(Arc::clone(&gl), "", None, false)
        .expect("Failed to create egui_glow painter");

    let mut mpv = MpvPlayer::new().expect("Failed to create libmpv instance");
    mpv.init_gl(
        mpv_get_proc_address,
        std::ptr::null_mut(),
        x11_handles.map(|(dpy, _)| dpy),
    )
    .expect("Failed to initialize libmpv OpenGL render context");

    mpv.set_update_callback(move || {
        push_sdl_wakeup(user_event_type);
    });

    let mut preview = PreviewManager::new(move || {
        push_sdl_wakeup(user_event_type);
    });

    let mut state = PlaybackState {
        has_file: false,
        is_image: false,
        current_path: String::new(),
        title: String::new(),
        paused: false,
        time_pos: 0.0,
        duration: 0.0,
        volume: 100.0,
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
        playlist: Vec::new(),
    };

    let mut always_on_top = true;
    let mut is_scrubbing = false;
    let mut controls_always_hidden = false;
    let mut cursor_inside = false;
    let mut last_mouse_move = Instant::now() - Duration::from_secs(5);
    let mut pending_single_click: Option<Instant> = None;
    let mut pointer_over_controls = false;
    let mut osd: Option<OsdToast> = None;
    let mut initial_aspect_snapped = false;
    let mut window_positioned_once = false;
    let mut eof_handled = false;
    let mut edge_cursors = EdgeCursors::new();

    // Non-blocking background folder playlist scanner
    let (scan_tx, scan_req_rx) = std::sync::mpsc::channel::<String>();
    let (scan_res_tx, scan_rx) = std::sync::mpsc::channel::<(String, Vec<String>)>();
    std::thread::spawn(move || {
        while let Ok(mut path) = scan_req_rx.recv() {
            while let Ok(newer) = scan_req_rx.try_recv() {
                path = newer;
            }
            let items = scan_folder_playlist(&path);
            let _ = scan_res_tx.send((path, items));
            push_sdl_wakeup(user_event_type);
        }
    });

    // Hold-click + drag window movement state
    let mut drag_move_start: Option<(i32, i32, i32, i32, bool)> = None; // (gx, gy, wx, wy, dragging)

    let open_file = |raw_path: &str,
                     refresh_playlist: bool,
                     mpv: &MpvPlayer,
                     preview: &mut PreviewManager,
                     state: &mut PlaybackState,
                     window: &mut sdl2::video::Window,
                     initial_aspect_snapped: &mut bool,
                     eof_handled: &mut bool,
                     last_mouse_move: &mut Instant| {
        let clean = normalize_drop_path(raw_path);
        let img_mode = is_image_ext(std::path::Path::new(&clean));
        mpv.set_property_str("image-display-duration", "inf");
        mpv.load_file(&clean);
        mpv.set_property_str(
            "loop-file",
            if img_mode || state.loop_mode { "inf" } else { "no" },
        );
        if img_mode {
            preview.set_file("");
        } else {
            preview.set_file(&clean);
        }
        state.has_file = true;
        state.is_image = img_mode;
        state.current_path = clean.clone();
        state.duration = 0.0;
        state.time_pos = 0.0;
        state.scale_x = 1.0;
        state.scale_y = 1.0;
        mpv.reset_video_scale();
        *initial_aspect_snapped = false;
        *eof_handled = false;
        if refresh_playlist || state.playlist.is_empty() {
            state.playlist = vec![clean.clone()];
            let _ = scan_tx.send(clean.clone());
        }
        let name = std::path::Path::new(&clean)
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or(&clean)
            .to_string();
        state.title = name.clone();
        let _ = window.set_title(&format!("{name} — MPC-RS"));
        *last_mouse_move = Instant::now();
    };

    if let Some(path) = initial_file {
        open_file(
            &path,
            true,
            &mpv,
            &mut preview,
            &mut state,
            &mut window,
            &mut initial_aspect_snapped,
            &mut eof_handled,
            &mut last_mouse_move,
        );
    }

    let mut event_pump = sdl.event_pump().expect("Failed to get SDL2 event pump");
    let start_time = Instant::now();
    let debug_events = std::env::var_os("MPC_DEBUG_EVENTS").is_some();
    let mut egui_events: Vec<egui::Event> = Vec::new();
    let mut running = true;

    while running {
        // Wait briefly for SDL/mpv events (8ms when waiting for snappy single-click, 16ms animating, 33ms idle)
        let wait_ms = if pending_single_click.is_some() {
            8
        } else if osd.is_some()
            || (cursor_inside && last_mouse_move.elapsed() < Duration::from_secs(3))
        {
            16
        } else {
            33
        };
        if let Some(first_ev) = event_pump.wait_event_timeout(wait_ms) {
            let mut batch = vec![first_ev];
            while let Some(ev) = event_pump.poll_event() {
                batch.push(ev);
            }

            for ev in batch {
                if debug_events {
                    match &ev {
                        Event::MouseButtonDown { mouse_btn, x, y, .. } => {
                            eprintln!("[MPC_E2E] DOWN {:?} ({x},{y}) over_ctrl={pointer_over_controls}", mouse_btn);
                        }
                        Event::MouseButtonUp { mouse_btn, x, y, .. } => {
                            eprintln!("[MPC_E2E] UP {:?} ({x},{y}) drag_start={:?}", mouse_btn, drag_move_start.is_some());
                        }
                        Event::Window { win_event, .. } => {
                            eprintln!("[MPC_E2E] WIN {:?}", win_event);
                        }
                        _ => {}
                    }
                }
                let mods = sdl_modifiers(sdl.keyboard().mod_state());
                match ev {
                    Event::Quit { .. } => {
                        running = false;
                    }
                    Event::Window { win_event, .. } => match win_event {
                        WindowEvent::Enter | WindowEvent::FocusGained | WindowEvent::Moved(_, _) => {
                            let (gx, gy) = sdl_global_mouse();
                            let (wx, wy) = window.position();
                            let (ww, wh) = window.size();
                            let lx = gx - wx;
                            let ly = gy - wy;
                            if lx >= 0 && ly >= 0 && lx < ww as i32 && ly < wh as i32 {
                                cursor_inside = true;
                                last_mouse_move = Instant::now();
                                egui_events.push(egui::Event::PointerMoved(egui::pos2(
                                    lx as f32, ly as f32,
                                )));
                            } else if matches!(win_event, WindowEvent::Enter) {
                                cursor_inside = true;
                                last_mouse_move = Instant::now();
                            }
                        }
                        WindowEvent::Leave => {
                            cursor_inside = false;
                            pointer_over_controls = false;
                            drag_move_start = None;
                            edge_cursors.update_for_pos(0, 0, 100, 100, false);
                            egui_events.push(egui::Event::PointerGone);
                        }
                        WindowEvent::Close => {
                            running = false;
                        }
                        _ => {}
                    },
                    Event::MouseMotion { x, y, .. } => {
                        cursor_inside = true;
                        last_mouse_move = Instant::now();

                        // Update resize cursor arrows when hovering near frameless edges/corners
                        let (cw, ch) = window.size();
                        edge_cursors.update_for_pos(
                            x,
                            y,
                            cw as i32,
                            ch as i32,
                            !state.fullscreen
                                && !pointer_over_controls
                                && !is_scrubbing
                                && drag_move_start.is_none(),
                        );

                        if let Some((gx0, gy0, wx0, wy0, dragging)) = drag_move_start {
                            let (gx, gy) = sdl_global_mouse();
                            let dist = ((gx - gx0) as f64).hypot((gy - gy0) as f64);
                            if dragging || dist > 4.0 {
                                pending_single_click = None;
                                if !state.fullscreen {
                                    if start_x11_wm_move(x11_handles, gx, gy) {
                                        // Native WM now owns the drag smoothly (no edge-freeze!)
                                        // Release egui's Primary button state immediately since Mutter consumes ButtonRelease
                                        drag_move_start = None;
                                        egui_events.push(egui::Event::PointerButton {
                                            pos: egui::pos2(x as f32, y as f32),
                                            button: egui::PointerButton::Primary,
                                            pressed: false,
                                            modifiers: mods,
                                        });
                                    } else {
                                        drag_move_start = Some((gx0, gy0, wx0, wy0, true));
                                        window.set_position(
                                            sdl2::video::WindowPos::Positioned(wx0 + (gx - gx0)),
                                            sdl2::video::WindowPos::Positioned(wy0 + (gy - gy0)),
                                        );
                                    }
                                } else {
                                    drag_move_start = None;
                                }
                            }
                        }

                        egui_events.push(egui::Event::PointerMoved(egui::pos2(x as f32, y as f32)));
                    }
                    Event::MouseButtonDown {
                        mouse_btn, x, y, ..
                    } => {
                        cursor_inside = true;
                        last_mouse_move = Instant::now();
                        if mouse_btn == MouseButton::Left {
                            egui_events.push(egui::Event::PointerButton {
                                pos: egui::pos2(x as f32, y as f32),
                                button: egui::PointerButton::Primary,
                                pressed: true,
                                modifiers: mods,
                            });
                            if !pointer_over_controls && !is_scrubbing {
                                let (gx, gy) = sdl_global_mouse();
                                let (wx, wy) = window.position();
                                drag_move_start = Some((gx, gy, wx, wy, false));
                            }
                        }
                    }
                    Event::MouseButtonUp {
                        mouse_btn, x, y, ..
                    } => {
                        if mouse_btn == MouseButton::Left {
                            egui_events.push(egui::Event::PointerButton {
                                pos: egui::pos2(x as f32, y as f32),
                                button: egui::PointerButton::Primary,
                                pressed: false,
                                modifiers: mods,
                            });
                            if let Some((_, _, _, _, was_dragging)) = drag_move_start.take() {
                                if !was_dragging && !pointer_over_controls && state.has_file {
                                    if pending_single_click.take().is_some() {
                                        // Second click within 220ms -> Fullscreen ONLY (never toggles pause!)
                                        toggle_fullscreen(
                                            &mut window,
                                            &mut state,
                                            x11_handles,
                                            always_on_top,
                                        );
                                    } else {
                                        pending_single_click = Some(Instant::now());
                                    }
                                }
                            }
                        }
                    }
                    Event::MouseWheel { x, y, .. } => {
                        if pointer_over_controls {
                            egui_events.push(egui::Event::MouseWheel {
                                unit: egui::MouseWheelUnit::Line,
                                delta: egui::vec2(x as f32, y as f32),
                                modifiers: mods,
                            });
                        } else if state.has_file {
                            let new_vol = (state.volume + (y as f64) * 5.0).clamp(0.0, 150.0);
                            mpv.set_volume(new_vol);
                            mpv.set_property_str("mute", "no");
                            state.volume = new_vol;
                            state.muted = false;
                            osd = Some(OsdToast::new(OsdKind::Volume {
                                volume: new_vol,
                                muted: false,
                            }));
                        }
                    }
                    Event::DropFile { filename, .. } => {
                        open_file(
                            &filename,
                            true,
                            &mpv,
                            &mut preview,
                            &mut state,
                            &mut window,
                            &mut initial_aspect_snapped,
                            &mut eof_handled,
                            &mut last_mouse_move,
                        );
                        // Keep controls immediately responsive and claim X11 focus so the very first click/drag works
                        window.raise();
                        focus_x11_window(x11_handles);
                        cursor_inside = true;
                        pointer_over_controls = false;
                        drag_move_start = None;
                        pending_single_click = None;
                        last_mouse_move = Instant::now();
                    }
                    Event::KeyDown {
                        keycode,
                        scancode,
                        keymod,
                        ..
                    } => {
                        // Physical scancodes for Numpad 8/4/6/2/5 and top-row 1/2
                        match scancode {
                            Some(Scancode::Num1) => {
                                controls_always_hidden = true;
                                osd = Some(OsdToast::new(OsdKind::Message(
                                    "Controles ocultos (tecla 2 para mostrar)".into(),
                                )));
                                continue;
                            }
                            Some(Scancode::Num2) => {
                                controls_always_hidden = false;
                                last_mouse_move = Instant::now();
                                osd = Some(OsdToast::new(OsdKind::Message(
                                    "Controles visibles (auto-ocultar)".into(),
                                )));
                                continue;
                            }
                            Some(Scancode::Kp8) => {
                                state.scale_y = (state.scale_y + 0.05).clamp(0.2, 4.0);
                                mpv.set_video_scale(state.scale_x, state.scale_y);
                                osd = Some(OsdToast::new(OsdKind::Message(format!(
                                    "Escala: {:.2}x × {:.2}y",
                                    state.scale_x, state.scale_y
                                ))));
                                continue;
                            }
                            Some(Scancode::Kp2) => {
                                state.scale_y = (state.scale_y - 0.05).clamp(0.2, 4.0);
                                mpv.set_video_scale(state.scale_x, state.scale_y);
                                osd = Some(OsdToast::new(OsdKind::Message(format!(
                                    "Escala: {:.2}x × {:.2}y",
                                    state.scale_x, state.scale_y
                                ))));
                                continue;
                            }
                            Some(Scancode::Kp6) => {
                                state.scale_x = (state.scale_x + 0.05).clamp(0.2, 4.0);
                                mpv.set_video_scale(state.scale_x, state.scale_y);
                                osd = Some(OsdToast::new(OsdKind::Message(format!(
                                    "Escala: {:.2}x × {:.2}y",
                                    state.scale_x, state.scale_y
                                ))));
                                continue;
                            }
                            Some(Scancode::Kp4) => {
                                state.scale_x = (state.scale_x - 0.05).clamp(0.2, 4.0);
                                mpv.set_video_scale(state.scale_x, state.scale_y);
                                osd = Some(OsdToast::new(OsdKind::Message(format!(
                                    "Escala: {:.2}x × {:.2}y",
                                    state.scale_x, state.scale_y
                                ))));
                                continue;
                            }
                            Some(Scancode::Kp9) => {
                                state.scale_x = (state.scale_x + 0.05).clamp(0.2, 4.0);
                                state.scale_y = (state.scale_y + 0.05).clamp(0.2, 4.0);
                                mpv.set_video_scale(state.scale_x, state.scale_y);
                                osd = Some(OsdToast::new(OsdKind::Message(format!(
                                    "Escala: {:.2}x × {:.2}y",
                                    state.scale_x, state.scale_y
                                ))));
                                continue;
                            }
                            Some(Scancode::Kp1) => {
                                state.scale_x = (state.scale_x - 0.05).clamp(0.2, 4.0);
                                state.scale_y = (state.scale_y - 0.05).clamp(0.2, 4.0);
                                mpv.set_video_scale(state.scale_x, state.scale_y);
                                osd = Some(OsdToast::new(OsdKind::Message(format!(
                                    "Escala: {:.2}x × {:.2}y",
                                    state.scale_x, state.scale_y
                                ))));
                                continue;
                            }
                            Some(Scancode::Kp5) => {
                                state.scale_x = 1.0;
                                state.scale_y = 1.0;
                                mpv.reset_video_scale();
                                osd = Some(OsdToast::new(OsdKind::Message(
                                    "Escala: 1.00x (Por defecto)".into(),
                                )));
                                continue;
                            }
                            _ => {}
                        }

                        if let Some(kc) = keycode {
                            let shift = keymod.intersects(Mod::LSHIFTMOD | Mod::RSHIFTMOD);
                            match kc {
                                Keycode::Space => {
                                    if state.has_file && !state.is_image {
                                        mpv.toggle_pause();
                                    }
                                }
                                Keycode::Left => {
                                    if state.has_file && state.is_image {
                                        if state.playlist.len() > 1 {
                                            let cur = state
                                                .playlist
                                                .iter()
                                                .position(|p| p == &state.current_path)
                                                .unwrap_or(0);
                                            let prev = if cur == 0 {
                                                state.playlist.len() - 1
                                            } else {
                                                cur - 1
                                            };
                                            let target = state.playlist[prev].clone();
                                            open_file(
                                                &target,
                                                false,
                                                &mpv,
                                                &mut preview,
                                                &mut state,
                                                &mut window,
                                                &mut initial_aspect_snapped,
                                                &mut eof_handled,
                                                &mut last_mouse_move,
                                            );
                                            osd = Some(OsdToast::new(OsdKind::Message(format!(
                                                "{} / {} · {}",
                                                prev + 1,
                                                state.playlist.len(),
                                                state.title
                                            ))));
                                        }
                                    } else if state.has_file {
                                        let step = if shift { -30.0 } else { -5.0 };
                                        let target =
                                            (state.time_pos + step).clamp(0.0, state.duration);
                                        mpv.seek_relative(step);
                                        state.time_pos = target;
                                        osd = Some(OsdToast::new(OsdKind::Timeline {
                                            time_pos: target,
                                            duration: state.duration,
                                            delta: Some(step),
                                        }));
                                    }
                                }
                                Keycode::Right => {
                                    if state.has_file && state.is_image {
                                        if state.playlist.len() > 1 {
                                            let cur = state
                                                .playlist
                                                .iter()
                                                .position(|p| p == &state.current_path)
                                                .unwrap_or(0);
                                            let next = (cur + 1) % state.playlist.len();
                                            let target = state.playlist[next].clone();
                                            open_file(
                                                &target,
                                                false,
                                                &mpv,
                                                &mut preview,
                                                &mut state,
                                                &mut window,
                                                &mut initial_aspect_snapped,
                                                &mut eof_handled,
                                                &mut last_mouse_move,
                                            );
                                            osd = Some(OsdToast::new(OsdKind::Message(format!(
                                                "{} / {} · {}",
                                                next + 1,
                                                state.playlist.len(),
                                                state.title
                                            ))));
                                        }
                                    } else if state.has_file {
                                        let step = if shift { 30.0 } else { 5.0 };
                                        let target =
                                            (state.time_pos + step).clamp(0.0, state.duration);
                                        mpv.seek_relative(step);
                                        state.time_pos = target;
                                        osd = Some(OsdToast::new(OsdKind::Timeline {
                                            time_pos: target,
                                            duration: state.duration,
                                            delta: Some(step),
                                        }));
                                    }
                                }
                                Keycode::Up => {
                                    let new_vol = (state.volume + 5.0).clamp(0.0, 150.0);
                                    mpv.set_volume(new_vol);
                                    mpv.set_property_str("mute", "no");
                                    state.volume = new_vol;
                                    state.muted = false;
                                    osd = Some(OsdToast::new(OsdKind::Volume {
                                        volume: new_vol,
                                        muted: false,
                                    }));
                                }
                                Keycode::Down => {
                                    let new_vol = (state.volume - 5.0).clamp(0.0, 150.0);
                                    mpv.set_volume(new_vol);
                                    mpv.set_property_str("mute", "no");
                                    state.volume = new_vol;
                                    state.muted = false;
                                    osd = Some(OsdToast::new(OsdKind::Volume {
                                        volume: new_vol,
                                        muted: false,
                                    }));
                                }
                                Keycode::Escape => {
                                    if state.fullscreen {
                                        toggle_fullscreen(
                                            &mut window,
                                            &mut state,
                                            x11_handles,
                                            always_on_top,
                                        );
                                    }
                                }
                                Keycode::F | Keycode::Return | Keycode::KpEnter => {
                                    toggle_fullscreen(
                                        &mut window,
                                        &mut state,
                                        x11_handles,
                                        always_on_top,
                                    );
                                }
                                Keycode::T => {
                                    always_on_top = !always_on_top;
                                    unsafe {
                                        sys::SDL_SetWindowAlwaysOnTop(
                                            window.raw(),
                                            if always_on_top || state.fullscreen {
                                                sys::SDL_bool::SDL_TRUE
                                            } else {
                                                sys::SDL_bool::SDL_FALSE
                                            },
                                        );
                                    }
                                    osd = Some(OsdToast::new(OsdKind::Message(if always_on_top {
                                        "Siempre encima: ON".into()
                                    } else {
                                        "Siempre encima: OFF".into()
                                    })));
                                }
                                Keycode::A => {
                                    toggle_aspect_lock(
                                        &mut window,
                                        &mut state,
                                        x11_handles,
                                        &mut osd,
                                    );
                                }
                                Keycode::M => {
                                    mpv.toggle_mute();
                                    let new_muted = !state.muted;
                                    state.muted = new_muted;
                                    osd = Some(OsdToast::new(OsdKind::Volume {
                                        volume: state.volume,
                                        muted: new_muted,
                                    }));
                                }
                                Keycode::L => {
                                    state.show_playlist = !state.show_playlist;
                                }
                                Keycode::O => {
                                    if let Some(p) = pick_video_file() {
                                        open_file(
                                            &p,
                                            true,
                                            &mpv,
                                            &mut preview,
                                            &mut state,
                                            &mut window,
                                            &mut initial_aspect_snapped,
                                            &mut eof_handled,
                                            &mut last_mouse_move,
                                        );
                                    }
                                }
                                _ => {}
                            }
                        }
                    }
                    _ => {}
                }
            }
        }

        if !running {
            break;
        }

        // Fire single-click Play/Pause after 145ms so it feels snappy while fast double-click still triggers Fullscreen cleanly
        if let Some(clicked_at) = pending_single_click {
            if clicked_at.elapsed() >= Duration::from_millis(145) {
                pending_single_click = None;
                if state.has_file && !state.is_image {
                    if debug_events {
                        eprintln!("[MPC_E2E] TOGGLE_PAUSE");
                    }
                    mpv.toggle_pause();
                }
            }
        }

        // Apply completed background folder playlist scans without blocking UI
        while let Ok((for_path, items)) = scan_rx.try_recv() {
            if state.current_path == for_path {
                state.playlist = items;
            }
        }

        mpv.drain_events();
        preview.poll();

        if state.has_file {
            if let Some(t) = mpv.get_double("time-pos") {
                state.time_pos = t;
            }
            if let Some(d) = mpv.get_double("duration") {
                if d > 0.0 {
                    state.duration = d;
                }
            }
            if let Some(p) = mpv.get_flag("pause") {
                state.paused = p;
            }
            if let Some(v) = mpv.get_double("volume") {
                state.volume = v;
            }
            if let Some(m) = mpv.get_flag("mute") {
                state.muted = m;
            }
            if let Some(sp) = mpv.get_double("speed") {
                state.speed = sp;
            }
            // Auto-advance to next video in folder playlist on EOF when loop_mode is OFF
            if !state.loop_mode && state.playlist.len() > 1 {
                let eof = mpv.get_flag("eof-reached").unwrap_or(false);
                if eof && !eof_handled {
                    eof_handled = true;
                    if let Some(cur_idx) =
                        state.playlist.iter().position(|p| p == &state.current_path)
                    {
                        let next_idx = (cur_idx + 1) % state.playlist.len();
                        let next_path = state.playlist[next_idx].clone();
                        open_file(
                            &next_path,
                            false,
                            &mpv,
                            &mut preview,
                            &mut state,
                            &mut window,
                            &mut initial_aspect_snapped,
                            &mut eof_handled,
                            &mut last_mouse_move,
                        );
                    }
                } else if !eof {
                    eof_handled = false;
                }
            }
            if let Some(ar) = mpv.get_double("video-params/aspect") {
                if ar > 0.1 {
                    state.aspect = ar;
                    if !state.is_image && state.duration > 2.0 {
                        preview.prewarm(state.duration, ar);
                    }
                    if !initial_aspect_snapped && !state.fullscreen {
                        initial_aspect_snapped = true;
                        if state.lock_aspect {
                            set_x11_aspect_hint(x11_handles, Some(ar));
                        }
                        let (tw, th) = compute_initial_window_size(ar, 600.0, 220, 200);
                        let _ = window.set_size(tw, th);
                        // Center ONLY on the very first opened file; on drag-drop / next video keep current position
                        if !window_positioned_once {
                            window_positioned_once = true;
                            window.set_position(
                                sdl2::video::WindowPos::Centered,
                                sdl2::video::WindowPos::Centered,
                            );
                        }
                    }
                }
            }
        }

        if let Some(toast) = osd.as_ref() {
            if toast.alpha() <= 0.0 {
                osd = None;
            }
        }

        let (win_w, win_h) = window.size();
        let (draw_w, draw_h) = window.drawable_size();
        if draw_w == 0 || draw_h == 0 {
            continue;
        }
        let ppp = (draw_w as f32 / win_w.max(1) as f32).max(1.0);

        let hover_active = cursor_inside
            && (pointer_over_controls || last_mouse_move.elapsed() < Duration::from_millis(2400));
        let show_controls = !controls_always_hidden && (!state.has_file || hover_active);
        let show_close = !state.has_file || hover_active;

        let raw_input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(win_w as f32, win_h as f32),
            )),
            time: Some(start_time.elapsed().as_secs_f64()),
            events: std::mem::take(&mut egui_events),
            ..Default::default()
        };

        let mut actions = ui::UiActions::default();
        let full_output = egui_ctx.run(raw_input, |ctx| {
            actions = draw_hud(
                ctx,
                &state,
                &mut preview,
                show_controls,
                show_close,
                osd.as_ref(),
                &mut is_scrubbing,
            );
        });
        pointer_over_controls = actions.pointer_over_controls;

        // Sync HitTest atomic flags
        unsafe {
            (*hit_state_ptr)
                .fullscreen
                .store(state.fullscreen, Ordering::Relaxed);
            (*hit_state_ptr)
                .over_controls
                .store(pointer_over_controls || is_scrubbing, Ordering::Relaxed);
        }

        // Single-pass GPU render: clear -> libmpv -> egui Liquid Glass HUD -> SDL2 XSync swap!
        unsafe {
            gl.bind_framebuffer(glow::FRAMEBUFFER, None);
            gl.viewport(0, 0, draw_w as i32, draw_h as i32);
            gl.clear_color(0.04, 0.035, 0.035, 1.0);
            gl.clear(glow::COLOR_BUFFER_BIT);
        }

        if state.has_file {
            mpv.render_gl(draw_w as i32, draw_h as i32);
        }

        let primitives = egui_ctx.tessellate(full_output.shapes, ppp);
        egui_glow.paint_and_update_textures(
            [draw_w, draw_h],
            ppp,
            &primitives,
            &full_output.textures_delta,
        );

        window.gl_swap_window();
        if !sync_state_ptr.is_null() {
            unsafe {
                gl.flush();
                (*sync_state_ptr).finish_frame();
            }
        }
        if state.has_file {
            mpv.report_swap();
        }

        // Apply UI actions
        if actions.minimize_window {
            window.minimize();
        }
        if actions.close_window {
            running = false;
        }
        if actions.toggle_pause {
            mpv.toggle_pause();
        }
        if let Some((secs, exact)) = actions.seek_to {
            mpv.seek_absolute(secs, exact);
            state.time_pos = secs;
            osd = Some(OsdToast::new(OsdKind::Timeline {
                time_pos: secs,
                duration: state.duration,
                delta: None,
            }));
        }
        if let Some(delta) = actions.seek_relative {
            let target = (state.time_pos + delta).clamp(0.0, state.duration);
            mpv.seek_relative(delta);
            state.time_pos = target;
            osd = Some(OsdToast::new(OsdKind::Timeline {
                time_pos: target,
                duration: state.duration,
                delta: Some(delta),
            }));
        }
        if let Some(vol) = actions.set_volume {
            mpv.set_volume(vol);
            mpv.set_property_str("mute", "no");
            state.volume = vol;
            state.muted = false;
            osd = Some(OsdToast::new(OsdKind::Volume {
                volume: vol,
                muted: false,
            }));
        }
        if actions.toggle_mute {
            mpv.toggle_mute();
            let new_muted = !state.muted;
            state.muted = new_muted;
            osd = Some(OsdToast::new(OsdKind::Volume {
                volume: state.volume,
                muted: new_muted,
            }));
        }
        if let Some(sp) = actions.set_speed {
            mpv.set_speed(sp);
            state.speed = sp;
            osd = Some(OsdToast::new(OsdKind::Message(format!(
                "Velocidad: {:.2}x",
                sp
            ))));
        }
        if actions.toggle_aspect_lock {
            toggle_aspect_lock(&mut window, &mut state, x11_handles, &mut osd);
        }
        if actions.toggle_loop {
            state.loop_mode = !state.loop_mode;
            mpv.set_property_str("loop-file", if state.loop_mode { "inf" } else { "no" });
            let msg = if state.loop_mode {
                "Modo: Repetir video"
            } else {
                "Modo: Siguiente en lista"
            };
            osd = Some(OsdToast::new(OsdKind::Message(msg.to_string())));
        }
        if actions.toggle_playlist {
            state.show_playlist = !state.show_playlist;
        }
        if actions.toggle_overflow_menu {
            state.show_overflow_menu = !state.show_overflow_menu;
        }
        if let Some(idx) = actions.play_index {
            if let Some(target) = state.playlist.get(idx).cloned() {
                open_file(
                    &target,
                    false,
                    &mpv,
                    &mut preview,
                    &mut state,
                    &mut window,
                    &mut initial_aspect_snapped,
                    &mut eof_handled,
                    &mut last_mouse_move,
                );
            }
        }
        if actions.toggle_fullscreen {
            toggle_fullscreen(&mut window, &mut state, x11_handles, always_on_top);
        }
        if actions.open_file_dialog {
            if let Some(p) = pick_video_file() {
                open_file(
                    &p,
                    true,
                    &mpv,
                    &mut preview,
                    &mut state,
                    &mut window,
                    &mut initial_aspect_snapped,
                    &mut eof_handled,
                    &mut last_mouse_move,
                );
            }
        }
    }

    egui_glow.destroy();
    unsafe {
        if !sync_state_ptr.is_null() {
            sys::SDL_DelEventWatch(Some(syswm_event_watch), sync_state_ptr as *mut libc::c_void);
            drop(Box::from_raw(sync_state_ptr));
        }
        sys::SDL_SetWindowHitTest(window.raw(), None, std::ptr::null_mut());
        drop(Box::from_raw(hit_state_ptr));
    }
    let _ = CStr::from_bytes_with_nul(b"\0");
}

fn toggle_aspect_lock(
    window: &mut sdl2::video::Window,
    state: &mut PlaybackState,
    x11_handles: Option<(*mut libc::c_void, libc::c_ulong)>,
    osd: &mut Option<OsdToast>,
) {
    state.lock_aspect = !state.lock_aspect;
    let msg = if state.lock_aspect {
        "Aspect ratio: Bloqueado"
    } else {
        "Aspect ratio: Libre"
    };
    *osd = Some(OsdToast::new(OsdKind::Message(msg.to_string())));
    if state.lock_aspect && !state.fullscreen && state.has_file && state.aspect > 0.1 {
        set_x11_aspect_hint(x11_handles, Some(state.aspect));
        let (cw, ch) = window.size();
        let th = ((cw as f64) / state.aspect).round().max(200.0) as u32;
        if (ch as i32 - th as i32).abs() > 2 {
            let _ = window.set_size(cw, th);
        }
    } else {
        set_x11_aspect_hint(x11_handles, None);
    }
}

fn toggle_fullscreen(
    window: &mut sdl2::video::Window,
    state: &mut PlaybackState,
    x11_handles: Option<(*mut libc::c_void, libc::c_ulong)>,
    always_on_top: bool,
) {
    // Save exact global mouse position before fullscreen transition so SDL2/WM never warps it
    let (gx, gy) = sdl_global_mouse();

    if state.fullscreen {
        let _ = window.set_fullscreen(FullscreenType::Off);
        unsafe {
            sys::SDL_SetWindowAlwaysOnTop(
                window.raw(),
                if always_on_top {
                    sys::SDL_bool::SDL_TRUE
                } else {
                    sys::SDL_bool::SDL_FALSE
                },
            );
        }
        state.fullscreen = false;
        if state.lock_aspect && state.has_file && state.aspect > 0.1 {
            set_x11_aspect_hint(x11_handles, Some(state.aspect));
        }
    } else {
        set_x11_aspect_hint(x11_handles, None);
        let _ = window.set_fullscreen(FullscreenType::Desktop);
        unsafe {
            sys::SDL_SetWindowAlwaysOnTop(window.raw(), sys::SDL_bool::SDL_TRUE);
        }
        window.raise();
        state.fullscreen = true;
    }

    // Restore global mouse position if the WM/SDL warped it during fullscreen switch
    let (nx, ny) = sdl_global_mouse();
    if (nx - gx).abs() > 2 || (ny - gy).abs() > 2 {
        unsafe {
            sys::SDL_WarpMouseGlobal(gx, gy);
        }
    }
}
