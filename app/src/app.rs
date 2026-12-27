//! The window, on goodlookindri-shell: a header with the manager's own update, a toolbar with the
//! counts and the bulk actions, plugin cards on the left, the selected plugin's details and buttons
//! on the right, and a status display. Everything is drawn here. The look follows opengrid.studio
//! (navy surfaces, cyan, amber and indigo accents, pill badges) and the plugins' console panels
//! (letter-spaced section labels, LEDs, value windows), with each plugin's screenshot on top.

use crate::handoff::{self, Command};
use crate::model::{ButtonAction, CatalogEntry, Download, InstallState, Latest, Machine, Manager, Plugin};
use crate::tasks::{self, Msg, Target, Work};
use goodlookindri::color::Color;
use goodlookindri::scene::{Cmd, Point, Rect, Scene};
use goodlookindri_shell::text;
use goodlookindri_shell::{App, Config, Event};
use ogpm_manifest::{Status, Version};
use ogpm_scan::Roots;
use ogpm_updater::{Cache, Client};
use std::cell::Cell;
use std::collections::VecDeque;
use std::sync::mpsc::{channel, Receiver};
use std::sync::Arc;

pub const WIDTH: u32 = 960;
pub const HEIGHT: u32 = 750;
const USER_AGENT: &str = concat!("OpenGridPluginManager/", env!("CARGO_PKG_VERSION"));
const DEFAULT_SELF_REPO: &str = "MistaMin/OpenGridPluginManager";
/// Where the plugin list, release notes and installers are published.
const DEFAULT_INDEX: &str = "https://opengrid.studio/ogpm";

/// Text sizes: body, secondary lines, and the letter-spaced capitals of labels and pills.
const TEXT: f32 = 16.0;
const SMALL: f32 = 14.0;
const CAPS: f32 = 11.0;

pub mod id {
    pub const CHECK: u32 = 1;
    pub const ACTION: u32 = 2;
    pub const MANAGER: u32 = 3;
    pub const QUIT: u32 = 4;
    pub const UPDATE_ALL: u32 = 7;
    pub const REMOVE_ALL: u32 = 8;
    pub const REMOVE_ONE: u32 = 9;
    /// The two buttons of the removal question.
    pub const CONFIRM: u32 = 10;
    pub const CANCEL: u32 = 11;
    /// Text accessors: the detail panel, the status line, the manager line and the removal question.
    pub const DETAIL: u32 = 20;
    pub const STATUS: u32 = 21;
    pub const MANAGER_LINE: u32 = 22;
    pub const QUESTION: u32 = 23;
}

/// Where everything sits, in window points. Tests click these positions.
pub mod layout {
    use goodlookindri::scene::Rect;
    pub const HEADER_H: f32 = 84.0;
    pub const MANAGER: Rect = Rect { x: 620.0, y: 16.0, w: 316.0, h: 36.0 };
    pub const CHECK: Rect = Rect { x: 604.0, y: 100.0, w: 140.0, h: 40.0 };
    pub const UPDATE_ALL: Rect = Rect { x: 756.0, y: 100.0, w: 180.0, h: 40.0 };
    pub const LIST: Rect = Rect { x: 24.0, y: 156.0, w: 372.0, h: 466.0 };
    pub const DETAIL: Rect = Rect { x: 412.0, y: 156.0, w: 524.0, h: 466.0 };
    pub const BAR: Rect = Rect { x: 432.0, y: 551.0, w: 484.0, h: 4.0 };
    /// The release notes under the detail banner and the stats: where the notes scroll with the wheel.
    pub const NOTES: Rect = Rect { x: 412.0, y: 396.0, w: 524.0, h: 124.0 };
    pub const ACTION: Rect = Rect { x: 432.0, y: 562.0, w: 284.0, h: 44.0 };
    pub const REMOVE_ONE: Rect = Rect { x: 728.0, y: 562.0, w: 188.0, h: 44.0 };
    pub const STATUS: Rect = Rect { x: 24.0, y: 638.0, w: 640.0, h: 44.0 };
    pub const REMOVE_ALL: Rect = Rect { x: 676.0, y: 638.0, w: 148.0, h: 44.0 };
    pub const QUIT: Rect = Rect { x: 836.0, y: 638.0, w: 100.0, h: 44.0 };
    /// The removal question, over the detail panel. It stays clear of both remove buttons, and
    /// Cancel is its button nearest to them, so a repeated click on one of those never confirms.
    pub const QUESTION: Rect = Rect { x: 432.0, y: 292.0, w: 484.0, h: 236.0 };
    pub const CONFIRM: Rect = Rect { x: 452.0, y: 472.0, w: 264.0, h: 44.0 };
    pub const CANCEL: Rect = Rect { x: 728.0, y: 472.0, w: 168.0, h: 44.0 };
    pub const FOOTER_Y: f32 = 724.0;
    /// Each plugin is one card; a card starts every `CARD_SPAN` points.
    pub const CARD_H: f32 = 64.0;
    pub const CARD_SPAN: f32 = 72.0;
    pub const TREE_TOP: f32 = LIST.y + 8.0;

    /// Centre of plugin card `index` when the list is not scrolled.
    pub fn plugin_row_centre(index: usize) -> (f32, f32) {
        (LIST.x + 60.0, TREE_TOP + CARD_SPAN * index as f32 + CARD_H / 2.0)
    }

    pub fn centre(r: Rect) -> (f32, f32) {
        (r.x + r.w / 2.0, r.y + r.h / 2.0)
    }
}

// The opengrid.studio palette.
const BG: Color = Color(0xff07090d);
const BG_MAIN: Color = Color(0xff0c0f17);
const SURFACE: Color = Color(0xff131823);
const RAISED: Color = Color(0xff1a2232);
const EDGE: Color = Color(0x14ffffff);
const EDGE_STRONG: Color = Color(0x29ffffff);
const INK: Color = Color(0xfff1f5f9);
const MUTED: Color = Color(0xff94a3b8);
const SUBTLE: Color = Color(0xff64748b);
const DARK_INK: Color = Color(0xff06111e);
const CYAN: Color = Color(0xff38bdf8);
const AMBER: Color = Color(0xfff59e0b);
const INDIGO: Color = Color(0xff818cf8);
const GREEN: Color = Color(0xff34d399);
const ROSE: Color = Color(0xfff87171);
/// `text::ellipsize`, but cut between words so the cut never splits one.
fn ellipsize_at_word(text: &str, size: f32, max_w: f32) -> String {
    if text::width(text, size) <= max_w {
        return text.to_string();
    }
    let words: Vec<&str> = text.split_whitespace().collect();
    (1..words.len())
        .rev()
        .map(|n| format!("{}...", words[..n].join(" ")))
        .find(|candidate| text::width(candidate, size) <= max_w)
        .unwrap_or_else(|| "...".to_string())
}

/// One accent per plugin, in list order, so neighbouring cards differ (the plugins' band colours).
const ACCENTS: [Color; 8] = [CYAN, AMBER, INDIGO, GREEN, ROSE, Color(0xfff472b6), Color(0xff2dd4bf), Color(0xfffb923c)];

fn accent(index: usize) -> Color {
    ACCENTS[index % ACCENTS.len()]
}

pub struct GuiApp {
    buttons: Vec<Button>,
    /// The button and the plugin card under the pointer, for their highlight.
    hover: Option<u32>,
    hover_card: Option<usize>,
    plugins: Vec<Plugin>,
    manager: Manager,
    selected: usize,
    status: String,
    machine: Machine,
    rx: Receiver<Msg>,
    work: Option<Work>,
    dry_run: bool,
    /// Pixels the list is scrolled down by.
    scroll: f32,
    /// Pixels the release notes of the selected plugin are scrolled down by, and their full height.
    notes_scroll: f32,
    notes_max: Cell<f32>,
    /// Plugins waiting for Update all, and the one being worked on.
    bulk: VecDeque<usize>,
    bulk_current: Option<usize>,
    /// The removal being asked about, until it is confirmed or taken back.
    question: Option<Question>,
    /// The removal button the mouse went down on: those act on release over the same button.
    pressed: Option<u32>,
    removing: bool,
    /// When the plugins were last checked, for the periodic re-check.
    last_check: std::time::Instant,
    /// Seconds of busy time, for the pulsing status LED.
    phase: f32,
    /// Current display scale and offset for scale-to-fit layouts.
    view_scale: f32,
    view_offset: (f32, f32),
}

/// What Remove selected or Remove all asks before anything is deleted.
struct Question {
    /// The button that asked.
    button: u32,
    title: String,
    text: String,
    /// The label of the button that confirms.
    confirm: String,
    /// The status line while the removal runs.
    running: String,
    paths: Vec<std::path::PathBuf>,
}

/// Options that come from the command line and the environment.
pub struct Options {
    pub dry_run: bool,
    pub self_repo: String,
    /// Base address of the static release index. None means GitHub.
    pub index: Option<String>,
}

impl Options {
    /// OGPM_INDEX sets the index base; "github" reads GitHub's releases instead.
    pub fn from_env(dry_run: bool) -> Options {
        let index = match std::env::var("OGPM_INDEX") {
            Ok(v) if v == "github" => None,
            Ok(v) if !v.is_empty() => Some(v),
            _ => Some(DEFAULT_INDEX.to_string()),
        };
        Options {
            dry_run: dry_run || std::env::var("OGPM_DRY_RUN").is_ok_and(|v| v == "1"),
            self_repo: std::env::var("OGPM_SELF_REPO").unwrap_or_else(|_| DEFAULT_SELF_REPO.to_string()),
            index,
        }
    }
}

#[cfg(windows)]
fn initial_window_size(base_w: u32, base_h: u32) -> (u32, u32) {
    #[repr(C)]
    struct RECT { left: i32, top: i32, right: i32, bottom: i32 }
    #[link(name = "user32")]
    extern "system" {
        fn SetProcessDPIAware() -> i32;
        fn GetDC(h: *mut std::ffi::c_void) -> *mut std::ffi::c_void;
        fn ReleaseDC(h: *mut std::ffi::c_void, dc: *mut std::ffi::c_void) -> i32;
        fn SystemParametersInfoW(action: u32, param: u32, ptr: *mut RECT, winini: u32) -> i32;
    }
    #[link(name = "gdi32")]
    extern "system" {
        fn GetDeviceCaps(dc: *mut std::ffi::c_void, index: i32) -> i32;
    }
    const SPI_GETWORKAREA: u32 = 0x0030;
    const LOGPIXELSX: i32 = 88;

    unsafe {
        SetProcessDPIAware();
        let dc = GetDC(std::ptr::null_mut());
        let dpi = if dc.is_null() { 96 } else { GetDeviceCaps(dc, LOGPIXELSX) };
        if !dc.is_null() {
            ReleaseDC(std::ptr::null_mut(), dc);
        }
        let scale = if dpi > 0 { dpi as f32 / 96.0 } else { 1.0 };

        let mut work_rect = RECT { left: 0, top: 0, right: 0, bottom: 0 };
        if SystemParametersInfoW(SPI_GETWORKAREA, 0, &mut work_rect, 0) != 0 {
            let work_w = (work_rect.right - work_rect.left).max(1) as f32;
            let work_h = (work_rect.bottom - work_rect.top).max(1) as f32;

            let max_client_w = (work_w - 40.0).max(320.0);
            let max_client_h = (work_h - 70.0).max(240.0);

            let max_logical_w = max_client_w / scale;
            let max_logical_h = max_client_h / scale;

            let fit_scale = (max_logical_w / base_w as f32)
                .min(max_logical_h / base_h as f32)
                .min(1.0);

            if fit_scale < 1.0 {
                let w = (base_w as f32 * fit_scale).round() as u32;
                let h = (base_h as f32 * fit_scale).round() as u32;
                return (w.max(400), h.max(300));
            }
        }
    }
    (base_w, base_h)
}

#[cfg(not(windows))]
fn initial_window_size(base_w: u32, base_h: u32) -> (u32, u32) {
    (base_w, base_h)
}

pub fn config(smoke_ms: Option<u64>) -> Config {
    let (width, height) = initial_window_size(WIDTH, HEIGHT);
    Config { title: "OpenGrid Plugin Manager".into(), width, height, smoke_ms }
}

/// How a button looks: filled for the main action, outlined red for removal, greyed when it does nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Look {
    Primary,
    Go,
    Plain,
    Danger,
    /// Confirms a removal.
    Confirm,
    Off,
    /// Not in the window now: neither drawn nor clickable.
    Hidden,
}

/// A button the window draws itself.
#[derive(Clone, Debug)]
struct Button {
    id: u32,
    rect: Rect,
    label: String,
    look: Look,
}

fn build_buttons() -> Vec<Button> {
    let b = |id, rect: Rect, label: &str, look| Button { id, rect, label: label.into(), look };
    vec![
        b(id::CHECK, layout::CHECK, "Check now", Look::Plain),
        b(id::ACTION, layout::ACTION, "Checking...", Look::Primary),
        b(id::UPDATE_ALL, layout::UPDATE_ALL, "Update all", Look::Go),
        b(id::REMOVE_ALL, layout::REMOVE_ALL, "Remove all", Look::Danger),
        b(id::REMOVE_ONE, layout::REMOVE_ONE, "Remove selected", Look::Danger),
        b(id::CONFIRM, layout::CONFIRM, "", Look::Hidden),
        b(id::CANCEL, layout::CANCEL, "Cancel", Look::Hidden),
        b(id::QUIT, layout::QUIT, "Quit", Look::Plain),
        b(id::MANAGER, layout::MANAGER, "Checking...", Look::Plain),
    ]
}

fn alpha(c: Color, a: u8) -> Color {
    Color((c.0 & 0x00ff_ffff) | (a as u32) << 24)
}

/// `c` with its red, green and blue scaled by `k`.
fn shade(c: Color, k: f32) -> Color {
    let ch = |s: u32| ((((c.0 >> s) & 0xff) as f32 * k).min(255.0) as u32) << s;
    Color((c.0 & 0xff00_0000) | ch(16) | ch(8) | ch(0))
}

/// The bundled face has no bold, so headings are drawn twice half a point apart.
fn bold(scene: &mut Scene, at: Point, s: impl Into<String>, colour: Color, size: f32, center: bool) {
    let s = s.into();
    scene.text(at, s.clone(), colour, size, center);
    scene.text(Point::new(at.x + 0.5, at.y), s, colour, size, center);
}

fn caps_width(s: &str, size: f32) -> f32 {
    let s = s.to_uppercase();
    s.chars().map(|c| text::width(c.encode_utf8(&mut [0; 4]), size) + size * 0.12).sum::<f32>() - size * 0.12
}

/// Letter-spaced capitals, the panels' section label. Returns the width.
fn caps(scene: &mut Scene, at: Point, s: &str, colour: Color, size: f32) -> f32 {
    let mut x = at.x;
    for c in s.to_uppercase().chars() {
        let g = c.to_string();
        let w = text::width(&g, size);
        scene.text(Point::new(x, at.y), g, colour, size, false);
        x += w + size * 0.12;
    }
    x - size * 0.12 - at.x
}

fn pill_width(s: &str) -> f32 {
    caps_width(s, CAPS) + 20.0
}

/// A badge like the site's: tinted fill, edge and capitals, its left end at `at.x`, centred on `at.y`.
fn pill(scene: &mut Scene, at: Point, s: &str, colour: Color) {
    let r = Rect::new(at.x, at.y - 11.0, pill_width(s), 22.0);
    scene.fill_round(r, 11.0, alpha(colour, 0x26), alpha(colour, 0x1a), true);
    scene.stroke_round(r, 11.0, alpha(colour, 0x70), 1.0);
    caps(scene, Point::new(at.x + 10.0, at.y), s, colour, CAPS);
}

/// An LED with a halo; `glow` from 0 (unlit) to 1.
fn led(scene: &mut Scene, c: Point, colour: Color, glow: f32) {
    if glow > 0.0 {
        scene.fill_ellipse_solid(Scene::ellipse_at(c, 8.0), alpha(colour, (glow * 60.0) as u8));
        scene.fill_ellipse_solid(Scene::ellipse_at(c, 4.0), colour);
    } else {
        scene.fill_ellipse_solid(Scene::ellipse_at(c, 4.0), shade(colour, 0.35));
    }
}

/// Up to two letters: the first, then the next capital ("HybridEQ" is HE, "Blue Channel" is BC).
fn initials(name: &str) -> String {
    let mut out: String = name.chars().take(1).collect();
    out.extend(name.chars().skip(1).filter(|c| c.is_ascii_uppercase()).take(1));
    out
}

/// A round plugin badge with its initials in the plugin's accent.
fn avatar(scene: &mut Scene, c: Point, size: f32, colour: Color, name: &str) {
    let r = Scene::ellipse_at(c, size / 2.0);
    scene.fill_ellipse(r, alpha(colour, 0x48), alpha(colour, 0x14));
    scene.stroke_ellipse(r.expanded(-0.75), alpha(colour, 0xb0), 1.5);
    bold(scene, c, initials(name), colour, size * 0.38, true);
}

/// A rounded panel on the page.
fn panel(scene: &mut Scene, r: Rect) {
    scene.fill_round(r, 12.0, SURFACE, Color(0xff0f131c), true);
    scene.stroke_round(r, 12.0, EDGE, 1.0);
}

/// A section label with the plugins' coloured bar in front.
fn section(scene: &mut Scene, at: Point, s: &str, colour: Color) {
    scene.fill_round(Rect::new(at.x, at.y - 7.0, 3.0, 14.0), 1.5, colour, colour, true);
    caps(scene, Point::new(at.x + 11.0, at.y), s, MUTED, CAPS);
}

/// A value window like the plugins' readouts: a label above a dark box.
fn readout(scene: &mut Scene, r: Rect, label: &str, value: &str, colour: Color) {
    caps(scene, Point::new(r.x + 2.0, r.y - 12.0), label, SUBTLE, CAPS);
    scene.fill_round(r, 6.0, BG, Color(0xff0b0f17), true);
    scene.stroke_round(r, 6.0, EDGE_STRONG, 1.0);
    let (cx, cy) = layout::centre(r);
    bold(scene, Point::new(cx, cy), text::ellipsize(value, 20.0, r.w - 12.0), colour, 20.0, true);
}

fn paint_button(scene: &mut Scene, b: &Button, hover: bool) {
    let r = b.rect;
    let hover = hover && b.look != Look::Off;
    let (fill, edge, ink) = match b.look {
        Look::Primary => (CYAN, CYAN, DARK_INK),
        Look::Go => (GREEN, GREEN, DARK_INK),
        Look::Confirm => (ROSE, ROSE, DARK_INK),
        Look::Plain => (RAISED, if hover { CYAN } else { EDGE_STRONG }, INK),
        Look::Danger => (alpha(ROSE, if hover { 0x30 } else { 0x14 }), alpha(ROSE, 0x90), ROSE),
        Look::Off => (SURFACE, EDGE, SUBTLE),
        Look::Hidden => return,
    };
    if matches!(b.look, Look::Primary | Look::Go | Look::Confirm) {
        // The site's glow under its primary buttons, stronger under the pointer.
        scene.fill_round(r.expanded(if hover { 5.0 } else { 3.0 }), 12.0, alpha(fill, if hover { 0x50 } else { 0x28 }), alpha(fill, 0x10), true);
        let top = shade(fill, if hover { 1.15 } else { 1.05 });
        scene.fill_round(r, 8.0, top, shade(fill, 0.85), true);
    } else {
        let top = if hover && b.look == Look::Plain { Color(0xff232c3f) } else { fill };
        scene.fill_round(r, 8.0, top, fill, true);
        scene.stroke_round(r, 8.0, edge, 1.0);
    }
    let (cx, cy) = layout::centre(r);
    bold(scene, Point::new(cx, cy), text::ellipsize(&b.label, 15.0, r.w - 20.0), ink, 15.0, true);
}

/// The pill on a plugin's card and detail panel: what is happening now, else the status.
fn badge(p: &Plugin, m: Machine) -> (String, Color) {
    let (label, colour) = match (&p.download, &p.install) {
        (_, InstallState::Running) => ("Installing", CYAN),
        (Download::Running { .. }, _) => return (format!("{:.0}%", p.progress() * 100.0), CYAN),
        (_, InstallState::Failed(_)) | (Download::Failed { .. }, _) => ("Failed", ROSE),
        _ if p.verified(m).is_some() => ("Ready", CYAN),
        _ => match (p.status(), &p.latest) {
            (Some(Status::UpdateAvailable), _) => ("Update", AMBER),
            (Some(Status::UpToDate), _) => ("Up to date", GREEN),
            (Some(Status::AheadOfRelease), _) => ("Newer", INDIGO),
            (Some(Status::Unknown), _) => ("Installed", AMBER),
            (_, Latest::Failed(_)) => ("Offline", ROSE),
            (Some(Status::NotInstalled), _) => ("Get it", CYAN),
            _ => ("Checking", SUBTLE),
        },
    };
    (label.into(), colour)
}

impl GuiApp {
    /// The live app: checks every catalogue plugin and the manager's own repository in the background.
    pub fn live(entries: &[CatalogEntry], options: &Options) -> GuiApp {
        let cache_dir = ogpm_updater::default_cache_dir();
        let mut client = Client::new(USER_AGENT).with_cache(Cache::new(&cache_dir));
        if let Ok(token) = std::env::var("GITHUB_TOKEN") {
            client = client.with_token(token);
        }
        let (mut work, rx) = tasks::channel_work(Arc::new(client), Arc::new(Roots::system()), cache_dir.join("downloads"), Machine::current());
        work.index = options.index.clone();
        let plugins: Vec<Plugin> = entries.iter().map(Plugin::new).collect();
        let manager = Manager::new(Version::parse(env!("CARGO_PKG_VERSION")).expect("crate version"), options.self_repo.clone());
        let mut app = GuiApp::with_work(plugins, manager, work, rx, options.dry_run);
        app.check_all();
        app
    }

    /// The app with background work attached. `live` uses it, and so do the flow tests, which point
    /// the client at a local server.
    pub fn with_work(plugins: Vec<Plugin>, manager: Manager, work: Work, rx: Receiver<Msg>, dry_run: bool) -> GuiApp {
        let mut app = GuiApp::blank(plugins, manager, Some(work), rx, dry_run, String::new());
        app.refresh();
        app
    }

    /// Offline app with fixed data. Downloads and checks are off.
    pub fn demo(plugins: Vec<Plugin>, manager: Manager, dry_run: bool) -> GuiApp {
        let (_tx, rx) = channel();
        let mut app = GuiApp::blank(plugins, manager, None, rx, dry_run, "Demo data: nothing is checked, downloaded or installed in this mode.".into());
        app.refresh();
        app
    }

    fn blank(plugins: Vec<Plugin>, manager: Manager, work: Option<Work>, rx: Receiver<Msg>, dry_run: bool, status: String) -> GuiApp {
        // The machine the background work targets is the machine the buttons and details describe.
        // `live` passes `Machine::current()` into the work, and the flow tests pass a fixed machine;
        // taking it from the work keeps the two from disagreeing (a Windows host running a macOS
        // scenario must not label every button "No installer for this system").
        let machine = work.as_ref().map(|w| w.machine).unwrap_or_else(Machine::current);
        GuiApp {
            buttons: build_buttons(),
            hover: None,
            hover_card: None,
            plugins,
            manager,
            selected: 0,
            status,
            machine,
            rx,
            work,
            dry_run,
            scroll: 0.0,
            notes_scroll: 0.0,
            notes_max: Cell::new(0.0),
            bulk: VecDeque::new(),
            bulk_current: None,
            question: None,
            pressed: None,
            removing: false,
            last_check: std::time::Instant::now(),
            phase: 0.0,
            view_scale: 1.0,
            view_offset: (0.0, 0.0),
        }
    }

    /// Whether something is downloading, installing, removing or being checked.
    fn busy(&self) -> bool {
        self.removing
            || self.bulk_current.is_some()
            || !self.bulk.is_empty()
            || matches!(self.manager.download, Download::Running { .. })
            || self.plugins.iter().any(|p| {
                matches!(p.latest, Latest::Checking) || matches!(p.download, Download::Running { .. }) || matches!(p.install, InstallState::Running)
            })
    }

    /// Whether the site should be asked again: every half hour while the window is open, and not
    /// while the window is busy.
    fn recheck_due(&self) -> bool {
        const EVERY: std::time::Duration = std::time::Duration::from_secs(30 * 60);
        self.work.as_ref().is_some_and(|w| w.index.is_some()) && !self.busy() && self.last_check.elapsed() >= EVERY
    }

    /// Checks every plugin and the manager's own repository again.
    pub fn check_all(&mut self) {
        // A new round: its checks share one fresh read of the site's index.
        let Some(work) = self.work.as_mut().map(|w| {
            w.round = Default::default();
            w.clone()
        }) else {
            return;
        };
        for (idx, p) in self.plugins.iter_mut().enumerate() {
            p.latest = Latest::Checking;
            tasks::check_plugin(&work, idx, &p.name, &p.repo, &p.bundle);
        }
        tasks::check_manager(&work, &self.manager.repo);
        tasks::discover(&work);
        self.last_check = std::time::Instant::now();
        self.status = format!("Checking {} plugins and the manager...", self.plugins.len());
        self.refresh();
    }

    pub fn plugins(&self) -> &[Plugin] {
        &self.plugins
    }

    pub fn manager(&self) -> &Manager {
        &self.manager
    }

    pub fn status(&self) -> &str {
        &self.status
    }

    /// The text behind a text id: the detail panel, the status line, the manager line, or the
    /// removal question while there is one.
    pub fn text(&self, widget: u32) -> Option<String> {
        match widget {
            id::DETAIL => self.selected_plugin().map(|p| p.detail(self.machine)),
            id::STATUS => Some(self.status.clone()),
            id::MANAGER_LINE => Some(self.manager.status_line()),
            id::QUESTION => self.question.as_ref().map(|q| format!("{}\n{}", q.title, q.text)),
            _ => None,
        }
    }

    /// The label of a button widget.
    pub fn button_label(&self, widget: u32) -> Option<String> {
        self.buttons.iter().find(|b| b.id == widget).map(|b| b.label.clone())
    }

    fn set_label(&mut self, widget: u32, label: String) {
        if let Some(b) = self.buttons.iter_mut().find(|b| b.id == widget) {
            b.label = label;
        }
    }

    fn set_look(&mut self, widget: u32, look: Look) {
        if let Some(b) = self.buttons.iter_mut().find(|b| b.id == widget) {
            b.look = look;
        }
    }

    fn button_at(&self, x: f32, y: f32) -> Option<u32> {
        let p = Point::new(x, y);
        self.buttons.iter().find(|b| b.look != Look::Hidden && b.rect.contains(p)).map(|b| b.id)
    }

    /// Applies one background result. The tick does this for every message that has arrived.
    pub fn apply_msg(&mut self, msg: Msg) {
        self.apply(msg);
    }

    fn selected_plugin(&self) -> Option<&Plugin> {
        self.plugins.get(self.selected)
    }

    fn content_height(&self) -> f32 {
        layout::CARD_SPAN * self.plugins.len() as f32
    }

    /// How far the list scrolls: until the last card sits just above the list's bottom edge.
    fn max_scroll(&self) -> f32 {
        (self.content_height() - layout::LIST.h + 16.0).max(0.0)
    }

    /// The plugin whose card (or the gap below it) is under a point in the list, if any.
    fn row_at(&self, x: f32, y: f32) -> Option<usize> {
        if !layout::LIST.contains(Point::new(x, y)) || y < layout::TREE_TOP - self.scroll {
            return None;
        }
        let i = ((y - layout::TREE_TOP + self.scroll) / layout::CARD_SPAN) as usize;
        (i < self.plugins.len()).then_some(i)
    }

    /// Pushes the current state into the buttons' labels and looks.
    fn refresh(&mut self) {
        let m = self.machine;
        let action = self.selected_plugin().map(|p| p.action(m));
        let live = |a: ButtonAction, look| if a == ButtonAction::None { Look::Off } else { look };
        self.set_look(id::ACTION, live(action.as_ref().map_or(ButtonAction::None, |a| a.action), Look::Primary));
        self.set_label(id::ACTION, action.map(|a| a.label).unwrap_or_default());
        let manager = self.manager.action(m);
        self.set_look(id::MANAGER, live(manager.action, Look::Primary));
        self.set_label(id::MANAGER, manager.label);

        let checking = self.plugins.iter().any(|p| matches!(p.latest, Latest::Checking));
        self.set_label(id::CHECK, if checking { "Checking...".into() } else { "Check now".into() });

        let pending = self.update_candidates().len();
        let update_label = if !self.bulk.is_empty() || self.bulk_current.is_some() {
            format!("Working ({} left)", self.bulk.len() + usize::from(self.bulk_current.is_some()))
        } else if pending == 0 {
            "All up to date".into()
        } else {
            format!("Update all ({pending})")
        };
        self.set_label(id::UPDATE_ALL, update_label);
        let bulk = pending > 0 || !self.bulk.is_empty() || self.bulk_current.is_some();
        self.set_look(id::UPDATE_ALL, if bulk { Look::Go } else { Look::Off });

        let machine = self.machine;
        let installed = self.plugins.iter().filter(|p| !p.bundle_paths().is_empty() && p.installer(machine).is_some()).count();
        let asking = self.question.as_ref().map(|q| q.button);
        let remove_label = if self.removing {
            "Removing..."
        } else if asking == Some(id::REMOVE_ALL) {
            "Confirm above"
        } else {
            "Remove all"
        };
        self.set_label(id::REMOVE_ALL, remove_label.into());
        // The button that asked does nothing until its question is answered or taken back.
        let removal = |on: bool| if on { Look::Danger } else { Look::Off };
        self.set_look(id::REMOVE_ALL, removal(installed > 0 && !self.removing && asking != Some(id::REMOVE_ALL)));

        let selected_installed = self.selected_plugin().is_some_and(|p| !p.bundle_paths().is_empty());
        let remove_one_label = if self.removing {
            "Removing..."
        } else if asking == Some(id::REMOVE_ONE) {
            "Confirm above"
        } else if !selected_installed {
            "Not installed"
        } else {
            "Remove selected"
        };
        self.set_label(id::REMOVE_ONE, remove_one_label.into());
        self.set_look(id::REMOVE_ONE, removal(selected_installed && !self.removing && asking != Some(id::REMOVE_ONE)));

        let confirm = self.question.as_ref().map(|q| q.confirm.clone());
        let shown = |look| if confirm.is_some() { look } else { Look::Hidden };
        self.set_look(id::CONFIRM, shown(Look::Confirm));
        self.set_look(id::CANCEL, shown(Look::Plain));
        self.set_label(id::CONFIRM, confirm.unwrap_or_default());
    }

    /// Plugins with an update or install that Update all can do now.
    fn update_candidates(&self) -> Vec<usize> {
        let m = self.machine;
        self.plugins
            .iter()
            .enumerate()
            .filter(|(_, p)| matches!(p.action(m).action, ButtonAction::Download | ButtonAction::Install))
            .map(|(i, _)| i)
            .collect()
    }

    fn apply(&mut self, msg: Msg) {
        match msg {
            Msg::Checked { idx, installed, latest } => {
                let Some(p) = self.plugins.get_mut(idx) else { return };
                p.installed = Some(installed);
                match latest {
                    Ok((release, history)) => {
                        p.latest = Latest::Ready(Box::new(release));
                        p.history = history;
                    }
                    Err(e) => p.latest = Latest::Failed(e),
                }
                let all_done = self.plugins.iter().all(|p| !matches!(p.latest, Latest::Checking | Latest::Unchecked));
                if all_done && self.status.starts_with("Checking") {
                    self.status = "Checked all plugins.".into();
                }
            }
            Msg::Discovered(list) => {
                let Some(work) = self.work.clone() else { return };
                let mut added = Vec::new();
                for l in list {
                    let known = self.plugins.iter().any(|p| p.repo.eq_ignore_ascii_case(&l.repo));
                    if known || l.repo.eq_ignore_ascii_case(&self.manager.repo) {
                        continue;
                    }
                    let mut plugin = Plugin::new(&CatalogEntry { repo: l.repo, name: l.name.clone(), bundle: Some(l.bundle) });
                    plugin.latest = Latest::Checking;
                    let idx = self.plugins.len();
                    tasks::check_plugin(&work, idx, &plugin.name, &plugin.repo, &plugin.bundle);
                    self.plugins.push(plugin);
                    added.push(l.name);
                }
                if !added.is_empty() {
                    self.status = format!("New on the site: {}.", added.join(", "));
                }
            }
            Msg::ManagerChecked(result) => {
                self.manager.latest = match result {
                    Ok(r) => Latest::Ready(Box::new(r)),
                    Err(e) => Latest::Failed(e),
                };
            }
            Msg::Progress { target, done, total } => {
                let slot = self.download_mut(target);
                if let Download::Running { asset, .. } = slot {
                    *slot = Download::Running { asset: asset.clone(), done, total };
                }
            }
            Msg::Installed { idx, result } => {
                let Some(p) = self.plugins.get_mut(idx) else { return };
                match result {
                    Ok(()) => {
                        p.install = InstallState::Idle;
                        p.download = Download::Idle;
                        let version = p.release().map(|r| r.version.to_string()).unwrap_or_default();
                        self.status = format!("Installed {} {}.", p.name, version);
                        if let Some(work) = self.work.clone() {
                            tasks::check_plugin(&work, idx, &p.name, &p.repo, &p.bundle);
                        }
                        if self.bulk_current == Some(idx) {
                            self.bulk_current = None;
                        }
                    }
                    Err(reason) => {
                        p.install = InstallState::Failed(reason.clone());
                        self.status = format!("Install failed: {reason}");
                        if self.bulk_current == Some(idx) {
                            self.bulk_current = None;
                            self.bulk.clear();
                            self.status.push_str(" Update all stopped.");
                        }
                    }
                }
            }
            Msg::Removed { result } => {
                self.removing = false;
                match result {
                    Ok(()) => {
                        self.status = "Removed. Checking the system again...".into();
                        self.check_all();
                    }
                    Err(e) => self.status = format!("Removal failed: {e}"),
                }
            }
            Msg::Downloaded { target, asset, version, result } => {
                let m = self.machine;
                let (release, installer) = match target {
                    Target::Plugin(i) => (self.plugins[i].release(), self.plugins[i].installer(m)),
                    Target::Manager => (self.manager.release(), self.manager.installer(m)),
                };
                let outcome = match result {
                    Ok(path) => {
                        let verified = Download::Verified { asset: asset.clone(), version, path };
                        if crate::model::is_current(&verified, release, installer) {
                            self.status = format!("Downloaded and checked {asset}.");
                            verified
                        } else {
                            // A check found another release while this one downloaded.
                            self.status = "The release changed during the download. Download it again.".into();
                            Download::Idle
                        }
                    }
                    Err(reason) => {
                        self.status = format!("Download of {asset} failed: {reason}");
                        if let Target::Plugin(i) = target {
                            if self.bulk_current == Some(i) {
                                self.bulk_current = None;
                                self.bulk.clear();
                                self.status.push_str(" Update all stopped.");
                            }
                        }
                        Download::Failed { asset, reason }
                    }
                };
                *self.download_mut(target) = outcome;
            }
        }
        self.refresh();
    }

    fn download_mut(&mut self, target: Target) -> &mut Download {
        match target {
            Target::Plugin(i) => &mut self.plugins[i].download,
            Target::Manager => &mut self.manager.download,
        }
    }

    /// One step of Update all: start the next plugin's download, install a verified archive, or move on.
    fn advance_bulk(&mut self) -> bool {
        if self.bulk_current.is_none() {
            match self.bulk.pop_front() {
                Some(i) => self.bulk_current = Some(i),
                None => return false,
            }
        }
        let idx = self.bulk_current.expect("set above");
        let m = self.machine;
        let p = &self.plugins[idx];
        if matches!(p.download, Download::Running { .. }) || p.install == InstallState::Running {
            return false;
        }
        let has_archive = p.archive(m).is_some();
        match (p.verified(m), &p.install) {
            (Some(_), InstallState::Idle) if has_archive => {
                self.start_install(idx);
                true
            }
            (Some(_), _) => {
                // A PKG, DMG or setup file is opened by hand; Update all stops at the verified file.
                self.bulk_current = None;
                true
            }
            _ => match p.action(m).action {
                ButtonAction::Download => {
                    let installer = p.installer(m).cloned();
                    let (repo, version) = match p.release() {
                        Some(r) => (r.repo.clone(), r.version.clone()),
                        None => {
                            self.bulk_current = None;
                            return true;
                        }
                    };
                    self.start_download(Target::Plugin(idx), &repo, &version, installer);
                    true
                }
                _ => {
                    self.bulk_current = None;
                    true
                }
            },
        }
    }

    fn press(&mut self, button: u32) {
        if self.question.as_ref().is_some_and(|q| q.button == button) {
            // The rest of a double-click on the button that asked: the question stays as it is.
            return;
        }
        // Every other button answers the question or takes it back.
        let question = self.question.take();
        match button {
            id::CHECK => {
                if self.work.is_some() {
                    self.check_all();
                }
            }
            id::UPDATE_ALL => {
                if self.work.is_none() {
                    self.status = "Demo data: Update all is off in this mode.".into();
                } else if !self.bulk.is_empty() || self.bulk_current.is_some() {
                    self.status = "Update all is already running.".into();
                } else {
                    let list = self.update_candidates();
                    if list.is_empty() {
                        self.status = "Everything is up to date.".into();
                    } else {
                        self.status = format!("Updating {} plugin(s). Each install asks for your password.", list.len());
                        self.bulk = list.into();
                    }
                }
            }
            id::ACTION => {
                let Some(p) = self.plugins.get(self.selected) else { return };
                let plan = p.action(self.machine);
                let installer = p.installer(self.machine).cloned();
                let (repo, version) = match p.release() {
                    Some(r) => (r.repo.clone(), r.version.clone()),
                    None => return,
                };
                match plan.action {
                    ButtonAction::None => {}
                    ButtonAction::Download => self.start_download(Target::Plugin(self.selected), &repo, &version, installer),
                    ButtonAction::Open => self.open_download(Target::Plugin(self.selected)),
                    ButtonAction::Install => self.start_install(self.selected),
                }
            }
            id::REMOVE_ALL => self.remove_all(),
            id::REMOVE_ONE => self.remove_selected(),
            id::CONFIRM => {
                if let Some(q) = question {
                    self.remove(q);
                }
            }
            id::CANCEL => {}
            id::MANAGER => {
                let plan = self.manager.action(self.machine);
                let release = self.manager.release().cloned();
                match plan.action {
                    ButtonAction::None => {}
                    ButtonAction::Download => {
                        if let Some(r) = release {
                            let installer = self.manager.installer(self.machine).cloned();
                            self.start_download(Target::Manager, &r.repo, &r.version, installer);
                        }
                    }
                    ButtonAction::Open => self.open_download(Target::Manager),
                    // The manager's own update is an installer hand-off, not a bundle install.
                    ButtonAction::Install => {}
                }
            }
            id::QUIT => std::process::exit(0),
            _ => {}
        }
        self.refresh();
    }

    /// Remove all: asks about the bundle folders of every OpenGrid plugin that is installed.
    fn remove_all(&mut self) {
        // Only plugins with a published installer for this system are removed, so every removed
        // plugin can be reinstalled from the site. The scan already limits bundles to the system folders.
        let machine = self.machine;
        let (reinstallable, kept): (Vec<&Plugin>, Vec<&Plugin>) =
            self.plugins.iter().filter(|p| !p.bundle_paths().is_empty()).partition(|p| p.installer(machine).is_some());
        let names = |list: &[&Plugin]| list.iter().map(|p| p.name.as_str()).collect::<Vec<_>>().join(", ");
        let paths: Vec<std::path::PathBuf> = reinstallable.iter().flat_map(|p| p.bundle_paths()).collect();
        if self.removing {
            return;
        }
        if paths.is_empty() {
            self.status = if kept.is_empty() {
                "No OpenGrid plugins are installed.".into()
            } else {
                format!("Not removed, no published installer for this system: {}.", names(&kept))
            };
            return;
        }
        let skipped = if kept.is_empty() { String::new() } else { format!(" Kept (no published installer): {}.", names(&kept)) };
        self.question = Some(Question {
            button: id::REMOVE_ALL,
            title: "Remove all plugins?".into(),
            text: format!("This deletes {} plugin folder(s) from the plug-in folders: {}.{skipped}", paths.len(), names(&reinstallable)),
            confirm: format!("Remove {} plugin(s)", reinstallable.len()),
            running: format!("Removing {} plugin folder(s). Approve the system prompt.", paths.len()),
            paths,
        });
    }

    /// Remove selected: asks about the selected plugin's bundle folders.
    fn remove_selected(&mut self) {
        if self.removing {
            return;
        }
        let Some(p) = self.selected_plugin() else { return };
        let name = p.name.clone();
        let paths = p.bundle_paths();
        if paths.is_empty() {
            self.status = format!("{name} is not installed.");
            return;
        }
        let warning = if p.installer(self.machine).is_some() { "" } else { " It has no published installer for this system, so it cannot be reinstalled from here." };
        self.question = Some(Question {
            button: id::REMOVE_ONE,
            title: format!("Remove {name}?"),
            text: format!("This deletes {} {name} folder(s) from the plug-in folders.{warning}", paths.len()),
            confirm: format!("Remove {name}"),
            running: format!("Removing {name} ({} folder(s)). Approve the system prompt.", paths.len()),
            paths,
        });
    }

    /// Deletes exactly the folders a confirmed question named, after the administrator prompt where
    /// one is needed.
    fn remove(&mut self, q: Question) {
        if self.dry_run {
            self.status = format!("(dry run) would remove {} folder(s): {}", q.paths.len(), q.paths.iter().map(|p| p.display().to_string()).collect::<Vec<_>>().join(", "));
            return;
        }
        let Some(work) = self.work.clone() else {
            self.status = "Demo data: removal is off in this mode.".into();
            return;
        };
        self.removing = true;
        self.status = q.running;
        tasks::remove_bundles(&work, q.paths);
    }

    fn start_download(&mut self, target: Target, repo: &str, version: &Version, installer: Option<ogpm_manifest::Asset>) {
        let Some(asset) = installer else {
            self.status = "No installer for this system.".into();
            return;
        };
        let Some(work) = self.work.clone() else {
            self.status = "Demo data: downloads are off in this mode.".into();
            return;
        };
        self.status = format!("Downloading {}...", asset.name);
        *self.download_mut(target) = Download::Running { asset: asset.name.clone(), done: 0, total: asset.size };
        tasks::download(&work, target, repo, version, &asset);
    }

    fn start_install(&mut self, idx: usize) {
        let m = self.machine;
        let Some(p) = self.plugins.get(idx) else { return };
        let Some(archive) = p.archive(m).cloned() else { return };
        // Only the file verified for this release's archive, never one left from an earlier release.
        let Some(path) = p.verified(m).cloned() else { return };
        let Some(version) = p.release().map(|r| r.version.clone()) else { return };
        let root = match &self.work {
            Some(w) => w.install_root.clone(),
            None => crate::install::system_root(m.platform),
        };
        if self.dry_run && archive.kind == ogpm_manifest::Kind::Pkg {
            self.status = format!("(dry run) would run the installer on {} with administrator rights.", path.display());
            return;
        }
        if self.dry_run {
            self.status = format!(
                "(dry run) would install {} bundle(s) from {} into {} with administrator rights.",
                archive.installs.len(),
                path.display(),
                root.display()
            );
            return;
        }
        let Some(work) = self.work.clone() else {
            self.status = "Demo data: installs are off in this mode.".into();
            return;
        };
        let name = p.name.clone();
        self.plugins[idx].install = InstallState::Running;
        self.status = format!("Installing {name}. If a system prompt appears, approve it there.");
        if archive.kind == ogpm_manifest::Kind::Pkg {
            tasks::install_pkg(&work, idx, path);
        } else {
            tasks::install_archive(&work, idx, path, archive.installs.clone(), version);
        }
    }

    fn open_download(&mut self, target: Target) {
        let (path, kind) = match target {
            Target::Plugin(i) => match self.plugins[i].verified(self.machine) {
                Some(path) => (path.clone(), self.plugins[i].installer(self.machine).map(|a| a.kind)),
                None => return,
            },
            Target::Manager => match self.manager.verified(self.machine) {
                Some(path) => (path.clone(), self.manager.installer(self.machine).map(|a| a.kind)),
                None => return,
            },
        };
        let command = match kind.and_then(|k| handoff::open_installer(&path, k, self.machine)) {
            Some(c) => c,
            None => handoff::reveal(&path, self.machine),
        };
        self.status = self.run_command(&command);
    }

    fn run_command(&self, command: &Command) -> String {
        match handoff::run(command, self.dry_run) {
            Ok(message) => format!("{message}. Approve it in the installer, then press Check now."),
            Err(e) => e,
        }
    }

    /// Draws the plugin cards that fit in the list, and the scroll bar.
    fn paint_list(&self, scene: &mut Scene) {
        let r = layout::LIST;
        panel(scene, r);
        scene.clip_round(r, 12.0);
        let m = self.machine;
        for (i, p) in self.plugins.iter().enumerate() {
            let card = Rect::new(r.x + 8.0, layout::TREE_TOP - self.scroll + layout::CARD_SPAN * i as f32, r.w - 22.0, layout::CARD_H);
            if card.bottom() < r.y || card.y > r.bottom() {
                continue;
            }
            let colour = accent(i);
            let selected = i == self.selected;
            let (fill, edge) = if selected {
                (RAISED, alpha(colour, 0xa0))
            } else if self.hover_card == Some(i) {
                (Color(0xff181f2d), EDGE_STRONG)
            } else {
                (SURFACE, EDGE)
            };
            scene.fill_round(card, 10.0, fill, shade(fill, 0.9), true);
            scene.stroke_round(card, 10.0, edge, 1.0);
            if selected {
                scene.fill_round(Rect::new(card.x, card.y + 14.0, 3.0, card.h - 28.0), 1.5, colour, colour, true);
            }
            avatar(scene, Point::new(card.x + 34.0, card.y + card.h / 2.0), 40.0, colour, &p.name);
            let (label, tint) = badge(p, m);
            let pw = pill_width(&label);
            pill(scene, Point::new(card.right() - 12.0 - pw, card.y + card.h / 2.0), &label, tint);
            let room = card.w - 84.0 - pw;
            let name_colour = if selected { INK } else { Color(0xffd5dbe5) };
            bold(scene, Point::new(card.x + 64.0, card.y + 23.0), text::ellipsize(&p.name, 17.0, room), name_colour, 17.0, false);
            let row = p.list_row();
            let line = capitalise(row.strip_prefix(p.name.as_str()).unwrap_or(&row).trim_start());
            scene.text(Point::new(card.x + 64.0, card.y + 44.0), text::ellipsize(&line, SMALL, room), MUTED, SMALL, false);
            if matches!(p.download, Download::Running { .. }) {
                progress(scene, Rect::new(card.x + 64.0, card.bottom() - 8.0, card.w - 76.0, 3.0), p.progress());
            }
        }
        let content = self.content_height();
        if content > r.h {
            let h = r.h * r.h / content;
            let y = r.y + (r.h - h) * self.scroll / self.max_scroll();
            scene.fill_round(Rect::new(r.right() - 9.0, y + 4.0, 4.0, h - 8.0), 2.0, EDGE_STRONG, EDGE_STRONG, true);
        }
        scene.pop_clip();
    }

    /// The release notes of `detail` from `top`, drawn `scroll` pixels up, clipped to the notes area.
    /// Returns the notes' full height from `top` (for the scroll limit) and the installer line.
    fn paint_notes<'a>(&self, scene: &mut Scene, r: Rect, x0: f32, colour: Color, top: f32, detail: &'a str, scroll: f32) -> (f32, Option<&'a str>) {
        let notes_bottom = r.y + 364.0;
        let lh = text::line_height(TEXT);
        let mut installer_line = None;
        let mut y = top - scroll;
        scene.clip_round(Rect::new(r.x, top - 14.0, r.w, notes_bottom - top + 14.0), 0.0);
        let lines: Vec<&str> = detail.lines().skip(5).collect();
        for (k, &line) in lines.iter().enumerate() {
            // Every line advances y, so the notes' full height is known for the wheel even past the area.
            // Only lines that reach into the visible part are drawn; the rest is scrolled out of it.
            let shown = y + lh > top && y <= notes_bottom;
            if line.starts_with("Installer:") || line.starts_with("No installer") {
                installer_line = Some(line);
            } else if line.is_empty() {
                y += 6.0;
            } else if let Some(note) = line.strip_prefix("- ") {
                // Each wrapped line is culled on its own, so a note that starts above the area still shows
                // its lines inside it. The bullet dot belongs to the first line.
                for (j, wrapped) in text::wrap(note, TEXT, r.w - 60.0).into_iter().enumerate() {
                    if y + lh > top && y <= notes_bottom {
                        if j == 0 {
                            scene.fill_ellipse_solid(Scene::ellipse_at(Point::new(x0 + 4.0, y), 3.0), colour);
                        }
                        scene.text(Point::new(x0 + 16.0, y), wrapped, Color(0xffd5dbe5), TEXT, false);
                    }
                    y += lh;
                }
            } else if line.ends_with(':') {
                // A heading with no notes under it (the check failed) is left out.
                if !lines.get(k + 1).is_some_and(|next| !next.is_empty()) {
                    continue;
                }
                if shown {
                    section(scene, Point::new(x0, y), line.trim_end_matches(':'), colour);
                }
                y += 26.0;
            } else if line.starts_with(|c: char| c.is_ascii_digit()) {
                if shown {
                    pill(scene, Point::new(x0, y + 2.0), line, INDIGO);
                }
                y += 28.0;
            } else {
                if shown {
                    scene.text(Point::new(x0, y), line, SUBTLE, TEXT, false);
                }
                y += lh;
            }
        }
        scene.pop_clip();
        (y + scroll - top, installer_line)
    }

    fn paint_detail(&self, scene: &mut Scene) {
        let r = layout::DETAIL;
        panel(scene, r);
        let Some(p) = self.selected_plugin() else {
            scene.text(Point::new(r.x + r.w / 2.0, r.y + r.h / 2.0), "No plugins in the catalogue.", MUTED, TEXT, true);
            return;
        };
        let m = self.machine;
        let colour = accent(self.selected);
        let x0 = r.x + 20.0;
        scene.clip_round(r, 12.0);
        // The plugin's screenshot across the top, or its colour when there is none, fading into the panel.
        let banner = Rect::new(r.x, r.y, r.w, BANNER_H);
        match preview(&p.name) {
            Some(runs) => {
                scene.clip_round(banner, 0.0);
                for run in runs {
                    // Half a point of overlap, so no seams show at fractional scales.
                    scene.fill_rect(Rect::new(r.x + run.x, r.y + run.y, run.w + 0.5, 1.5), run.left, run.right, false);
                }
                scene.pop_clip();
            }
            None => scene.fill_rect(banner, alpha(colour, 0x38), alpha(colour, 0x10), true),
        }
        scene.fill_rect(Rect::new(r.x, r.y + 56.0, r.w, BANNER_H - 55.0), alpha(SURFACE, 0), SURFACE, true);
        let (label, tint) = badge(p, m);
        let pw = pill_width(&label);
        let pill_at = Point::new(r.right() - 16.0 - pw, r.y + 24.0);
        // A dark seat, so the pill reads on any screenshot.
        scene.fill_round(Rect::new(pill_at.x, pill_at.y - 11.0, pw, 22.0), 11.0, alpha(BG, 0xd8), alpha(BG, 0xd8), true);
        pill(scene, pill_at, &label, tint);
        avatar(scene, Point::new(x0 + 20.0, r.y + 102.0), 40.0, colour, &p.name);
        let name = text::ellipsize(&p.name, 26.0, r.w - 92.0);
        bold(scene, Point::new(x0 + 53.0, r.y + 95.0), name.clone(), BG, 26.0, false);
        bold(scene, Point::new(x0 + 52.0, r.y + 94.0), name, INK, 26.0, false);
        let released = p.release().and_then(|rel| rel.published_at.as_deref()).and_then(|d| d.get(..10));
        let subtitle = match released {
            Some(day) => format!("github.com/{}  \u{b7}  released {day}", p.repo),
            None => format!("github.com/{}", p.repo),
        };
        scene.text(Point::new(x0 + 52.0, r.y + 117.0), text::ellipsize(&subtitle, 13.0, r.w - 92.0), MUTED, 13.0, false);

        // Installed and latest in value windows with an arrow between, then the two builds as lamps.
        let y = r.y + 158.0;
        let (installed, installed_colour) = match (&p.installed, p.status()) {
            (None, _) => ("...".to_string(), SUBTLE),
            (Some(i), _) if !i.is_installed() => ("None".to_string(), SUBTLE),
            (Some(i), status) => (
                i.version().map(|v| v.to_string()).unwrap_or_else(|| "?".into()),
                if matches!(status, Some(Status::UpdateAvailable | Status::Unknown)) { AMBER } else { GREEN },
            ),
        };
        readout(scene, Rect::new(x0, y, 116.0, 40.0), "Installed", &installed, installed_colour);
        let formats: Vec<&str> = p.installed.as_ref().map(|i| i.formats().iter().map(|f| f.label()).collect()).unwrap_or_default();
        // Under both value windows: as many formats as are installed.
        scene.text(Point::new(x0 + 2.0, y + 54.0), text::ellipsize(&formats.join("  \u{b7}  "), 13.0, 270.0), SUBTLE, 13.0, false);
        let (ax, ay) = (x0 + 124.0, y + 20.0);
        scene.line(Point::new(ax, ay), Point::new(ax + 12.0, ay), SUBTLE, 2.0);
        scene.fill_poly(vec![Point::new(ax + 19.0, ay), Point::new(ax + 11.0, ay - 5.0), Point::new(ax + 11.0, ay + 5.0)], SUBTLE, SUBTLE);
        let latest = match &p.latest {
            Latest::Ready(rel) => rel.version.to_string(),
            Latest::Failed(_) => "--".into(),
            _ => "...".into(),
        };
        readout(scene, Rect::new(x0 + 150.0, y, 116.0, 40.0), "Latest", &latest, CYAN);
        let bx = x0 + 290.0;
        caps(scene, Point::new(bx + 2.0, y - 12.0), "Builds", SUBTLE, CAPS);
        let builds = p.builds(m);
        for (k, modern) in [true, false].into_iter().enumerate() {
            let by = y + 9.0 + k as f32 * 22.0;
            let (lamp, lit, note) = match builds.iter().find(|b| b.modern == modern) {
                Some(b) if b.runnable => (
                    if modern { CYAN } else { AMBER },
                    true,
                    match &b.min_os {
                        Some(v) if !modern => format!("from {v}"),
                        _ => "runs here".to_string(),
                    },
                ),
                Some(b) => (ROSE, false, b.min_os.as_ref().map(|v| format!("needs {v}")).unwrap_or_else(|| "needs a newer system".into())),
                None => (SUBTLE, false, "not published".into()),
            };
            led(scene, Point::new(bx + 6.0, by), lamp, if lit { 1.0 } else { 0.0 });
            let w = caps(scene, Point::new(bx + 18.0, by), if modern { "Modern" } else { "Legacy" }, if lit { INK } else { SUBTLE }, CAPS);
            scene.text(Point::new(bx + 26.0 + w, by), text::ellipsize(&note, 13.0, r.right() - 16.0 - bx - 26.0 - w), MUTED, 13.0, false);
        }

        let mut y = r.y + 240.0;
        if let Latest::Failed(e) = &p.latest {
            scene.text(Point::new(x0, y), text::ellipsize(&format!("Could not check: {e}"), SMALL, r.w - 40.0), ROSE, SMALL, false);
            y += 26.0;
        }

        // The release notes, from the detail text the tests read too.
        let detail = p.detail(m);
        let notes_bottom = r.y + 364.0;
        // Measure the notes from their real top with a throwaway scene, so the scroll limit
        // follows the content: the notes may have changed since the wheel last moved them.
        let (extent, _) = self.paint_notes(&mut Scene::new(), r, x0, colour, y, &detail, 0.0);
        let max = (extent - (notes_bottom - y)).max(0.0);
        self.notes_max.set(max);
        let (full, installer_line) = self.paint_notes(scene, r, x0, colour, y, &detail, self.notes_scroll.min(max));
        if y - self.notes_scroll.min(max) + full > notes_bottom {
            // Notes that run past the area fade out into the panel.
            let under = Color(0xff11161f);
            scene.fill_rect(Rect::new(r.x + 1.0, notes_bottom - 22.0, r.w - 2.0, 24.0), alpha(under, 0), under, true);
        }

        if let Some(line) = installer_line {
            scene.text(Point::new(x0, r.y + 384.0), text::ellipsize(line, 13.0, r.w - 40.0), SUBTLE, 13.0, false);
        }
        if matches!(p.download, Download::Running { .. }) {
            progress(scene, layout::BAR, p.progress());
        }
        scene.pop_clip();
    }

    /// The removal question over the detail panel; its two buttons are drawn with the others.
    fn paint_question(&self, scene: &mut Scene) {
        let Some(q) = &self.question else { return };
        let r = layout::QUESTION;
        scene.fill_round(r, 12.0, RAISED, SURFACE, true);
        scene.stroke_round(r, 12.0, ROSE, 1.5);
        let (x, w) = (r.x + 20.0, r.w - 40.0);
        bold(scene, Point::new(x, r.y + 28.0), text::ellipsize(&q.title, 20.0, w), INK, 20.0, false);
        let lh = text::line_height(TEXT);
        let hint_y = layout::CONFIRM.y - 22.0;
        let first = r.y + 58.0;
        let room = ((hint_y - first) / lh) as usize;
        let mut lines = text::wrap(&q.text, TEXT, w);
        if lines.len() > room {
            // More names than fit: the last line that does ends in dots.
            let rest = lines.split_off(room - 1).join(" ");
            lines.push(text::ellipsize(&rest, TEXT, w));
        }
        for (k, line) in lines.into_iter().enumerate() {
            scene.text(Point::new(x, first + lh * k as f32), line, Color(0xffd5dbe5), TEXT, false);
        }
        let hint = format!("Nothing is removed until you click \"{}\" here.", q.confirm);
        scene.text(Point::new(x, hint_y), text::ellipsize(&hint, SMALL, w), ROSE, SMALL, false);
    }

    fn paint_header(&self, scene: &mut Scene) {
        let w = WIDTH as f32;
        scene.fill_rect(Rect::new(0.0, 0.0, w, layout::HEADER_H), Color(0xe6131823), Color(0xe60e121b), true);
        scene.line(Point::new(0.0, layout::HEADER_H - 0.5), Point::new(w, layout::HEADER_H - 0.5), EDGE, 1.0);
        paint_logo(scene, Point::new(26.0, 20.0), 44.0);
        caps(scene, Point::new(84.0, 30.0), "OpenGrid", CYAN, 12.0);
        bold(scene, Point::new(84.0, 56.0), "Plugin Manager", INK, 26.0, false);
        let line = ellipsize_at_word(&self.manager.status_line(), 13.0, 420.0);
        scene.text(Point::new(layout::MANAGER.right() - text::width(&line, 13.0), 68.0), line, SUBTLE, 13.0, false);
    }

    /// The counts left of Check now and Update all, as big numbers with labels.
    fn paint_counts(&self, scene: &mut Scene) {
        let count = |want: &dyn Fn(Status) -> bool| self.plugins.iter().filter(|p| p.status().is_some_and(want)).count();
        let updates = count(&|s| s == Status::UpdateAvailable);
        let installed = count(&|s| s != Status::NotInstalled);
        let plural = |n: usize, one: &'static str, many: &'static str| if n == 1 { one } else { many };
        let mut x = 26.0;
        for (n, label, colour) in [
            (self.plugins.len(), plural(self.plugins.len(), "Plugin", "Plugins"), INK),
            (updates, plural(updates, "Update", "Updates"), if updates > 0 { AMBER } else { SUBTLE }),
            (installed, "Installed", GREEN),
        ] {
            let s = n.to_string();
            bold(scene, Point::new(x, 120.0), s.clone(), colour, 28.0, false);
            x += text::width(&s, 28.0) + 8.0;
            x += caps(scene, Point::new(x, 122.0), label, MUTED, CAPS) + 30.0;
        }
    }

    /// The status display, like the plugins' value windows, with an LED that pulses while work runs.
    fn paint_status(&self, scene: &mut Scene) {
        let r = layout::STATUS;
        scene.fill_round(r, 8.0, BG, Color(0xff0a0d14), true);
        scene.stroke_round(r, 8.0, EDGE_STRONG, 1.0);
        let busy = self.busy();
        let colour = if self.status.contains("failed") { ROSE } else if busy { CYAN } else { GREEN };
        let glow = if busy { 0.6 + 0.4 * (self.phase * 6.0).sin() } else { 0.7 };
        let cy = r.y + r.h / 2.0;
        led(scene, Point::new(r.x + 22.0, cy), colour, glow);
        let s = if self.status.is_empty() { "Ready." } else { &self.status };
        scene.text(Point::new(r.x + 40.0, cy), text::ellipsize(s, 15.0, r.w - 54.0), INK, 15.0, false);

        let w = WIDTH as f32;
        caps(scene, Point::new(26.0, layout::FOOTER_Y), "OpenGrid  /  Plugin Manager", SUBTLE, 10.0);
        let version = format!("Version {}", env!("CARGO_PKG_VERSION"));
        caps(scene, Point::new(w - 26.0 - caps_width(&version, 10.0), layout::FOOTER_Y), &version, SUBTLE, 10.0);
    }
}

/// The banner screenshots: one binary PPM per plugin name, made by scripts/make_previews.py at the
/// banner's size in points (the detail panel's width by `BANNER_H`).
const PREVIEWS: &[u8] = include_bytes!("../resources/previews.zip");
const BANNER_H: f32 = 128.0;

/// A stretch of one banner row, `w` points from `x`, shading from `left` to `right`. The toolkit
/// has no image command, so a screenshot is drawn as these.
struct Run {
    x: f32,
    y: f32,
    w: f32,
    left: Color,
    right: Color,
}

/// The banner of a catalogue plugin, decoded on first use. None for plugins without a screenshot.
fn preview(name: &str) -> Option<&'static [Run]> {
    static ALL: std::sync::OnceLock<Vec<(String, Vec<Run>)>> = std::sync::OnceLock::new();
    let all = ALL.get_or_init(|| {
        let Ok(mut zip) = zip::ZipArchive::new(std::io::Cursor::new(PREVIEWS)) else { return Vec::new() };
        (0..zip.len())
            .filter_map(|i| {
                let mut file = zip.by_index(i).ok()?;
                let name = file.name().strip_suffix(".ppm")?.to_string();
                let mut bytes = Vec::new();
                std::io::Read::read_to_end(&mut file, &mut bytes).ok()?;
                Some((name, runs(&bytes)?))
            })
            .collect()
    });
    all.iter().find(|(n, _)| n == name).map(|(_, r)| r.as_slice())
}

/// Splits a binary PPM (P6, 8 bits) into runs: a run grows while a straight shade from its first
/// pixel to its last stays within a few levels of every pixel between.
fn runs(ppm: &[u8]) -> Option<Vec<Run>> {
    const TOLERANCE: i32 = 12;
    const LONGEST: usize = 48;
    let mut fields = Vec::new();
    let mut at = 0;
    while fields.len() < 4 {
        while ppm.get(at)?.is_ascii_whitespace() {
            at += 1;
        }
        let start = at;
        while !ppm.get(at)?.is_ascii_whitespace() {
            at += 1;
        }
        fields.push(std::str::from_utf8(&ppm[start..at]).ok()?);
    }
    let (w, h): (usize, usize) = (fields[1].parse().ok()?, fields[2].parse().ok()?);
    if fields[0] != "P6" || fields[3] != "255" {
        return None;
    }
    let px = ppm.get(at + 1..at + 1 + w * h * 3)?;
    let rgb = |x: usize, y: usize| {
        let i = (y * w + x) * 3;
        [px[i] as i32, px[i + 1] as i32, px[i + 2] as i32]
    };
    let colour = |c: [i32; 3]| Color(0xff00_0000 | (c[0] as u32) << 16 | (c[1] as u32) << 8 | c[2] as u32);
    let mut out = Vec::new();
    for y in 0..h {
        let mut x0 = 0;
        while x0 < w {
            let a = rgb(x0, y);
            let mut end = x0;
            while end + 1 < w && end + 1 - x0 < LONGEST {
                let b = rgb(end + 1, y);
                let n = (end + 1 - x0) as i32;
                let fits = (1..n).all(|k| {
                    let c = rgb(x0 + k as usize, y);
                    (0..3).all(|ch| (a[ch] + (b[ch] - a[ch]) * k / n - c[ch]).abs() <= TOLERANCE)
                });
                if !fits {
                    break;
                }
                end += 1;
            }
            out.push(Run { x: x0 as f32, y: y as f32, w: (end - x0 + 1) as f32, left: colour(a), right: colour(rgb(end, y)) });
            x0 = end + 1;
        }
    }
    Some(out)
}

fn capitalise(s: &str) -> String {
    let mut chars = s.chars();
    chars.next().map(|c| c.to_uppercase().chain(chars).collect()).unwrap_or_default()
}

/// A thin download bar, cyan into indigo.
fn progress(scene: &mut Scene, track: Rect, value: f32) {
    scene.fill_round(track, track.h / 2.0, RAISED, RAISED, true);
    let w = (track.w * value.clamp(0.0, 1.0)).max(track.h);
    scene.fill_round(Rect::new(track.x, track.y, w, track.h), track.h / 2.0, CYAN, INDIGO, false);
}

/// The OpenGrid mark (opengrid-studio/assets/logos/opengrid-mark.svg) drawn at `size` pixels square.
/// The toolkit has no image command, so the mark's shapes are drawn directly. The SVG's gradient
/// outline is a flat colour here, and the node colours match the SVG.
fn paint_logo(scene: &mut Scene, at: Point, size: f32) {
    let s = size / 64.0;
    let p = |x: f32, y: f32| Point::new(at.x + x * s, at.y + y * s);
    scene.fill_round(Rect::new(at.x, at.y, size, size), 16.0 * s, Color(0xff0d111a), Color(0xff0d111a), true);
    scene.stroke_round(Rect::new(at.x, at.y, size, size).expanded(-1.25 * s), 16.0 * s, Color(0xff818cf8), 2.5 * s);
    let grid = Color(0x26ffffff);
    for y in [20.0, 32.0, 44.0] {
        scene.line(p(18.0, y), p(46.0, y), grid, 1.5 * s);
    }
    for x in [20.0, 32.0, 44.0] {
        scene.line(p(x, 18.0), p(x, 46.0), grid, 1.5 * s);
    }
    let blue = Color(0xff38bdf8);
    let violet = Color(0xff818cf8);
    let amber = Color(0xfff59e0b);
    for (x, y, r, c) in [
        (20.0, 20.0, 3.5, blue), (32.0, 20.0, 3.0, violet), (44.0, 20.0, 3.5, amber),
        (20.0, 32.0, 3.0, blue), (44.0, 32.0, 3.0, amber),
        (20.0, 44.0, 3.5, blue), (32.0, 44.0, 3.0, violet), (44.0, 44.0, 3.5, amber),
    ] {
        scene.fill_ellipse_solid(Scene::ellipse_at(p(x, y), r * s), c);
    }
    scene.fill_ellipse_solid(Scene::ellipse_at(p(32.0, 32.0), 6.0 * s), Color(0xffffffff));
    scene.fill_ellipse_solid(Scene::ellipse_at(p(32.0, 32.0), 3.0 * s), blue);
}

fn scale_cmd(cmd: Cmd, s: f32, dx: f32, dy: f32) -> Cmd {
    let p = |pt: Point| Point::new(dx + pt.x * s, dy + pt.y * s);
    let r = |rect: Rect| Rect::new(dx + rect.x * s, dy + rect.y * s, rect.w * s, rect.h * s);
    match cmd {
        Cmd::FillEllipse { rect, top, bottom, diagonal } => Cmd::FillEllipse { rect: r(rect), top, bottom, diagonal },
        Cmd::StrokeEllipse { rect, color, width } => Cmd::StrokeEllipse { rect: r(rect), color, width: width * s },
        Cmd::FillRoundRect { rect, radius, top, bottom, vertical } => Cmd::FillRoundRect { rect: r(rect), radius: radius * s, top, bottom, vertical },
        Cmd::StrokeRoundRect { rect, radius, color, width } => Cmd::StrokeRoundRect { rect: r(rect), radius: radius * s, color, width: width * s },
        Cmd::FillRect { rect, top, bottom, vertical } => Cmd::FillRect { rect: r(rect), top, bottom, vertical },
        Cmd::Line { a, b, color, width } => Cmd::Line { a: p(a), b: p(b), color, width: width * s },
        Cmd::FillPoly { pts, top, bottom, diagonal } => Cmd::FillPoly { pts: pts.into_iter().map(p).collect(), top, bottom, diagonal },
        Cmd::StrokePoly { pts, color, width, closed } => Cmd::StrokePoly { pts: pts.into_iter().map(p).collect(), color, width: width * s, closed },
        Cmd::StrokeArc { center, radius, from, to, color, width } => Cmd::StrokeArc { center: p(center), radius: radius * s, from, to, color, width: width * s },
        Cmd::Text { at, text, color, size, center } => Cmd::Text { at: p(at), text, color, size: size * s, center },
        Cmd::ClipRound { rect, radius } => Cmd::ClipRound { rect: r(rect), radius: radius * s },
        Cmd::PopClip => Cmd::PopClip,
    }
}

/// The page: the site's dark navy, with the brand's grid, faint.
fn paint_background(scene: &mut Scene) {
    let (w, h) = (WIDTH as f32, HEIGHT as f32);
    scene.fill_rect(Rect::new(0.0, 0.0, w, h), BG_MAIN, BG, true);
    let grid = Color(0x07ffffff);
    for k in 1..WIDTH / 32 {
        let x = k as f32 * 32.0;
        scene.line(Point::new(x, 0.0), Point::new(x, h), grid, 1.0);
    }
    for k in 1..HEIGHT / 32 {
        let y = k as f32 * 32.0;
        scene.line(Point::new(0.0, y), Point::new(w, y), grid, 1.0);
    }
}

impl GuiApp {
    fn paint_content(&self, scene: &mut Scene) {
        paint_background(scene);
        self.paint_header(scene);
        self.paint_counts(scene);
        self.paint_list(scene);
        self.paint_detail(scene);
        self.paint_question(scene);
        self.paint_status(scene);
        for b in &self.buttons {
            paint_button(scene, b, self.hover == Some(b.id));
        }
    }
}

impl App for GuiApp {
    fn event(&mut self, e: Event) -> bool {
        let e = match e {
            Event::MouseMove { x, y } => {
                let x = (x - self.view_offset.0) / self.view_scale;
                let y = (y - self.view_offset.1) / self.view_scale;
                Event::MouseMove { x, y }
            }
            Event::MouseDown { x, y } => {
                let x = (x - self.view_offset.0) / self.view_scale;
                let y = (y - self.view_offset.1) / self.view_scale;
                Event::MouseDown { x, y }
            }
            Event::MouseUp { x, y } => {
                let x = (x - self.view_offset.0) / self.view_scale;
                let y = (y - self.view_offset.1) / self.view_scale;
                Event::MouseUp { x, y }
            }
            Event::MouseWheel { x, y, dy } => {
                let x = (x - self.view_offset.0) / self.view_scale;
                let y = (y - self.view_offset.1) / self.view_scale;
                Event::MouseWheel { x, y, dy }
            }
            other => other,
        };
        if let Event::Tick { dt } = e {
            let mut changed = false;
            while let Ok(msg) = self.rx.try_recv() {
                self.apply(msg);
                changed = true;
            }
            if self.recheck_due() {
                self.check_all();
                changed = true;
            }
            if self.advance_bulk() {
                self.refresh();
                changed = true;
            }
            // The status LED pulses while work runs, redrawn about 20 times a second.
            if self.busy() {
                let frame = (self.phase * 20.0) as u32;
                self.phase += dt;
                changed |= (self.phase * 20.0) as u32 != frame;
            }
            return changed;
        }
        if let Event::MouseWheel { x, y, dy } = e {
            if layout::LIST.contains(Point::new(x, y)) {
                // The shell's dy is positive when content moves up (the list scrolls down), so it adds.
                self.scroll = (self.scroll + dy * 24.0).clamp(0.0, self.max_scroll());
                return true;
            }
            // The removal question covers the notes, so they stay put under it.
            if self.question.is_none() && layout::NOTES.contains(Point::new(x, y)) {
                let max = self.notes_max.get();
                let before = self.notes_scroll;
                self.notes_scroll = (self.notes_scroll.min(max) + dy * 24.0).clamp(0.0, max);
                return self.notes_scroll != before;
            }
        }
        if let Event::MouseDown { x, y } = e {
            self.pressed = None;
            if let Some(idx) = self.row_at(x, y) {
                self.selected = idx;
                self.notes_scroll = 0.0;
                self.question = None;
                self.refresh();
                return true;
            }
        }
        if let Event::MouseMove { x, y } = e {
            let hover = (self.button_at(x, y), self.row_at(x, y));
            let changed = hover != (self.hover, self.hover_card);
            (self.hover, self.hover_card) = hover;
            return changed;
        }
        if let Event::MouseDown { x, y } = e {
            if let Some(button) = self.button_at(x, y) {
                if matches!(button, id::REMOVE_ALL | id::REMOVE_ONE | id::CONFIRM | id::CANCEL) {
                    self.pressed = Some(button);
                    return false;
                }
                self.press(button);
                return true;
            }
        }
        if let Event::MouseUp { x, y } = e {
            // Released anywhere else, the press is taken back.
            if let Some(button) = self.pressed.take().filter(|&b| self.button_at(x, y) == Some(b)) {
                self.press(button);
                return true;
            }
        }
        false
    }

    fn paint(&mut self, scene: &mut Scene, width: f32, height: f32) {
        let sx = width / WIDTH as f32;
        let sy = height / HEIGHT as f32;
        let s = sx.min(sy);
        let dx = ((width - WIDTH as f32 * s) / 2.0).max(0.0);
        let dy = ((height - HEIGHT as f32 * s) / 2.0).max(0.0);
        self.view_scale = s;
        self.view_offset = (dx, dy);

        scene.fill_rect(Rect::new(0.0, 0.0, width, height), BG, BG, true);

        if (s - 1.0).abs() < 1e-4 && dx == 0.0 && dy == 0.0 {
            self.paint_content(scene);
        } else {
            let mut base_scene = Scene::new();
            self.paint_content(&mut base_scene);
            for cmd in base_scene.cmds {
                scene.cmds.push(scale_cmd(cmd, s, dx, dy));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_header_message_is_cut_between_words() {
        let full = "Manager 0.2.0: could not check for updates (GitHub answered 404: Not Found)";
        let cut = ellipsize_at_word(full, 13.0, 420.0);
        assert!(cut.ends_with("..."), "{cut}");
        let kept = cut.trim_end_matches("...");
        assert!(full.starts_with(kept) && full[kept.len()..].starts_with(' '), "cut inside a word: {cut}");
        assert_eq!(ellipsize_at_word("short", 13.0, 420.0), "short");
    }

    use super::*;

    #[test]
    fn a_smooth_shade_is_one_run_and_a_hard_edge_starts_another() {
        let mut ppm = b"P6\n4 1\n255\n".to_vec();
        ppm.extend_from_slice(&[0, 0, 0, 10, 10, 10, 20, 20, 20, 255, 0, 0]);
        let runs = runs(&ppm).unwrap();
        let spans: Vec<(f32, f32)> = runs.iter().map(|r| (r.x, r.w)).collect();
        assert_eq!(spans, [(0.0, 3.0), (3.0, 1.0)]);
        assert_eq!((runs[0].left, runs[0].right, runs[1].left), (Color(0xff000000), Color(0xff141414), Color(0xffff0000)));
        assert!(super::runs(b"P6\n4 1\n255\n\0\0\0").is_none(), "short pixel data");
    }

    #[test]
    fn every_catalogue_plugin_has_a_banner() {
        let catalog = crate::model::parse_catalog(include_str!("../../catalog.json")).unwrap();
        for entry in catalog {
            let runs = preview(&entry.name).unwrap_or_else(|| panic!("no banner for {}", entry.name));
            let covered: f32 = runs.iter().map(|r| r.w).sum();
            assert_eq!(covered, layout::DETAIL.w * BANNER_H, "{}", entry.name);
        }
    }
}
