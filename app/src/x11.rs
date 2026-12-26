//! The window on Linux: an X11 window (XWayland on Wayland desktops) showing frames from the
//! shell's off-screen renderer. goodlookindri-shell only has Cocoa and Win32 windows, so this gives
//! the app the same events there: pointer moves, left-button presses and releases, the wheel, and a
//! tick about every 16 ms. It talks to libX11 directly, so it adds no dependency; building it needs
//! the X11 development files (libx11-dev).
//!
//! The `x11` feature builds it on macOS too, against an X11 server's libraries in /opt/X11, so it
//! can be tried without Linux.

use goodlookindri_shell::{render_offscreen, App, Config, Event};
use std::ffi::{c_char, c_int, c_long, c_uint, c_ulong, c_void, CStr, CString};
use std::time::{Duration, Instant};

type Display = c_void;
type Window = c_ulong;
type Atom = c_ulong;

/// Button and motion events share this layout up to `button` (motion events end with `is_hint`).
#[repr(C)]
#[derive(Clone, Copy)]
#[allow(dead_code)] // Xlib's layout: every field is there, not every one is read.
struct XButtonEvent {
    kind: c_int,
    serial: c_ulong,
    send_event: c_int,
    display: *mut Display,
    window: Window,
    root: Window,
    subwindow: Window,
    time: c_ulong,
    x: c_int,
    y: c_int,
    x_root: c_int,
    y_root: c_int,
    state: c_uint,
    button: c_uint,
    same_screen: c_int,
}

#[repr(C)]
#[derive(Clone, Copy)]
#[allow(dead_code)] // Xlib's layout: every field is there, not every one is read.
struct XConfigureEvent {
    kind: c_int,
    serial: c_ulong,
    send_event: c_int,
    display: *mut Display,
    event: Window,
    window: Window,
    x: c_int,
    y: c_int,
    width: c_int,
    height: c_int,
    border_width: c_int,
    above: Window,
    override_redirect: c_int,
}

#[repr(C)]
#[derive(Clone, Copy)]
#[allow(dead_code)] // Xlib's layout: every field is there, not every one is read.
struct XClientMessageEvent {
    kind: c_int,
    serial: c_ulong,
    send_event: c_int,
    display: *mut Display,
    window: Window,
    message_type: Atom,
    format: c_int,
    data: [c_long; 5],
}

#[repr(C)]
#[allow(dead_code)]
union XEvent {
    kind: c_int,
    button: XButtonEvent,
    configure: XConfigureEvent,
    client: XClientMessageEvent,
    pad: [c_long; 24],
}

/// WM_CLASS: desktops match it to the launcher entry (`StartupWMClass`) for the window's icon.
#[repr(C)]
struct XClassHint {
    res_name: *const c_char,
    res_class: *const c_char,
}

/// The start of Xlib's XImage: enough to take the pixel pointer back before freeing it.
#[repr(C)]
#[allow(dead_code)]
struct XImageHead {
    width: c_int,
    height: c_int,
    xoffset: c_int,
    format: c_int,
    data: *mut c_char,
}

const BUTTON_PRESS: c_int = 4;
const BUTTON_RELEASE: c_int = 5;
const MOTION_NOTIFY: c_int = 6;
const LEAVE_NOTIFY: c_int = 8;
const EXPOSE: c_int = 12;
const CONFIGURE_NOTIFY: c_int = 22;
const CLIENT_MESSAGE: c_int = 33;
const MASK: c_long = (1 << 2) | (1 << 3) | (1 << 5) | (1 << 6) | (1 << 15) | (1 << 17); // press, release, leave, motion, exposure, structure
const Z_PIXMAP: c_int = 2;

#[link(name = "X11")]
extern "C" {
    fn XOpenDisplay(name: *const c_char) -> *mut Display;
    fn XCloseDisplay(d: *mut Display) -> c_int;
    fn XDefaultScreen(d: *mut Display) -> c_int;
    fn XRootWindow(d: *mut Display, screen: c_int) -> Window;
    fn XDefaultVisual(d: *mut Display, screen: c_int) -> *mut c_void;
    fn XDefaultDepth(d: *mut Display, screen: c_int) -> c_int;
    fn XDefaultGC(d: *mut Display, screen: c_int) -> *mut c_void;
    fn XBlackPixel(d: *mut Display, screen: c_int) -> c_ulong;
    fn XCreateSimpleWindow(d: *mut Display, parent: Window, x: c_int, y: c_int, w: c_uint, h: c_uint, border: c_uint, border_colour: c_ulong, background: c_ulong) -> Window;
    fn XStoreName(d: *mut Display, w: Window, name: *const c_char) -> c_int;
    fn XSetClassHint(d: *mut Display, w: Window, hint: *mut XClassHint) -> c_int;
    fn XSelectInput(d: *mut Display, w: Window, mask: c_long) -> c_int;
    fn XMapWindow(d: *mut Display, w: Window) -> c_int;
    fn XInternAtom(d: *mut Display, name: *const c_char, only_if_exists: c_int) -> Atom;
    fn XSetWMProtocols(d: *mut Display, w: Window, protocols: *mut Atom, count: c_int) -> c_int;
    fn XResourceManagerString(d: *mut Display) -> *const c_char;
    fn XPending(d: *mut Display) -> c_int;
    fn XNextEvent(d: *mut Display, e: *mut XEvent) -> c_int;
    fn XCreateImage(d: *mut Display, visual: *mut c_void, depth: c_uint, format: c_int, offset: c_int, data: *mut c_char, w: c_uint, h: c_uint, pad: c_int, bytes_per_line: c_int) -> *mut c_void;
    fn XPutImage(d: *mut Display, drawable: Window, gc: *mut c_void, image: *mut c_void, sx: c_int, sy: c_int, dx: c_int, dy: c_int, w: c_uint, h: c_uint) -> c_int;
    fn XDestroyImage(image: *mut c_void) -> c_int;
    fn XFlush(d: *mut Display) -> c_int;
}

/// The desktop's scale from the `Xft.dpi` resource (96 is 1x), which desktops set for HiDPI.
fn scale_from_resources(resources: &str) -> f32 {
    resources
        .lines()
        .find_map(|l| l.strip_prefix("Xft.dpi:"))
        .and_then(|v| v.trim().parse::<f32>().ok())
        .map(|dpi| (dpi / 96.0).clamp(1.0, 4.0))
        .unwrap_or(1.0)
}

/// The app's event for an X button event, in window points.
fn button_event(kind: c_int, button: c_uint, x: f32, y: f32) -> Option<Event> {
    match (kind, button) {
        (BUTTON_PRESS, 1) => Some(Event::MouseDown { x, y }),
        (BUTTON_RELEASE, 1) => Some(Event::MouseUp { x, y }),
        // Buttons 4 and 5 are the wheel; up scrolls the content back towards its top, which is a negative dy.
        (BUTTON_PRESS, 4) => Some(Event::MouseWheel { x, y, dy: -1.0 }),
        (BUTTON_PRESS, 5) => Some(Event::MouseWheel { x, y, dy: 1.0 }),
        _ => None,
    }
}

/// Opens the window and runs until it closes. Returns the process exit code, as the shell's `run` does.
pub fn run(cfg: Config, mut app: Box<dyn App>) -> i32 {
    // SAFETY: plain Xlib calls on one thread, with the display checked before use; every event is
    // read through the union member its `kind` names.
    unsafe {
        let d = XOpenDisplay(std::ptr::null());
        if d.is_null() {
            eprintln!("ogpm-gui: cannot open the X display (is DISPLAY set?)");
            return 2;
        }
        let screen = XDefaultScreen(d);
        let resources = XResourceManagerString(d);
        let scale = if resources.is_null() { 1.0 } else { scale_from_resources(&CStr::from_ptr(resources).to_string_lossy()) };
        let (mut w, mut h) = ((cfg.width as f32 * scale) as u32, (cfg.height as f32 * scale) as u32);
        let black = XBlackPixel(d, screen);
        let win = XCreateSimpleWindow(d, XRootWindow(d, screen), 0, 0, w, h, 0, black, black);
        let title = CString::new(cfg.title.clone()).unwrap_or_default();
        XStoreName(d, win, title.as_ptr());
        let mut class = XClassHint { res_name: c"ogpm-gui".as_ptr(), res_class: c"opengrid-plugin-manager".as_ptr() };
        XSetClassHint(d, win, &mut class);
        XSelectInput(d, win, MASK);
        let mut close = XInternAtom(d, c"WM_DELETE_WINDOW".as_ptr(), 0);
        XSetWMProtocols(d, win, &mut close, 1);
        XMapWindow(d, win);

        let started = Instant::now();
        let mut last_tick = started;
        let mut frames = 0u32;
        let mut dirty = true;
        let mut event: XEvent = std::mem::zeroed();
        loop {
            while XPending(d) > 0 {
                XNextEvent(d, &mut event);
                let at = |b: &XButtonEvent| (b.x as f32 / scale, b.y as f32 / scale);
                match event.kind {
                    MOTION_NOTIFY => {
                        let (x, y) = at(&event.button);
                        dirty |= app.event(Event::MouseMove { x, y });
                    }
                    // Off the window: nothing is under the pointer any more.
                    LEAVE_NOTIFY => dirty |= app.event(Event::MouseMove { x: -1.0, y: -1.0 }),
                    BUTTON_PRESS | BUTTON_RELEASE => {
                        let (x, y) = at(&event.button);
                        if let Some(e) = button_event(event.kind, event.button.button, x, y) {
                            dirty |= app.event(e);
                        }
                    }
                    CONFIGURE_NOTIFY => {
                        let c = event.configure;
                        if (c.width as u32, c.height as u32) != (w, h) {
                            (w, h) = (c.width.max(1) as u32, c.height.max(1) as u32);
                            dirty = true;
                        }
                    }
                    EXPOSE => dirty = true,
                    CLIENT_MESSAGE if event.client.data[0] as Atom == close => {
                        XCloseDisplay(d);
                        return 0;
                    }
                    _ => {}
                }
            }
            let now = Instant::now();
            if now - last_tick >= Duration::from_millis(16) {
                dirty |= app.event(Event::Tick { dt: (now - last_tick).as_secs_f32() });
                last_tick = now;
            }
            if dirty {
                let mut fb = render_offscreen(app.as_mut(), (w as f32 / scale).round() as u32, (h as f32 / scale).round() as u32, scale);
                // shortcut: assumes a 24- or 32-bit TrueColor visual, which every current desktop uses.
                let image = XCreateImage(d, XDefaultVisual(d, screen), XDefaultDepth(d, screen) as c_uint, Z_PIXMAP, 0, fb.pixels.as_mut_ptr() as *mut c_char, fb.width as c_uint, fb.height as c_uint, 32, 0);
                if !image.is_null() {
                    XPutImage(d, win, XDefaultGC(d, screen), image, 0, 0, 0, 0, fb.width as c_uint, fb.height as c_uint);
                    // The pixels belong to the framebuffer: free only the image record.
                    (*(image as *mut XImageHead)).data = std::ptr::null_mut();
                    XDestroyImage(image);
                    XFlush(d);
                    frames += 1;
                }
                dirty = false;
            }
            if let Some(ms) = cfg.smoke_ms {
                if started.elapsed() >= Duration::from_millis(ms) {
                    println!("smoke {} frames={frames} size={w}x{h} scale={scale}", if frames > 0 { "ok" } else { "FAILED: no frame" });
                    XCloseDisplay(d);
                    return if frames > 0 { 0 } else { 1 };
                }
            }
            std::thread::sleep(Duration::from_millis(4));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_desktop_scale_comes_from_xft_dpi() {
        assert_eq!(scale_from_resources("Xft.antialias:\t1\nXft.dpi:\t192\n"), 2.0);
        assert_eq!(scale_from_resources("Xft.dpi: 96"), 1.0);
        assert_eq!(scale_from_resources(""), 1.0);
    }

    #[test]
    fn the_wheel_and_the_left_button_become_app_events() {
        assert!(matches!(button_event(BUTTON_PRESS, 4, 1.0, 2.0), Some(Event::MouseWheel { dy, .. }) if dy < 0.0));
        assert!(matches!(button_event(BUTTON_PRESS, 5, 1.0, 2.0), Some(Event::MouseWheel { dy, .. }) if dy > 0.0));
        assert!(matches!(button_event(BUTTON_RELEASE, 1, 1.0, 2.0), Some(Event::MouseUp { .. })));
        assert!(button_event(BUTTON_PRESS, 3, 1.0, 2.0).is_none(), "right button is unused");
        assert_eq!(std::mem::size_of::<XEvent>(), 24 * std::mem::size_of::<c_long>(), "Xlib's XEvent size");
    }
}
