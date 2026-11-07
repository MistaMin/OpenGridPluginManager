//! The window: a plugin tree with modern and legacy builds, a detail panel, the action buttons
//! and a status line, on goodlookindri-shell. Buttons and the lamp come from the shell's widgets;
//! the tree, the detail text, the background and the status line are drawn here at 18 px.

use crate::handoff::{self, Command};
use crate::model::{ButtonAction, CatalogEntry, Download, InstallState, Latest, Machine, Manager, Plugin};
use crate::tasks::{self, Msg, Target, Work};
use goodlookindri::color::Color;
use goodlookindri::scene::{Cmd, Point, Rect, Scene};
use goodlookindri_shell::text;
use goodlookindri_shell::ui::{Kind, Ui, Widget};
use goodlookindri_shell::{App, Config, Event};
use ogpm_manifest::{Status, Version};
use ogpm_scan::Roots;
use ogpm_updater::{Cache, Client};
use std::collections::VecDeque;
use std::sync::mpsc::{channel, Receiver};
use std::sync::Arc;

pub const WIDTH: u32 = 960;
pub const HEIGHT: u32 = 750;
const USER_AGENT: &str = concat!("OpenGridPluginManager/", env!("CARGO_PKG_VERSION"));
const DEFAULT_SELF_REPO: &str = "MistaMin/OpenGridPluginManager";
/// Where the plugin list, release notes and installers are published.
const DEFAULT_INDEX: &str = "https://opengrid.studio/ogpm";

/// The text size for everything in the window.
const TEXT: f32 = 18.0;
const PAD: f32 = 12.0;

pub mod id {
    pub const CHECK: u32 = 1;
    pub const ACTION: u32 = 2;
    pub const MANAGER: u32 = 3;
    pub const QUIT: u32 = 4;
    pub const LAMP: u32 = 5;
    pub const BAR: u32 = 6;
    pub const UPDATE_ALL: u32 = 7;
    pub const REMOVE_ALL: u32 = 8;
    pub const REMOVE_ONE: u32 = 9;
    /// Text accessors: the detail panel, the status line and the manager line.
    pub const DETAIL: u32 = 20;
    pub const STATUS: u32 = 21;
    pub const MANAGER_LINE: u32 = 22;
    /// Kept for the list's id in older tests; the tree is drawn by the window.
    pub const LIST: u32 = 23;
}

/// Where everything sits, in window points. Tests click these positions.
pub mod layout {
    use goodlookindri::scene::Rect;
    pub const LIST: Rect = Rect { x: 24.0, y: 100.0, w: 380.0, h: 460.0 };
    pub const DETAIL: Rect = Rect { x: 420.0, y: 100.0, w: 516.0, h: 460.0 };
    pub const BAR: Rect = Rect { x: 420.0, y: 572.0, w: 516.0, h: 10.0 };
    pub const LAMP: Rect = Rect { x: 912.0, y: 112.0, w: 14.0, h: 14.0 };
    pub const ROW1_Y: f32 = 592.0;
    pub const ROW2_Y: f32 = 648.0;
    pub const BUTTON_H: f32 = 44.0;
    pub const CHECK: Rect = Rect { x: 24.0, y: ROW1_Y, w: 128.0, h: BUTTON_H };
    pub const ACTION: Rect = Rect { x: 164.0, y: ROW1_Y, w: 236.0, h: BUTTON_H };
    pub const UPDATE_ALL: Rect = Rect { x: 412.0, y: ROW1_Y, w: 196.0, h: BUTTON_H };
    pub const REMOVE_ALL: Rect = Rect { x: 620.0, y: ROW1_Y, w: 176.0, h: BUTTON_H };
    pub const QUIT: Rect = Rect { x: 808.0, y: ROW1_Y, w: 128.0, h: BUTTON_H };
    pub const MANAGER: Rect = Rect { x: 24.0, y: ROW2_Y, w: 380.0, h: BUTTON_H };
    pub const REMOVE_ONE: Rect = Rect { x: 412.0, y: ROW2_Y, w: 196.0, h: BUTTON_H };
    pub const STATUS_Y: f32 = 712.0;
    /// Each plugin takes one plugin row and two build rows (modern, legacy).
    pub const PLUGIN_ROW: f32 = 30.0;
    pub const BUILD_ROW: f32 = 24.0;
    pub const PLUGIN_SPAN: f32 = PLUGIN_ROW + 2.0 * BUILD_ROW;
    pub const TREE_TOP: f32 = LIST.y + 12.0;

    /// Centre of the plugin row `index` when the list is not scrolled.
    pub fn plugin_row_centre(index: usize) -> (f32, f32) {
        (LIST.x + 60.0, TREE_TOP + PLUGIN_SPAN * index as f32 + PLUGIN_ROW / 2.0)
    }

    pub fn centre(r: Rect) -> (f32, f32) {
        (r.x + r.w / 2.0, r.y + r.h / 2.0)
    }
}

const INK: Color = Color(0xffe8e8e8);
const MUTED: Color = Color(0xff9a9a9a);
const CYAN: Color = Color(0xff4f9dff);
const ACID: Color = Color(0xffe8e8e8);
const GREEN: Color = Color(0xff5bc46a);
const AMBER: Color = Color(0xffe0a030);
const GREY: Color = Color(0xff6b6b6b);

/// One line of the tree: a plugin, or one of its two builds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Row {
    Plugin(usize),
    Build { plugin: usize, modern: bool },
}

pub struct GuiApp {
    ui: Ui,
    buttons: Vec<Button>,
    /// The button under the pointer, for its highlight.
    hover: Option<u32>,
    plugins: Vec<Plugin>,
    manager: Manager,
    selected: usize,
    status: String,
    machine: Machine,
    rx: Receiver<Msg>,
    work: Option<Work>,
    dry_run: bool,
    /// Pixels the tree is scrolled down by.
    scroll: f32,
    /// Plugins waiting for Update all, and the one being worked on.
    bulk: VecDeque<usize>,
    bulk_current: Option<usize>,
    /// Remove all asks twice: the first press arms it, the second runs it.
    remove_armed: bool,
    /// Remove selected asks twice too. This holds the plugin the first press armed.
    remove_one_armed: Option<usize>,
    removing: bool,
    /// When the plugins were last checked, for the periodic re-check.
    last_check: std::time::Instant,
    /// Current display scale and offset for scale-to-fit layouts.
    view_scale: f32,
    view_offset: (f32, f32),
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

/// A button the window draws itself, so its label uses the window's 18 px text.
#[derive(Clone, Debug)]
struct Button {
    id: u32,
    rect: Rect,
    label: String,
    colour: Color,
}

fn build_buttons() -> Vec<Button> {
    let b = |id, rect: Rect, label: &str, colour: Color| Button { id, rect, label: label.into(), colour };
    vec![
        b(id::CHECK, layout::CHECK, "Check now", Color(0xff2f6fc4)),
        b(id::ACTION, layout::ACTION, "Checking...", Color(0xff2f6fc4)),
        b(id::UPDATE_ALL, layout::UPDATE_ALL, "Update all", Color(0xff2f8a4e)),
        b(id::REMOVE_ALL, layout::REMOVE_ALL, "Remove all", Color(0xffb8413a)),
        b(id::REMOVE_ONE, layout::REMOVE_ONE, "Remove selected", Color(0xffb8413a)),
        b(id::QUIT, layout::QUIT, "Quit", Color(0xff5a5a5a)),
        b(id::MANAGER, layout::MANAGER, "Checking...", Color(0xff2f6fc4)),
    ]
}

fn build_ui() -> Ui {
    Ui::new(vec![
        Widget::new(id::LAMP, layout::LAMP, Kind::Lamp { colour: GREY, lit: false }),
        Widget::new(id::BAR, layout::BAR, Kind::Bar { value: 0.0, colour: CYAN }),
    ])
}

fn paint_button(scene: &mut Scene, b: &Button, hover: bool) {
    let r = b.rect;
    scene.fill_round(r, 4.0, b.colour, b.colour, true);
    let edge = if hover { Color(0xffffffff) } else { b.colour };
    scene.stroke_round(r, 4.0, edge, 1.0);
    let (cx, cy) = layout::centre(r);
    let label = text::ellipsize(&b.label, TEXT, r.w - 16.0);
    scene.text(Point::new(cx, cy), label, Color(0xffffffff), TEXT, true);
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
            ui: build_ui(),
            buttons: build_buttons(),
            hover: None,
            plugins,
            manager,
            selected: 0,
            status,
            machine,
            rx,
            work,
            dry_run,
            scroll: 0.0,
            bulk: VecDeque::new(),
            bulk_current: None,
            remove_armed: false,
            remove_one_armed: None,
            removing: false,
            last_check: std::time::Instant::now(),
            view_scale: 1.0,
            view_offset: (0.0, 0.0),
        }
    }

    /// Whether the site should be asked again: every half hour while the window is open, and not
    /// while something is downloading, installing or being checked.
    fn recheck_due(&self) -> bool {
        const EVERY: std::time::Duration = std::time::Duration::from_secs(30 * 60);
        let busy = self.removing
            || self.bulk_current.is_some()
            || !self.bulk.is_empty()
            || matches!(self.manager.download, Download::Running { .. })
            || self.plugins.iter().any(|p| {
                matches!(p.latest, Latest::Checking) || matches!(p.download, Download::Running { .. }) || matches!(p.install, InstallState::Running)
            });
        self.work.as_ref().is_some_and(|w| w.index.is_some()) && !busy && self.last_check.elapsed() >= EVERY
    }

    /// Checks every plugin and the manager's own repository again.
    pub fn check_all(&mut self) {
        let Some(work) = self.work.clone() else { return };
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

    /// The text behind a text id: the detail panel, the status line or the manager line.
    pub fn text(&self, widget: u32) -> Option<String> {
        match widget {
            id::DETAIL => self.selected_plugin().map(|p| p.detail(self.machine)),
            id::STATUS => Some(self.status.clone()),
            id::MANAGER_LINE => Some(self.manager.status_line()),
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

    fn button_at(&self, x: f32, y: f32) -> Option<u32> {
        let p = Point::new(x, y);
        self.buttons.iter().find(|b| b.rect.contains(p)).map(|b| b.id)
    }

    /// Applies one background result. The tick does this for every message that has arrived.
    pub fn apply_msg(&mut self, msg: Msg) {
        self.apply(msg);
    }

    fn selected_plugin(&self) -> Option<&Plugin> {
        self.plugins.get(self.selected)
    }

    /// The tree, top to bottom: each plugin, then its modern and legacy builds.
    fn rows(&self) -> Vec<Row> {
        (0..self.plugins.len())
            .flat_map(|i| [Row::Plugin(i), Row::Build { plugin: i, modern: true }, Row::Build { plugin: i, modern: false }])
            .collect()
    }

    fn row_height(row: Row) -> f32 {
        match row {
            Row::Plugin(_) => layout::PLUGIN_ROW,
            Row::Build { .. } => layout::BUILD_ROW,
        }
    }

    fn content_height(&self) -> f32 {
        self.rows().iter().map(|r| Self::row_height(*r)).sum()
    }

    /// The tree row under a point in the list, if any.
    fn row_at(&self, x: f32, y: f32) -> Option<Row> {
        if !layout::LIST.contains(Point::new(x, y)) {
            return None;
        }
        let mut top = layout::TREE_TOP - self.scroll;
        for row in self.rows() {
            let h = Self::row_height(row);
            if y >= top && y < top + h {
                return Some(row);
            }
            top += h;
        }
        None
    }

    /// Pushes the current state into the widgets.
    fn refresh(&mut self) {
        let m = self.machine;
        let lit_colour = match self.selected_plugin().and_then(|p| p.status()) {
            Some(Status::UpToDate) | Some(Status::AheadOfRelease) => (true, GREEN),
            Some(Status::UpdateAvailable) | Some(Status::Unknown) => (true, AMBER),
            Some(Status::NotInstalled) => (true, MUTED),
            None => (false, GREY),
        };
        if let Some(Kind::Lamp { colour, lit }) = self.ui.kind_mut(id::LAMP) {
            *colour = lit_colour.1;
            *lit = lit_colour.0;
        }
        let progress = self.selected_plugin().map(|p| p.progress()).unwrap_or(0.0);
        if let Some(Kind::Bar { value, .. }) = self.ui.kind_mut(id::BAR) {
            *value = progress;
        }
        let action = match self.selected_plugin() {
            Some(p) => p.action(m).label,
            None => String::new(),
        };
        self.set_label(id::ACTION, action);
        self.set_label(id::MANAGER, self.manager.action(m).label);
        let failed = matches!(self.manager.latest, Latest::Failed(_));
        if let Some(b) = self.buttons.iter_mut().find(|b| b.id == id::MANAGER) {
            b.colour = if failed { Color(0xff5a5a5a) } else { Color(0xff2f6fc4) };
        }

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

        let machine = self.machine;
        let installed = self.plugins.iter().filter(|p| !p.bundle_paths().is_empty() && p.installer(machine).is_some()).count();
        let remove_label = if self.removing {
            "Removing...".into()
        } else if self.remove_armed {
            format!("Confirm remove ({installed})")
        } else {
            "Remove all".into()
        };
        self.set_label(id::REMOVE_ALL, remove_label);

        let selected_installed = self.selected_plugin().is_some_and(|p| !p.bundle_paths().is_empty());
        let remove_one_label = if self.removing {
            "Removing...".into()
        } else if !selected_installed {
            "Not installed".into()
        } else if self.remove_one_armed == Some(self.selected) {
            "Confirm remove".into()
        } else {
            "Remove selected".into()
        };
        self.set_label(id::REMOVE_ONE, remove_one_label);
        if let Some(b) = self.buttons.iter_mut().find(|b| b.id == id::REMOVE_ONE) {
            b.colour = if selected_installed { Color(0xffb8413a) } else { Color(0xff5a5a5a) };
        }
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
            Msg::Downloaded { target, asset, result } => {
                let outcome = match result {
                    Ok(path) => {
                        self.status = format!("Downloaded and checked {asset}.");
                        Download::Verified { asset, path }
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
        match (&p.download, &p.install) {
            (Download::Verified { .. }, InstallState::Idle) if has_archive => {
                self.start_install(idx);
                true
            }
            (Download::Verified { .. }, _) => {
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
            id::MANAGER => {
                let plan = self.manager.action(self.machine);
                let release = self.manager.release().cloned();
                match plan.action {
                    ButtonAction::None => {}
                    ButtonAction::Download => {
                        if let Some(r) = release {
                            let installer = r.installer(self.machine.platform, self.machine.cpu).cloned();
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

    /// Remove all: the first press arms it and names what it will remove; the second removes the
    /// bundle folders of every OpenGrid plugin that is installed, after the administrator prompt.
    fn remove_all(&mut self) {
        // Only plugins with a published installer for this system are removed, so every removed
        // plugin can be reinstalled from the site. The scan already limits bundles to the system folders.
        let machine = self.machine;
        let (reinstallable, kept): (Vec<&Plugin>, Vec<&Plugin>) =
            self.plugins.iter().filter(|p| !p.bundle_paths().is_empty()).partition(|p| p.installer(machine).is_some());
        let kept_names: Vec<String> = kept.iter().map(|p| p.name.clone()).collect();
        let paths: Vec<std::path::PathBuf> = reinstallable.iter().flat_map(|p| p.bundle_paths()).collect();
        if self.removing {
            return;
        }
        if paths.is_empty() {
            self.remove_armed = false;
            self.status = if kept_names.is_empty() {
                "No OpenGrid plugins are installed.".into()
            } else {
                format!("Not removed, no published installer for this system: {}.", kept_names.join(", "))
            };
            return;
        }
        if !self.remove_armed {
            self.remove_armed = true;
            let skipped = if kept_names.is_empty() { String::new() } else { format!(" Kept (no published installer): {}.", kept_names.join(", ")) };
            self.status = format!("Press Remove all again to delete {} plugin folder(s) from the system folders.{skipped}", paths.len());
            return;
        }
        self.remove_armed = false;
        if self.dry_run {
            self.status = format!("(dry run) would remove {} folder(s): {}", paths.len(), paths.iter().map(|p| p.display().to_string()).collect::<Vec<_>>().join(", "));
            return;
        }
        let Some(work) = self.work.clone() else {
            self.status = "Demo data: removal is off in this mode.".into();
            return;
        };
        self.removing = true;
        self.status = format!("Removing {} plugin folder(s). Approve the system prompt.", paths.len());
        tasks::remove_bundles(&work, paths);
    }

    /// Remove selected: the first press arms it and names the plugin, the second removes that
    /// plugin's bundle folders from the system folders, after the administrator prompt.
    fn remove_selected(&mut self) {
        if self.removing {
            return;
        }
        let machine = self.machine;
        let Some(p) = self.selected_plugin() else { return };
        let name = p.name.clone();
        let paths = p.bundle_paths();
        let reinstallable = p.installer(machine).is_some();
        if paths.is_empty() {
            self.remove_one_armed = None;
            self.status = format!("{name} is not installed.");
            return;
        }
        if self.remove_one_armed != Some(self.selected) {
            self.remove_one_armed = Some(self.selected);
            let warning = if reinstallable { String::new() } else { " It has no published installer for this system, so it cannot be reinstalled from here.".into() };
            self.status = format!("Press Remove selected again to delete {} {name} folder(s) from the system folders.{warning}", paths.len());
            return;
        }
        self.remove_one_armed = None;
        if self.dry_run {
            self.status = format!("(dry run) would remove {} folder(s): {}", paths.len(), paths.iter().map(|p| p.display().to_string()).collect::<Vec<_>>().join(", "));
            return;
        }
        let Some(work) = self.work.clone() else {
            self.status = "Demo data: removal is off in this mode.".into();
            return;
        };
        self.removing = true;
        self.status = format!("Removing {name} ({} folder(s)). Approve the system prompt.", paths.len());
        tasks::remove_bundles(&work, paths);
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
        let path = match &p.download {
            Download::Verified { path, .. } => path.clone(),
            _ => return,
        };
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
            tasks::install_archive(&work, idx, path, archive.installs.clone());
        }
    }

    fn open_download(&mut self, target: Target) {
        let (path, kind) = match target {
            Target::Plugin(i) => match &self.plugins[i].download {
                Download::Verified { path, .. } => (path.clone(), self.plugins[i].installer(self.machine).map(|a| a.kind)),
                _ => return,
            },
            Target::Manager => match &self.manager.download {
                Download::Verified { path, .. } => (path.clone(), self.manager.release().and_then(|r| r.installer(self.machine.platform, self.machine.cpu)).map(|a| a.kind)),
                _ => return,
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

    /// Draws the tree rows that fit in the list, one plugin with its two builds at a time.
    fn paint_tree(&self, scene: &mut Scene) {
        let inner = Rect::new(layout::LIST.x, layout::LIST.y, layout::LIST.w, layout::LIST.h);
        scene.clip_round(inner, 6.0);
        let mut top = layout::TREE_TOP - self.scroll;
        for (i, p) in self.plugins.iter().enumerate() {
            let selected = i == self.selected;
            let row_h = layout::PLUGIN_ROW;
            if selected {
                scene.fill_round(Rect::new(layout::LIST.x + 6.0, top - 2.0, layout::LIST.w - 12.0, row_h), 4.0, Color(0x3339f2ff), Color(0x1139f2ff), true);
            }
            let name = match p.release() {
                Some(r) => format!("{}  {}", p.name, r.version),
                None => p.name.clone(),
            };
            let colour = if selected { INK } else { MUTED };
            scene.text(Point::new(layout::LIST.x + PAD, top + row_h / 2.0), text::ellipsize(&name, TEXT, layout::LIST.w - 2.0 * PAD), colour, TEXT, false);
            top += row_h;
            for modern in [true, false] {
                let builds = p.builds(self.machine);
                let build = builds.iter().find(|b| b.modern == modern);
                let (label, colour) = match build {
                    Some(b) if b.runnable && modern => ("Modern".to_string(), CYAN),
                    Some(b) if b.runnable => (
                        match &b.min_os {
                            Some(v) => format!("Legacy from {v}"),
                            None => "Legacy".to_string(),
                        },
                        ACID,
                    ),
                    Some(_) if modern => ("Modern, needs a newer system".to_string(), GREY),
                    Some(b) => (
                        format!("Legacy needs {}", b.min_os.as_ref().map(|v| v.to_string()).unwrap_or_default()),
                        GREY,
                    ),
                    None => (format!("{} not published", if modern { "Modern" } else { "Legacy" }), GREY),
                };
                scene.text(Point::new(layout::LIST.x + 2.0 * PAD, top + layout::BUILD_ROW / 2.0), text::ellipsize(&label, TEXT, layout::LIST.w - 3.0 * PAD), colour, TEXT, false);
                top += layout::BUILD_ROW;
            }
        }
        scene.pop_clip();
    }

    fn paint_detail(&self, scene: &mut Scene) {
        let r = layout::DETAIL;
        scene.clip_round(r, 6.0);
        let body = self.text(id::DETAIL).unwrap_or_else(|| "No plugins in the catalogue.".into());
        let lh = text::line_height(TEXT);
        let width = r.w - 2.0 * PAD - 30.0;
        let mut y = r.y + PAD + lh / 2.0;
        for line in body.lines() {
            let colour = if line.starts_with("- ") { CYAN } else if line.starts_with("Status:") { AMBER } else { INK };
            for wrapped in text::wrap(line, TEXT, width) {
                scene.text(Point::new(r.x + PAD, y), wrapped, colour, TEXT, false);
                y += lh;
            }
        }
        scene.pop_clip();
    }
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

/// The background panels in base layout coordinates.
fn paint_background(scene: &mut Scene) {
    for r in [layout::LIST, layout::DETAIL] {
        scene.fill_round(r, 4.0, Color(0xff121212), Color(0xff121212), true);
        scene.stroke_round(r, 4.0, Color(0xff3a3a3a), 1.0);
    }
}

impl GuiApp {
    fn paint_content(&mut self, scene: &mut Scene) {
        paint_background(scene);
        paint_logo(scene, Point::new(28.0, 8.0), 34.0);
        scene.text(Point::new(74.0, 40.0), "OpenGrid Plugin Manager", INK, 24.0, false);
        scene.text(Point::new(28.0, 84.0), text::ellipsize(&self.manager.status_line(), TEXT, WIDTH as f32 - 56.0), MUTED, TEXT, false);
        self.paint_tree(scene);
        self.paint_detail(scene);
        self.ui.paint(scene);
        for b in &self.buttons {
            paint_button(scene, b, self.hover == Some(b.id));
        }
        let status = text::ellipsize(&self.status, TEXT, WIDTH as f32 - 48.0);
        scene.text(Point::new(24.0, layout::STATUS_Y), status, INK, TEXT, false);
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
        if let Event::Tick { .. } = e {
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
            return changed;
        }
        if let Event::MouseWheel { x, y, dy } = e {
            if layout::LIST.contains(Point::new(x, y)) {
                let max = (self.content_height() - layout::LIST.h + 24.0).max(0.0);
                self.scroll = (self.scroll - dy * layout::BUILD_ROW).clamp(0.0, max);
                return true;
            }
        }
        if let Event::MouseDown { x, y } = e {
            if let Some(row) = self.row_at(x, y) {
                let idx = match row {
                    Row::Plugin(i) | Row::Build { plugin: i, .. } => i,
                };
                self.selected = idx;
                self.remove_one_armed = None;
                self.refresh();
                return true;
            }
        }
        if let Event::MouseMove { x, y } = e {
            let hover = self.button_at(x, y);
            let changed = hover != self.hover;
            self.hover = hover;
            return changed;
        }
        if let Event::MouseDown { x, y } = e {
            if let Some(button) = self.button_at(x, y) {
                if button != id::REMOVE_ALL {
                    self.remove_armed = false;
                }
                if button != id::REMOVE_ONE {
                    self.remove_one_armed = None;
                }
                self.press(button);
                return true;
            }
        }
        let response = self.ui.event(e);
        response.redraw
    }

    fn paint(&mut self, scene: &mut Scene, width: f32, height: f32) {
        let sx = width / WIDTH as f32;
        let sy = height / HEIGHT as f32;
        let s = sx.min(sy);
        let dx = ((width - WIDTH as f32 * s) / 2.0).max(0.0);
        let dy = ((height - HEIGHT as f32 * s) / 2.0).max(0.0);
        self.view_scale = s;
        self.view_offset = (dx, dy);

        scene.fill_rect(Rect::new(0.0, 0.0, width, height), Color(0xff333333), Color(0xff333333), true);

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
