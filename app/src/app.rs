//! The window: a plugin list, a detail panel, the action buttons and a status line, on
//! goodlookindri-shell. The window owns the plugin state and turns button presses into work,
//! hand-offs and state changes. Background results arrive on the tick and are applied here.

use crate::handoff::{self, Command};
use crate::model::{ButtonAction, CatalogEntry, Download, InstallState, Latest, Machine, Manager, Plugin};
use crate::tasks::{self, Msg, Target, Work};
use goodlookindri::color::Color;
use goodlookindri::hardware::draw_panel;
use goodlookindri::scene::{Point, Rect, Scene};
use goodlookindri::switches::PushStyle;
use goodlookindri_shell::ui::{Action, Kind, Ui, Widget};
use goodlookindri_shell::{App, Config, Event};
use ogpm_manifest::{Status, Version};
use ogpm_scan::Roots;
use ogpm_updater::{Cache, Client};
use std::sync::mpsc::{channel, Receiver};
use std::sync::Arc;

pub const WIDTH: u32 = 880;
pub const HEIGHT: u32 = 560;
const USER_AGENT: &str = concat!("OpenGridPluginManager/", env!("CARGO_PKG_VERSION"));
const DEFAULT_SELF_REPO: &str = "MistaMin/OpenGridPluginManager";

pub mod id {
    pub const CHECK: u32 = 1;
    pub const ACTION: u32 = 2;
    pub const MANAGER: u32 = 3;
    pub const QUIT: u32 = 4;
    pub const LAMP: u32 = 5;
    pub const BAR: u32 = 6;
    pub const LIST: u32 = 7;
    pub const DETAIL: u32 = 8;
    pub const STATUS: u32 = 9;
    pub const MANAGER_LINE: u32 = 10;
}

const INK: Color = Color(0xffe8e2d0);
const MUTED: Color = Color(0xffa8a99f);
const GREEN: Color = Color(0xff5be85a);
const AMBER: Color = Color(0xffff9a1f);
const GREY: Color = Color(0xff7b818a);

pub struct GuiApp {
    ui: Ui,
    plugins: Vec<Plugin>,
    manager: Manager,
    selected: usize,
    status: String,
    machine: Machine,
    rx: Receiver<Msg>,
    work: Option<Work>,
    dry_run: bool,
}

/// Options that come from the command line and the environment.
pub struct Options {
    pub dry_run: bool,
    pub self_repo: String,
    /// Base address of a static release index (OGPM_INDEX). None means GitHub.
    pub index: Option<String>,
}

impl Options {
    pub fn from_env(dry_run: bool) -> Options {
        Options {
            dry_run: dry_run || std::env::var("OGPM_DRY_RUN").is_ok_and(|v| v == "1"),
            self_repo: std::env::var("OGPM_SELF_REPO").unwrap_or_else(|_| DEFAULT_SELF_REPO.to_string()),
            index: std::env::var("OGPM_INDEX").ok().filter(|s| !s.is_empty()),
        }
    }
}

pub fn config(smoke_ms: Option<u64>) -> Config {
    Config { title: "OpenGrid Plugin Manager".into(), width: WIDTH, height: HEIGHT, smoke_ms }
}

fn build_ui() -> Ui {
    let button = |id, rect: Rect, label: &str, style| Widget::new(id, rect, Kind::Button { label: label.into(), colour: Color(0xffd98a3d), style });
    Ui::new(vec![
        Widget::new(id::MANAGER_LINE, Rect::new(24.0, 34.0, 832.0, 30.0), Kind::Text { body: String::new(), colour: MUTED }),
        Widget::new(id::LIST, Rect::new(24.0, 76.0, 300.0, 370.0), Kind::List { rows: vec![], selected: 0, top: 0 }),
        Widget::new(id::DETAIL, Rect::new(340.0, 76.0, 516.0, 350.0), Kind::Text { body: String::new(), colour: INK }),
        Widget::new(id::LAMP, Rect::new(838.0, 86.0, 14.0, 14.0), Kind::Lamp { colour: GREY, lit: false }),
        Widget::new(id::BAR, Rect::new(340.0, 436.0, 516.0, 10.0), Kind::Bar { value: 0.0, colour: GREEN }),
        button(id::CHECK, Rect::new(24.0, 462.0, 120.0, 34.0), "Check now", PushStyle::Square),
        button(id::ACTION, Rect::new(340.0, 462.0, 250.0, 34.0), "Checking...", PushStyle::Square),
        button(id::MANAGER, Rect::new(600.0, 462.0, 190.0, 34.0), "Checking...", PushStyle::Flat),
        button(id::QUIT, Rect::new(800.0, 462.0, 56.0, 34.0), "Quit", PushStyle::Flat),
        Widget::new(id::STATUS, Rect::new(24.0, 506.0, 832.0, 40.0), Kind::Text { body: String::new(), colour: INK }),
    ])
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
        let mut app = GuiApp {
            ui: build_ui(),
            plugins,
            manager,
            selected: 0,
            status: String::new(),
            machine: work.machine,
            rx,
            work: Some(work),
            dry_run,
        };
        app.refresh();
        app
    }

    /// Offline app with fixed data. Downloads and checks are off.
    pub fn demo(plugins: Vec<Plugin>, manager: Manager, dry_run: bool) -> GuiApp {
        let (_tx, rx) = channel();
        let mut app = GuiApp {
            ui: build_ui(),
            plugins,
            manager,
            selected: 0,
            status: "Demo data: nothing is checked or downloaded in this mode.".into(),
            machine: Machine::current(),
            rx,
            work: None,
            dry_run,
        };
        app.refresh();
        app
    }

    /// Checks every plugin and the manager's own repository again.
    pub fn check_all(&mut self) {
        let Some(work) = self.work.clone() else { return };
        for (idx, p) in self.plugins.iter_mut().enumerate() {
            p.latest = Latest::Checking;
            tasks::check_plugin(&work, idx, &p.name, &p.repo, &p.bundle);
        }
        tasks::check_manager(&work, &self.manager.repo);
        self.status = format!("Checking {} plugins and the manager...", self.plugins.len());
        self.refresh();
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
                // Only the check's own status is replaced; an install result stays until the next action.
                let all_done = self.plugins.iter().all(|p| !matches!(p.latest, Latest::Checking | Latest::Unchecked));
                if all_done && self.status.starts_with("Checking") {
                    self.status = "Checked all plugins.".into();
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
                    }
                    Err(reason) => {
                        p.install = InstallState::Failed(reason.clone());
                        self.status = format!("Install failed: {reason}");
                    }
                }
            }
            Msg::Downloaded { target, asset, result } => {
                let outcome = match result {
                    Ok(path) => {
                        self.status = format!("Downloaded and checked {asset}. Press the button to open it.");
                        Download::Verified { asset, path }
                    }
                    Err(reason) => {
                        self.status = format!("Download of {asset} failed: {reason}");
                        Download::Failed { asset, reason }
                    }
                };
                *self.download_mut(target) = outcome;
            }
        }
        self.refresh();
    }

    /// Applies one background result. The tick does this for every message that has arrived.
    pub fn apply_msg(&mut self, msg: Msg) {
        self.apply(msg);
    }

    fn download_mut(&mut self, target: Target) -> &mut Download {
        match target {
            Target::Plugin(i) => &mut self.plugins[i].download,
            Target::Manager => &mut self.manager.download,
        }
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

    /// The text of a text widget, for tests and for the window's own checks.
    pub fn text(&self, widget: u32) -> Option<String> {
        self.ui.widgets().iter().find(|w| w.id == widget).and_then(|w| match &w.kind {
            Kind::Text { body, .. } => Some(body.clone()),
            _ => None,
        })
    }

    /// The label of a button widget.
    pub fn button_label(&self, widget: u32) -> Option<String> {
        self.ui.widgets().iter().find(|w| w.id == widget).and_then(|w| match &w.kind {
            Kind::Button { label, .. } => Some(label.clone()),
            _ => None,
        })
    }

    fn selected_plugin(&self) -> Option<&Plugin> {
        self.plugins.get(self.selected)
    }

    /// Pushes the current state into the widgets.
    fn refresh(&mut self) {
        let m = self.machine;
        let rows: Vec<String> = self.plugins.iter().map(|p| p.list_row()).collect();
        let selected = self.selected;
        if let Some(Kind::List { rows: r, selected: s, .. }) = self.ui.kind_mut(id::LIST) {
            *r = rows;
            *s = selected;
        }
        let detail = match self.selected_plugin() {
            Some(p) => p.detail(m),
            None => "No plugins in the catalogue.".to_string(),
        };
        set_text(&mut self.ui, id::DETAIL, detail);
        set_text(&mut self.ui, id::STATUS, self.status.clone());
        set_text(&mut self.ui, id::MANAGER_LINE, self.manager.status_line());

        let (lit, colour) = match self.selected_plugin().and_then(|p| p.status()) {
            Some(Status::UpToDate) | Some(Status::AheadOfRelease) => (true, GREEN),
            Some(Status::UpdateAvailable) => (true, AMBER),
            Some(Status::NotInstalled) => (true, GREY),
            Some(Status::Unknown) => (true, AMBER),
            None => (false, GREY),
        };
        if let Some(Kind::Lamp { colour: c, lit: l }) = self.ui.kind_mut(id::LAMP) {
            *c = colour;
            *l = lit;
        }
        let progress = self.selected_plugin().map(|p| p.progress()).unwrap_or(0.0);
        if let Some(Kind::Bar { value, .. }) = self.ui.kind_mut(id::BAR) {
            *value = progress;
        }
        let action_label = self.selected_plugin().map(|p| p.action(m).label).unwrap_or_default();
        set_button(&mut self.ui, id::ACTION, action_label);
        set_button(&mut self.ui, id::MANAGER, self.manager.action(m).label);
        let checking = self.plugins.iter().any(|p| matches!(p.latest, Latest::Checking));
        set_button(&mut self.ui, id::CHECK, if checking { "Checking...".into() } else { "Check now".into() });
    }

    fn press(&mut self, button: u32) {
        match button {
            id::CHECK => {
                if self.work.is_some() {
                    self.check_all();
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
        tasks::install_archive(&work, idx, path, archive.installs.clone());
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

}

fn set_text(ui: &mut Ui, id: u32, body: String) {
    if let Some(Kind::Text { body: b, .. }) = ui.kind_mut(id) {
        *b = body;
    }
}

fn set_button(ui: &mut Ui, id: u32, label: String) {
    if let Some(Kind::Button { label: l, .. }) = ui.kind_mut(id) {
        *l = label;
    }
}

impl App for GuiApp {
    fn event(&mut self, e: Event) -> bool {
        if let Event::Tick { .. } = e {
            let mut changed = false;
            while let Ok(msg) = self.rx.try_recv() {
                self.apply(msg);
                changed = true;
            }
            return changed;
        }
        let response = self.ui.event(e);
        match response.action {
            Some(Action::Selected { id: list, index }) if list == id::LIST => {
                self.selected = index;
                self.refresh();
            }
            Some(Action::Pressed(button)) => self.press(button),
            _ => {}
        }
        response.redraw
    }

    fn paint(&mut self, scene: &mut Scene, width: f32, height: f32) {
        draw_panel(scene, Rect::new(0.0, 0.0, width, height), Color(0xff4a4f55), Color(0xff2a2d31), 1);
        scene.text(Point::new(24.0, 26.0), "OPENGRID PLUGIN MANAGER", INK, 16.0, false);
        self.ui.paint(scene);
    }
}
