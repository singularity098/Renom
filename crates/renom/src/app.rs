//! What drives the window: the folder listed, the selection, the new names
//! worked out as the panels change, the folder tree, the menus and
//! dialogs, and renaming (with undo).

use renom_core::files::{self, FileInfo, SortKey, SortOptions};
use renom_core::remote;
use renom_core::rename::{self, Status};
use renom_core::rules::{Counter, Env, NewName, Rules, Trace};
use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel};
use std::cell::RefCell;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Duration;

use crate::settings::{Settings, WindowPlace};
use crate::update;
use crate::{sync, App as AppGlobal, FileRow, Files, MainWindow, MenuEntry, PreviewRow, Theme, Tree, TreeRow, R};

macro_rules! on {
    ($app:expr, $target:expr, $method:ident, |$a:ident $(, $arg:ident : $t:ty)*| $body:expr) => {{
        let weak = Rc::downgrade(&$app);
        $target.$method(move |$($arg: $t),*| {
            if let Some(app) = weak.upgrade() {
                match app.try_borrow_mut() {
                    Ok(mut guard) => {
                        let $a: &mut App = &mut guard;
                        $body;
                    }
                    Err(_) => log::warn!("ignored a re-entrant call to {}", stringify!($method)),
                }
            }
        });
    }};
}

const ZOOMS: [f32; 9] = [0.8, 0.9, 1.0, 1.1, 1.2, 1.3, 1.5, 1.75, 2.0];

fn ss(s: impl AsRef<str>) -> SharedString {
    s.as_ref().into()
}

/// A message's first letter in capitals.
fn capitalised(s: &str) -> String {
    let mut c = s.chars();
    c.next().map(|f| f.to_uppercase().chain(c).collect()).unwrap_or_default()
}

fn home() -> PathBuf {
    std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("/"))
}

/// A path as people read it: the home folder as ~, a network folder as
/// its address (smb://nas/photos rather than kio-fuse's folder for it).
fn tilde(p: &Path) -> String {
    if let Some(url) = remote::url_of(p) {
        return url;
    }
    let h = home();
    match p.strip_prefix(&h) {
        Ok(rest) if rest.as_os_str().is_empty() => "~".into(),
        Ok(rest) if h != Path::new("/") => format!("~/{}", rest.display()),
        _ => p.display().to_string(),
    }
}

fn icon_for(f: &FileInfo) -> i32 {
    if f.is_dir {
        return 0;
    }
    let ext = Path::new(&f.name)
        .extension()
        .map(|e| e.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    match ext.as_str() {
        "jpg" | "jpeg" | "png" | "gif" | "bmp" | "webp" | "tif" | "tiff" | "heic" | "heif" | "avif" | "svg"
        | "nef" | "cr2" | "cr3" | "arw" | "dng" | "orf" | "rw2" | "raw" | "ico" | "xcf" | "psd" => 2,
        "mp3" | "flac" | "ogg" | "oga" | "opus" | "wav" | "m4a" | "aac" | "wma" | "aiff" | "ape" | "mid" | "midi" => 3,
        "mp4" | "mkv" | "avi" | "mov" | "webm" | "wmv" | "m4v" | "mpg" | "mpeg" | "flv" | "3gp" | "ts" => 4,
        "pdf" | "doc" | "docx" | "odt" | "txt" | "md" | "rtf" | "xls" | "xlsx" | "ods" | "csv" | "ppt" | "pptx"
        | "odp" | "epub" | "mobi" | "djvu" | "tex" => 5,
        "zip" | "rar" | "7z" | "tar" | "gz" | "bz2" | "xz" | "zst" | "tgz" | "iso" | "deb" | "rpm" | "cab" => 6,
        "rs" | "py" | "js" | "c" | "h" | "cpp" | "hpp" | "sh" | "json" | "toml" | "yaml" | "yml" | "html"
        | "css" | "java" | "go" | "rb" | "php" | "lua" | "xml" | "kt" | "swift" | "slint" => 7,
        _ => 1,
    }
}

fn is_viewable(f: &FileInfo) -> bool {
    let ext = Path::new(&f.name)
        .extension()
        .map(|e| e.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    !f.is_dir && matches!(ext.as_str(), "jpg" | "jpeg" | "png" | "gif" | "bmp" | "svg" | "webp" | "ico")
}

fn date(t: Option<chrono::NaiveDateTime>) -> String {
    t.map(|t| t.format("%Y-%m-%d %H:%M").to_string()).unwrap_or_default()
}

#[derive(Clone, Debug, Default, PartialEq)]
struct Preview {
    new_name: String,
    /// As FileRow.state.
    state: i32,
    problem: String,
}

struct Node {
    /// Empty for a network place not opened yet.
    path: PathBuf,
    /// A network place's address (Dolphin's Places).
    url: Option<String>,
    name: String,
    depth: i32,
    expanded: bool,
    has_children: bool,
    root: bool,
    /// The Remote group: no folder of its own, it holds the network places.
    group: bool,
}

/// A renaming worked out: the entries (indexes into `files`), their new
/// names, and what is to be done to them, by which rules.
struct Planned {
    sel: Vec<usize>,
    names: Vec<NewName>,
    items: Vec<rename::Item>,
    /// The number the numbering would go on with.
    next: Option<i64>,
    rules: Rules,
}

/// What the question dialog is asking.
#[derive(Clone, Debug, PartialEq)]
enum Pending {
    Rename,
    Undo,
    Overwrite,
}

/// What the larger text editor is editing.
#[derive(Clone, Debug, PartialEq)]
enum Editing {
    Translations,
    JavaScript,
    Condition,
    DuplicateFormat,
}

#[derive(Clone, Debug, PartialEq)]
enum Listing {
    Info,
    Rename,
}

pub struct App {
    ui: slint::Weak<MainWindow>,
    settings: Settings,
    rules: Rules,
    /// The rules last loaded or saved as a preset (Revert).
    saved_rules: Rules,
    preset_path: Option<PathBuf>,
    folder: PathBuf,
    back: Vec<PathBuf>,
    forward: Vec<PathBuf>,
    files: Vec<FileInfo>,
    /// The entries (indexes into `files`) in the order they are numbered
    /// and renamed in: as sorted, or as moved by hand since.
    base: Vec<usize>,
    /// Display row → index into `files`: `base`, or that arranged by the new
    /// names. (Those come from the numbers, so numbering must not follow
    /// this order: each would change the other.)
    order: Vec<usize>,
    /// Entries were moved by hand: the new names don't arrange them again.
    by_hand: bool,
    /// The folder `files` is of.
    listed: PathBuf,
    /// By index into `files`.
    selected: Vec<bool>,
    previews: Vec<Preview>,
    /// The display row a Shift+click goes from.
    anchor: Option<usize>,
    cursor: Option<usize>,
    rows: Rc<VecModel<FileRow>>,
    tree: Vec<Node>,
    tree_rows: Rc<VecModel<TreeRow>>,
    pending: Option<Pending>,
    editing: Option<Editing>,
    listing: Listing,
    clipboard: Option<arboard::Clipboard>,
    preview_timer: slint::Timer,
    toast_timer: slint::Timer,
    update_timer: slint::Timer,
    fullscreen: bool,
    window_kept: bool,
    errors: usize,
    changing: usize,
    rule_error: String,
}

thread_local! {
    static APP: RefCell<std::rc::Weak<RefCell<App>>> = RefCell::new(std::rc::Weak::new());
}

/// What the command line opened the window with.
#[derive(Default)]
pub struct Start {
    pub paths: Vec<PathBuf>,
    pub rules: Option<Rules>,
    pub preset: Option<PathBuf>,
}

impl App {
    pub fn start(ui: &MainWindow, settings: Settings, start: Start) -> anyhow::Result<Rc<RefCell<App>>> {
        let rules = start
            .rules
            .clone()
            .unwrap_or_default();
        let app = Rc::new(RefCell::new(App {
            ui: ui.as_weak(),
            settings,
            saved_rules: rules.clone(),
            rules,
            preset_path: start.preset.clone(),
            folder: PathBuf::new(),
            back: vec![],
            forward: vec![],
            files: vec![],
            base: vec![],
            order: vec![],
            by_hand: false,
            listed: PathBuf::new(),
            selected: vec![],
            previews: vec![],
            anchor: None,
            cursor: None,
            rows: Rc::new(VecModel::default()),
            tree: vec![],
            tree_rows: Rc::new(VecModel::default()),
            pending: None,
            editing: None,
            listing: Listing::Info,
            clipboard: None,
            preview_timer: slint::Timer::default(),
            toast_timer: slint::Timer::default(),
            update_timer: slint::Timer::default(),
            fullscreen: false,
            window_kept: false,
            errors: 0,
            changing: 0,
            rule_error: String::new(),
        }));
        APP.with(|a| *a.borrow_mut() = Rc::downgrade(&app));
        Self::wire(&app, ui);
        {
            let mut a = app.borrow_mut();
            a.init_ui();
            // The folder: the one given, a file's own, the preset's, the
            // last one, or home.
            let (folder, select) = folder_and_selection(&start.paths);
            let folder = folder
                .or_else(|| {
                    start.preset.as_ref().and_then(|p| renom_core::preset::load(p).ok()).and_then(|p| {
                        let f = PathBuf::from(p.folder);
                        f.is_dir().then_some(f)
                    })
                })
                .or_else(|| {
                    let f = PathBuf::from(&a.settings.folder);
                    (!a.settings.folder.is_empty() && f.is_dir()).then_some(f)
                })
                .unwrap_or_else(home);
            a.go(&folder, false);
            a.select_paths(&select);
        }
        // As big as it was last time, and maximised if it was.
        if let Some(p) = app.borrow().settings.window.filter(|p| p.width >= 600 && p.height >= 400 && p.width < 20000) {
            ui.set_start_width(p.width as f32);
            ui.set_start_height(p.height as f32);
        }
        if app.borrow().settings.maximized {
            ui.window().set_maximized(true);
            ui.set_window_maximized(true);
        }
        let place = app.borrow().settings.window;
        let maximized = app.borrow().settings.maximized;
        let weak = Rc::downgrade(&app);
        slint::Timer::single_shot(Duration::ZERO, move || {
            if let Some(app) = weak.upgrade() {
                if let Ok(a) = app.try_borrow() {
                    a.apply_zoom();
                    let ui = a.ui();
                    ui.set_window_maximized(ui.window().is_maximized() || maximized);
                    // Where it was, in case the window manager didn't take
                    // the place asked for as the window was made.
                    if !maximized {
                        if let Some((Some(x), Some(y))) = place.map(|p| (p.x, p.y)) {
                            a.with_winit(|w| {
                                w.set_outer_position(slint::winit_030::winit::dpi::PhysicalPosition::new(x, y));
                            });
                        }
                    }
                }
            }
            if let Some(app) = weak.upgrade() {
                App::watch_window(&app, &app.borrow().ui());
            }
        });
        // The tree scrolls to the folder shown only once it has a height.
        for wait in [150, 600] {
            let weak = ui.as_weak();
            slint::Timer::single_shot(Duration::from_millis(wait), move || {
                if let Some(ui) = weak.upgrade() {
                    let t = ui.global::<Tree>();
                    t.set_reveal_serial(t.get_reveal_serial().wrapping_add(1));
                }
            });
        }
        // Maximised as asked when the window was made, it can be put back
        // at once: Slint takes the first resize (sent before the window
        // manager has maximised it) as being unmaximised and passes that on.
        // So once it is up, it is maximised again if it isn't.
        if maximized {
            for wait in [150, 600] {
                let weak = Rc::downgrade(&app);
                slint::Timer::single_shot(Duration::from_millis(wait), move || {
                    let Some(app) = weak.upgrade() else { return };
                    let Ok(a) = app.try_borrow() else { return };
                    let mut is = true;
                    a.with_winit(|w| is = w.is_maximized());
                    if !is && !a.fullscreen {
                        let ui = a.ui();
                        ui.window().set_maximized(true);
                        a.with_winit(|w| w.set_maximized(true));
                        ui.set_window_maximized(true);
                    }
                });
            }
        }
        let weak = Rc::downgrade(&app);
        ui.window().on_close_requested(move || {
            if let Some(app) = weak.upgrade() {
                if let Ok(mut a) = app.try_borrow_mut() {
                    a.shutdown();
                }
            }
            slint::CloseRequestResponse::HideWindow
        });
        Ok(app)
    }

    fn ui(&self) -> MainWindow {
        self.ui.upgrade().expect("the window is gone")
    }

    fn with_winit(&self, f: impl FnOnce(&slint::winit_030::winit::window::Window)) {
        use slint::winit_030::WinitWindowAccessor;
        self.ui().window().with_winit_window(f);
    }

    /// Once the window manager has taken a move or resize over, the
    /// button's release goes to it: the element pressed is let go of here.
    fn release_pointer(&self) {
        let weak = self.ui.clone();
        slint::Timer::single_shot(Duration::ZERO, move || {
            let Some(ui) = weak.upgrade() else { return };
            let w = ui.window();
            w.dispatch_event(slint::platform::WindowEvent::PointerReleased {
                position: slint::LogicalPosition::new(-1.0, -1.0),
                button: slint::platform::PointerEventButton::Left,
            });
            w.dispatch_event(slint::platform::WindowEvent::PointerExited);
        });
    }

    fn wire(app: &Rc<RefCell<App>>, ui: &MainWindow) {
        let r = ui.global::<R>();
        on!(app, r, on_changed, |a| a.rules_changed());
        on!(app, r, on_relist, |a| {
            let before = a.rules.filters.clone();
            a.rules = sync::read(&a.ui(), &a.rules);
            if a.rules.filters != before {
                a.relist(true);
            }
        });
        on!(app, r, on_reset, |a, panel: i32| {
            a.rules = sync::read(&a.ui(), &a.rules);
            let filters = a.rules.filters.clone();
            sync::reset_panel(&mut a.rules, panel);
            sync::write(&a.ui(), &a.rules);
            if a.rules.filters != filters {
                a.relist(true);
            } else {
                a.refresh_now();
            }
        });
        on!(app, r, on_browse_location, |a| {
            let mut d = rfd::FileDialog::new().set_title("Copy or move the files to");
            d = d.set_directory(&a.folder);
            if let Some(dir) = d.pick_folder() {
                a.ui().global::<R>().set_loc_path(ss(dir.to_string_lossy()));
                if a.rules.location.mode == renom_core::rules::LocationMode::None {
                    a.ui().global::<R>().set_loc_mode(1);
                }
                a.rules_changed();
            }
        });
        on!(app, r, on_edit, |a, what: SharedString| a.open_editor(&what));

        let f = ui.global::<Files>();
        on!(app, f, on_click, |a, row: i32, ctrl: bool, shift: bool| a.click(row, ctrl, shift));
        on!(app, f, on_activate, |a, row: i32| a.activate(row));
        on!(app, f, on_sort_by, |a, key: i32| a.sort_by(key));
        on!(app, f, on_context, |a, row: i32| {
            if let Some(&i) = a.order.get(row as usize) {
                if !a.selected[i] {
                    a.click(row, false, false);
                }
            }
        });
        on!(app, f, on_manual_rename, |a, row: i32, name: SharedString| a.manual_rename(row, &name));

        let t = ui.global::<Tree>();
        on!(app, t, on_toggle, |a, i: i32| a.tree_toggle(i as usize));
        on!(app, t, on_open, |a, i: i32| {
            if a.tree.get(i as usize).is_some_and(|n| n.group) {
                a.tree_toggle(i as usize);
            } else if a.tree.get(i as usize).is_some() && a.tree_mount(i as usize) {
                let p = a.tree[i as usize].path.clone();
                if !a.tree[i as usize].expanded {
                    a.tree_toggle(i as usize);
                }
                a.go(&p, true);
            }
        });
        on!(app, t, on_set_width, |a, w: f32| {
            a.settings.tree_width = w;
        });

        let g = ui.global::<AppGlobal>();
        on!(app, g, on_action, |a, id: SharedString| a.action(&id));
        {
            let weak = Rc::downgrade(app);
            g.on_key(move |text, ctrl, shift, alt| {
                let Some(app) = weak.upgrade() else { return false };
                let Ok(mut a) = app.try_borrow_mut() else { return false };
                a.key(&text, ctrl, shift, alt)
            });
        }
        on!(app, g, on_navigate, |a, path: SharedString| {
            let typed = path.trim();
            // A path not from the root is from the folder shown.
            match remote::resolve(typed).map(|p| a.folder.join(p)) {
                Ok(p) if p.is_dir() => a.go(&p, true),
                Ok(_) => {
                    a.toast(&format!("{typed} is not a folder"), true);
                    a.ui().global::<AppGlobal>().set_path_text(ss(tilde(&a.folder)));
                }
                Err(e) => {
                    a.toast(&capitalised(&e), true);
                    a.ui().global::<AppGlobal>().set_path_text(ss(tilde(&a.folder)));
                }
            }
        });
        on!(app, g, on_answer, |a, yes: bool| a.answer(yes));
        on!(app, g, on_editor_done, |a, ok: bool| a.editor_done(ok));
        on!(app, g, on_list_done, |a, ok: bool| {
            a.ui().global::<AppGlobal>().set_list_shown(false);
            if ok && a.listing == Listing::Rename {
                a.rename_now();
            }
            a.ui().invoke_focus_list();
        });
        on!(app, g, on_set_setting, |a, key: SharedString, v: bool| a.set_setting(&key, v));
        on!(app, g, on_set_theme, |a, i: i32| {
            a.ui().global::<Theme>().set_index(i);
            let names = a.ui().global::<Theme>().get_names();
            if let Some(n) = names.row_data(i as usize) {
                a.settings.theme = n.into();
            }
        });
        on!(app, g, on_zoom_by, |a, d: i32| a.zoom_by(d));
        on!(app, g, on_choose_log, |a| {
            if let Some(p) = rfd::FileDialog::new()
                .set_title("Log renaming to")
                .set_file_name("renom.log")
                .save_file()
            {
                a.settings.log_path = p.to_string_lossy().into_owned();
                a.sync_settings();
            }
        });
        on!(app, g, on_set_split, |a, v: f32| {
            a.settings.split = v;
        });

        on!(app, ui, on_start_drag, |a| {
            a.with_winit(|w| {
                let _ = w.drag_window();
            });
            a.release_pointer();
        });
        on!(app, ui, on_start_resize, |a, dir: SharedString| {
            use slint::winit_030::winit::window::ResizeDirection as D;
            let d = match dir.as_str() {
                "n" => D::North,
                "s" => D::South,
                "e" => D::East,
                "w" => D::West,
                "ne" => D::NorthEast,
                "nw" => D::NorthWest,
                "se" => D::SouthEast,
                _ => D::SouthWest,
            };
            a.with_winit(|w| {
                let _ = w.drag_resize_window(d);
            });
            a.release_pointer();
        });
        on!(app, ui, on_minimize_window, |a| a.ui().window().set_minimized(true));
        on!(app, ui, on_toggle_maximize, |a| {
            let ui = a.ui();
            let m = !ui.window().is_maximized();
            ui.window().set_maximized(m);
            ui.set_window_maximized(m);
        });
        on!(app, ui, on_close_window, |a| {
            a.shutdown();
            let _ = slint::quit_event_loop();
        });
        on!(app, ui, on_toggle_fullscreen, |a| a.toggle_fullscreen());
    }

    fn init_ui(&mut self) {
        let ui = self.ui();
        ui.global::<Files>().set_rows(ModelRc::from(self.rows.clone()));
        ui.global::<Tree>().set_rows(ModelRc::from(self.tree_rows.clone()));
        ui.global::<Tree>().set_width(self.settings.tree_width.max(160.0));
        let names = ui.global::<Theme>().get_names();
        let theme = (0..names.row_count())
            .find(|&i| names.row_data(i).is_some_and(|n| n == self.settings.theme.as_str()))
            .unwrap_or(0);
        ui.global::<Theme>().set_index(theme as i32);
        let g = ui.global::<AppGlobal>();
        g.set_version(ss(update::version_line(
            env!("CARGO_PKG_VERSION"),
            update::build(),
            update::channel(),
        )));
        self.start_update_check(&g);
        g.set_split(self.settings.split.clamp(0.2, 0.85));
        g.set_show_tree(self.settings.show_tree);
        sync::write(&ui, &self.rules);
        self.sync_settings();
        self.init_tree();
    }

    /// The update check (see `update.rs`).
    fn start_update_check(&mut self, g: &AppGlobal) {
        let Some(dir) = crate::settings::config_dir() else {
            return;
        };
        let watch = Rc::new(RefCell::new(update::Watch::new(
            dir.join("update.json"),
            "singularity098/renom",
            "Renom",
            env!("CARGO_PKG_VERSION"),
        )));
        let show = {
            let ui = self.ui().as_weak();
            let watch = watch.clone();
            Rc::new(move || {
                let Some(ui) = ui.upgrade() else { return };
                let g = ui.global::<AppGlobal>();
                let shown = watch.borrow_mut().shown();
                g.set_update_check(shown.check);
                g.set_update_status(shown.status.clone().into());
                g.set_update_newer(shown.newer);
                g.set_update_channel(i32::from(shown.dev));
                g.set_update_notice(ss(shown.notice));
            })
        };
        g.on_set_update_check({
            let (watch, show) = (watch.clone(), show.clone());
            move |on| {
                watch.borrow_mut().set_enabled(on);
                show();
            }
        });
        g.on_set_update_channel({
            let (watch, show) = (watch.clone(), show.clone());
            move |i| {
                watch.borrow_mut().set_dev(i == 1);
                show();
            }
        });
        g.on_check_update_now({
            let (watch, show) = (watch.clone(), show.clone());
            move || {
                watch.borrow_mut().check_now();
                show();
            }
        });
        g.on_open_update({
            let watch = watch.clone();
            move || {
                let url = watch.borrow().page_url();
                if let Err(e) = std::process::Command::new("xdg-open").arg(&url).spawn() {
                    log::warn!("could not open {url}: {e}");
                }
            }
        });
        g.on_dismiss_update({
            let (watch, show) = (watch.clone(), show.clone());
            move || {
                watch.borrow_mut().dismiss();
                show();
            }
        });
        show();
        self.update_timer.start(
            slint::TimerMode::Repeated,
            Duration::from_millis(500),
            move || {
                if watch.borrow_mut().tick() {
                    show();
                }
            },
        );
    }

    fn sync_settings(&self) {
        let ui = self.ui();
        let g = ui.global::<AppGlobal>();
        let s = &self.settings;
        g.set_confirm_before(s.confirm_before);
        g.set_confirm_after(s.confirm_after);
        g.set_auto_select(s.auto_select);
        g.set_single_instance(s.single_instance);
        g.set_log_path(ss(&s.log_path));
        g.set_show_viewer(s.show_viewer);
        g.set_zoom(self.zoom());
        let f = ui.global::<Files>();
        f.set_show_size(s.show_size);
        f.set_show_kind(s.show_kind);
        f.set_show_modified(s.show_modified);
        f.set_show_created(s.show_created);
        f.set_show_accessed(s.show_accessed);
        f.set_grid(s.grid);
        f.set_sort_key(match s.sort.key {
            SortKey::Name => 0,
            SortKey::NewName => 1,
            SortKey::Size => 2,
            SortKey::Kind => 3,
            SortKey::Modified => 4,
            SortKey::Created => 5,
            SortKey::Accessed => 6,
            SortKey::Subdir => 7,
        });
        f.set_sort_desc(s.sort.descending);
        self.sync_menus();
    }

    /// Paths handed over by a later start (another `renom`, a file
    /// manager): their folder, with the files among them selected.
    pub fn open_paths(&mut self, paths: &[PathBuf]) {
        let (folder, select) = folder_and_selection(paths);
        if let Some(folder) = folder {
            // A question still open was about the files listed until now.
            let ui = self.ui();
            let g = ui.global::<AppGlobal>();
            self.pending = None;
            g.set_ask_shown(false);
            if std::mem::replace(&mut self.listing, Listing::Info) == Listing::Rename {
                g.set_list_shown(false);
            }
            self.go(&folder, false);
            self.select_paths(&select);
        }
    }

    fn select_paths(&mut self, select: &[PathBuf]) {
        if !select.is_empty() {
            let sel: Vec<bool> = self.files.iter().map(|f| select.contains(&f.path)).collect();
            self.selected = sel;
            self.refresh_now();
        }
    }

    pub fn shutdown_public(&mut self) {
        self.shutdown();
    }

    fn shutdown(&mut self) {
        if std::mem::replace(&mut self.window_kept, true) {
            return;
        }
        self.record_place();
        self.settings.save();
    }

    /// Notes where the window is, how big, and whether it is maximised, for
    /// next time. Called as the window moves or changes size, so that the
    /// size it had before being maximised is the one kept.
    fn record_place(&mut self) {
        if self.fullscreen {
            return;
        }
        let mut place = None;
        let mut maximized = None;
        self.with_winit(|w| {
            if w.is_minimized() == Some(true) || w.fullscreen().is_some() {
                return;
            }
            let m = w.is_maximized();
            maximized = Some(m);
            if m {
                return;
            }
            // In the window system's own logical pixels (not zoomed): the
            // size the window opens at next time, at 100%.
            let k = (w.scale_factor() as f32).max(0.1);
            let size = w.inner_size();
            let at = w.outer_position().ok();
            place = Some(WindowPlace {
                x: at.map(|p| p.x),
                y: at.map(|p| p.y),
                width: (size.width as f32 / k).round() as u32,
                height: (size.height as f32 / k).round() as u32,
            });
        });
        if let Some(m) = maximized {
            self.settings.maximized = m;
            let ui = self.ui();
            if ui.get_window_maximized() != m {
                ui.set_window_maximized(m);
            }
        }
        if let Some(p) = place.filter(|p| p.width >= 600 && p.height >= 400) {
            self.settings.window = Some(p);
        }
    }

    /// Follows the window system's events Slint doesn't: the window moved,
    /// resized or (un)maximised, and Ctrl with the mouse wheel to zoom.
    fn watch_window(app: &Rc<RefCell<App>>, ui: &MainWindow) {
        use slint::winit_030::winit::event::{MouseScrollDelta, WindowEvent as W};
        use slint::winit_030::{EventResult, WinitWindowAccessor};
        let weak = Rc::downgrade(app);
        let mut ctrl = false;
        let mut wheel = 0.0f64;
        ui.window().on_winit_window_event(move |_, event| match event {
            W::ModifiersChanged(m) => {
                ctrl = m.state().control_key();
                wheel = 0.0;
                EventResult::Propagate
            }
            W::MouseWheel { delta, .. } if ctrl => {
                // A notch of the wheel is a step; a touchpad's pixels add up
                // to one.
                let steps = match delta {
                    MouseScrollDelta::LineDelta(_, y) => {
                        wheel = 0.0;
                        (*y as f64).signum() as i32
                    }
                    MouseScrollDelta::PixelDelta(p) => {
                        wheel += p.y;
                        if wheel.abs() >= 60.0 {
                            let s = wheel.signum() as i32;
                            wheel = 0.0;
                            s
                        } else {
                            0
                        }
                    }
                };
                if steps != 0 {
                    let weak = weak.clone();
                    slint::Timer::single_shot(Duration::ZERO, move || {
                        if let Some(app) = weak.upgrade() {
                            if let Ok(mut a) = app.try_borrow_mut() {
                                a.zoom_by(steps);
                            }
                        }
                    });
                }
                EventResult::PreventDefault
            }
            W::Moved(_) | W::Resized(_) => {
                let weak = weak.clone();
                slint::Timer::single_shot(Duration::ZERO, move || {
                    if let Some(app) = weak.upgrade() {
                        if let Ok(mut a) = app.try_borrow_mut() {
                            a.record_place();
                        }
                    }
                });
                EventResult::Propagate
            }
            _ => EventResult::Propagate,
        });
    }

    // ------------------------------------------------------------ zoom

    fn zoom(&self) -> f32 {
        let z = self.settings.zoom;
        if z.is_finite() {
            z.clamp(ZOOMS[0], ZOOMS[ZOOMS.len() - 1])
        } else {
            1.0
        }
    }

    fn apply_zoom(&self) {
        let ui = self.ui();
        let w = ui.window();
        let mut system = 1.0;
        self.with_winit(|win| system = win.scale_factor() as f32);
        let sf = system * self.zoom();
        ui.global::<AppGlobal>().set_zoom(self.zoom());
        if (w.scale_factor() - sf).abs() < 1e-4 {
            return;
        }
        let size = w.size();
        w.dispatch_event(slint::platform::WindowEvent::ScaleFactorChanged { scale_factor: sf });
        w.dispatch_event(slint::platform::WindowEvent::Resized {
            size: size.to_logical(sf),
        });
    }

    fn zoom_by(&mut self, d: i32) {
        let z = self.zoom();
        let nearest = ZOOMS
            .iter()
            .enumerate()
            .min_by(|a, b| (a.1 - z).abs().total_cmp(&(b.1 - z).abs()))
            .map_or(2, |(i, _)| i);
        let next = match d {
            0 => 1.0,
            _ => ZOOMS[(nearest as i32 + d.signum()).clamp(0, ZOOMS.len() as i32 - 1) as usize],
        };
        self.settings.zoom = next;
        self.apply_zoom();
        self.toast(&format!("Zoom {}%", (next * 100.0).round()), false);
    }

    fn toggle_fullscreen(&mut self) {
        self.fullscreen = !self.fullscreen;
        let ui = self.ui();
        ui.window().set_fullscreen(self.fullscreen);
        ui.set_fullscreen(self.fullscreen);
    }

    fn toast(&mut self, msg: &str, error: bool) {
        let ui = self.ui();
        ui.set_toast(ss(msg));
        ui.set_toast_error(error);
        let weak = self.ui.clone();
        self.toast_timer.start(
            slint::TimerMode::SingleShot,
            Duration::from_millis(if error { 6000 } else { 3500 }),
            move || {
                if let Some(ui) = weak.upgrade() {
                    ui.set_toast(SharedString::new());
                }
            },
        );
    }

    fn note(&mut self, title: &str, text: &str) {
        let ui = self.ui();
        let g = ui.global::<AppGlobal>();
        g.set_note_title(ss(title));
        g.set_note_text(ss(text));
        g.set_note_shown(true);
    }

    fn ask(&mut self, what: Pending, title: &str, text: &str, yes: &str, danger: bool) {
        self.pending = Some(what);
        let ui = self.ui();
        let g = ui.global::<AppGlobal>();
        g.set_ask_title(ss(title));
        g.set_ask_text(ss(text));
        g.set_ask_yes(ss(yes));
        g.set_ask_danger(danger);
        g.set_ask_shown(true);
    }

    // -------------------------------------------------------- the folder

    /// Lists `dir`; `history` keeps the folder left for Back.
    fn go(&mut self, dir: &Path, history: bool) {
        let dir = std::fs::canonicalize(dir).unwrap_or_else(|_| dir.to_path_buf());
        if history && !self.folder.as_os_str().is_empty() && self.folder != dir {
            self.back.push(self.folder.clone());
            self.forward.clear();
        }
        self.folder = dir.clone();
        self.settings.folder = dir.to_string_lossy().into_owned();
        let ui = self.ui();
        let g = ui.global::<AppGlobal>();
        g.set_path(ss(tilde(&dir)));
        g.set_path_text(ss(tilde(&dir)));
        g.set_can_back(!self.back.is_empty());
        g.set_can_forward(!self.forward.is_empty());
        self.relist(false);
        self.tree_reveal(&dir);
    }

    /// Reads the folder again; `keep` keeps the selection (by path).
    fn relist(&mut self, keep: bool) {
        let kept: HashSet<PathBuf> = if keep {
            self.selected_paths().into_iter().collect()
        } else {
            HashSet::new()
        };
        self.list_selecting(kept);
    }

    fn list_selecting(&mut self, select: HashSet<PathBuf>) {
        let ui = self.ui();
        let r = ui.global::<R>();
        ui.global::<Files>().set_editing(-1);
        r.set_mask_error(SharedString::new());
        r.set_condition_error(SharedString::new());
        let f = &self.rules.filters;
        if let Some(e) = f.mask_is_regex.then(|| files::Mask::new(&f.mask, true, f.match_case).err()).flatten() {
            r.set_mask_error(ss(&e));
            // The list (and what is selected in it) stays while the
            // expression is put right.
            if self.listed == self.folder {
                self.toast("The mask isn't a regular expression that can be read", true);
                return;
            }
        }
        #[cfg(feature = "js")]
        let condition = {
            let c = self.rules.filters.condition.trim();
            if c.is_empty() {
                None
            } else {
                match renom_core::js::Script::new(c) {
                    Ok(s) => Some(s),
                    Err(e) => {
                        r.set_condition_error(ss(&e));
                        None
                    }
                }
            }
        };
        let errors = RefCell::new(0usize);
        let test = |f: &FileInfo| -> bool {
            #[cfg(feature = "js")]
            if let Some(c) = &condition {
                return c.test(f).unwrap_or_else(|_| {
                    *errors.borrow_mut() += 1;
                    false
                });
            }
            let _ = f;
            true
        };
        match files::list(&self.folder, &self.rules.filters, Some(&test)) {
            Ok(list) => {
                self.files = list;
                self.listed = self.folder.clone();
            }
            Err(e) => {
                self.files.clear();
                self.listed = PathBuf::new();
                self.toast(&e, true);
            }
        }
        if *errors.borrow() > 0 {
            r.set_condition_error(ss(format!("The condition failed for {} entries", errors.borrow())));
        }
        let auto = self.settings.auto_select && select.is_empty();
        self.selected = self.files.iter().map(|f| auto || select.contains(&f.path)).collect();
        self.previews = vec![Preview::default(); self.files.len()];
        self.anchor = None;
        self.cursor = None;
        ui.global::<Files>().set_show_subdir(self.rules.filters.subfolders);
        self.resort();
        self.refresh_now();
    }

    fn selected_paths(&self) -> Vec<PathBuf> {
        self.files
            .iter()
            .zip(&self.selected)
            .filter(|(_, s)| **s)
            .map(|(f, _)| f.path.clone())
            .collect()
    }

    /// Sorts the list afresh (entries moved by hand go back).
    fn resort(&mut self) {
        let mut sort = self.settings.sort;
        if sort.key == SortKey::NewName {
            sort = SortOptions { key: SortKey::Name, descending: false, ..sort };
        }
        let mut base: Vec<usize> = (0..self.files.len()).collect();
        files::sort_indexes(&self.files, &mut base, sort, &|_| String::new());
        self.base = base;
        self.by_hand = false;
        self.arrange();
    }

    /// Whether the rows' order depends on the new names.
    fn arranged_by_names(&self) -> bool {
        self.settings.group_affected || (self.settings.sort.key == SortKey::NewName && !self.by_hand)
    }

    /// The rows' order, from `base` and the new names.
    fn arrange(&mut self) {
        let at = |row: Option<usize>| row.and_then(|r| self.order.get(r).copied());
        let (anchor, cursor) = (at(self.anchor), at(self.cursor));
        let mut order = self.base.clone();
        let previews = &self.previews;
        let sel = &self.selected;
        let files = &self.files;
        let new_name = |i: usize| {
            if sel[i] && !previews[i].new_name.is_empty() {
                previews[i].new_name.clone()
            } else {
                files[i].name.clone()
            }
        };
        if self.settings.sort.key == SortKey::NewName && !self.by_hand {
            files::sort_indexes(&self.files, &mut order, self.settings.sort, &new_name);
        }
        if self.settings.group_affected {
            order.sort_by_key(|&i| !(sel[i] && matches!(previews[i].state, 1 | 3)));
        }
        // The cursor stays on its entry, wherever that is now.
        let row = |i: Option<usize>| i.and_then(|i| order.iter().position(|&x| x == i));
        (self.anchor, self.cursor) = (row(anchor), row(cursor));
        self.order = order;
    }

    // ------------------------------------------------------- the preview

    fn rules_changed(&mut self) {
        self.rules = sync::read(&self.ui(), &self.rules);
        // A short wait, so typing stays quick in a big folder.
        let weak = APP.with(|a| a.borrow().clone());
        self.preview_timer.start(slint::TimerMode::SingleShot, Duration::from_millis(40), move || {
            if let Some(app) = weak.upgrade() {
                if let Ok(mut a) = app.try_borrow_mut() {
                    a.refresh_now();
                }
            }
        });
    }

    fn clipboard_text(&mut self) -> String {
        if self.clipboard.is_none() {
            self.clipboard = arboard::Clipboard::new().ok();
        }
        self.clipboard.as_mut().and_then(|c| c.get_text().ok()).unwrap_or_default()
    }

    fn env(&mut self) -> Env {
        let r = &self.rules;
        let wants_clip = [&r.replace.find, &r.replace.with, &r.add.prefix, &r.add.insert, &r.add.suffix, &r.regex.replace]
            .iter()
            .any(|s| s.contains("<clip>"))
            || r.special.javascript.contains("clipboard()");
        Env {
            clipboard: if wants_clip { self.clipboard_text() } else { String::new() },
        }
    }

    /// The selected files in their order, their new names, and the plan.
    fn plan(&mut self) -> Result<Planned, String> {
        let env = self.env();
        let mut rules = self.rules.clone();
        // A New Location not from the root is from the folder shown.
        let to = &mut rules.location.path;
        if !to.trim().is_empty() && !remote::is_url(to) {
            let dir = rename::expand_home(to);
            if dir.is_relative() {
                *to = self.folder.join(dir).to_string_lossy().into_owned();
            }
        }
        let compiled = rules.compile_with(env).map_err(|e| e.to_string())?;
        let sel: Vec<usize> = self.base.iter().copied().filter(|&i| self.selected[i]).collect();
        let refs: Vec<&FileInfo> = sel.iter().map(|&i| &self.files[i]).collect();
        let mut counter = Counter::default();
        let names: Vec<NewName> = refs.iter().map(|f| compiled.new_name(f, &mut counter, None)).collect();
        let items = rename::plan(&refs, &names, &rules);
        drop(compiled);
        Ok(Planned { sel, names, items, next: counter.next(&rules.numbering), rules })
    }

    /// Works the new names out again and shows them.
    fn refresh_now(&mut self) {
        let ui = self.ui();
        let r = ui.global::<R>();
        r.set_active(ModelRc::new(VecModel::from(sync::active(&self.rules))));
        r.set_pairs(self.rules.pairs.len() as i32);
        for p in self.previews.iter_mut() {
            *p = Preview::default();
        }
        self.errors = 0;
        self.changing = 0;
        self.rule_error.clear();
        r.set_regex_error(SharedString::new());
        r.set_js_error(SharedString::new());
        match self.plan() {
            Err(e) => {
                if e.starts_with("RegEx") {
                    r.set_regex_error(ss(&e));
                } else if e.contains("JavaScript") {
                    r.set_js_error(ss(&e));
                }
                self.rule_error = e.clone();
                for (i, s) in self.selected.iter().enumerate() {
                    if *s {
                        self.previews[i] = Preview {
                            new_name: self.files[i].name.clone(),
                            state: 2,
                            problem: e.clone(),
                        };
                    }
                }
            }
            Ok(Planned { sel, names, items, .. }) => {
                for ((&i, n), item) in sel.iter().zip(&names).zip(&items) {
                    let shown = match &item.status {
                        Status::Ready | Status::Unchanged if item.from.parent() != item.to.parent() => {
                            item.to.display().to_string()
                        }
                        Status::Ready | Status::Unchanged => item
                            .to
                            .file_name()
                            .map(|n| n.to_string_lossy().into_owned())
                            .unwrap_or_default(),
                        _ => n.name.clone(),
                    };
                    let state = match &item.status {
                        Status::Unchanged => 0,
                        Status::Ready if item.adjusted => 3,
                        Status::Ready => 1,
                        _ => 2,
                    };
                    if state == 2 {
                        self.errors += 1;
                    }
                    if matches!(state, 1 | 3) {
                        self.changing += 1;
                    }
                    self.previews[i] = Preview {
                        new_name: shown,
                        state,
                        problem: match &item.status {
                            s if s.is_error() => s.describe(),
                            _ if item.adjusted => "The name was taken: Prevent Duplicates added a counter".into(),
                            _ => String::new(),
                        },
                    };
                }
            }
        }
        if self.arranged_by_names() {
            self.arrange();
        }
        self.show_rows();
        self.update_status();
        self.update_viewer();
        // Some entries are for one file selected.
        self.sync_menus();
    }

    fn row(&self, i: usize) -> FileRow {
        let f = &self.files[i];
        let p = &self.previews[i];
        FileRow {
            name: ss(&f.name),
            new_name: ss(&p.new_name),
            size: ss(if f.is_dir { String::new() } else { files::human_size(f.size) }),
            kind: ss(f.kind()),
            modified: ss(date(f.modified)),
            created: ss(date(f.created)),
            accessed: ss(date(f.accessed)),
            subdir: ss(&f.subdir),
            is_dir: f.is_dir,
            selected: self.selected[i],
            state: p.state,
            problem: ss(&p.problem),
            icon: icon_for(f),
        }
    }

    fn show_rows(&mut self) {
        let n = self.order.len();
        if self.rows.row_count() != n {
            let rows: Vec<FileRow> = self.order.iter().map(|&i| self.row(i)).collect();
            self.rows.set_vec(rows);
            return;
        }
        for (r, &i) in self.order.iter().enumerate() {
            let row = self.row(i);
            if self.rows.row_data(r).as_ref() != Some(&row) {
                self.rows.set_row_data(r, row);
            }
        }
    }

    fn update_status(&mut self) {
        let ui = self.ui();
        let selected = self.selected.iter().filter(|s| **s).count();
        let f = ui.global::<Files>();
        f.set_selected_count(selected as i32);
        f.set_changing_count(self.changing as i32);
        f.set_error_count(self.errors as i32);
        let total = self.files.len();
        let mut s = format!("{total} {}", if total == 1 { "entry" } else { "entries" });
        if selected > 0 {
            s += &format!(" · {selected} selected");
            if !self.rule_error.is_empty() {
                s += &format!(" · {}", self.rule_error);
            } else {
                s += &format!(" · {} to rename", self.changing);
                if self.errors > 0 {
                    s += &format!(" · {} can't be (hover them to see why)", self.errors);
                }
            }
        } else if total > 0 {
            s += " · select the entries to rename (Ctrl+A for all)";
        }
        ui.global::<AppGlobal>().set_status(ss(s));
        let g = ui.global::<AppGlobal>();
        g.set_can_undo(rename::has_undo());
        g.set_preset_name(ss(self
            .preset_path
            .as_ref()
            .and_then(|p| p.file_name())
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default()));
    }

    fn update_viewer(&mut self) {
        if !self.settings.show_viewer {
            return;
        }
        let ui = self.ui();
        let g = ui.global::<AppGlobal>();
        let sel: Vec<usize> = (0..self.files.len()).filter(|&i| self.selected[i]).collect();
        let one = (sel.len() == 1).then(|| &self.files[sel[0]]);
        match one {
            Some(f) if is_viewable(f) => {
                let img = slint::Image::load_from_path(&f.path).unwrap_or_default();
                let size = img.size();
                let mut caption = f.name.clone();
                if size.width > 0 {
                    caption += &format!("\n{} × {} · {}", size.width, size.height, files::human_size(f.size));
                }
                let m = f.meta();
                if let Some(t) = m.taken_original {
                    caption += &format!("\nTaken {}", t.format("%Y-%m-%d %H:%M"));
                }
                if let Some(model) = m.exif("Model") {
                    caption += &format!("\n{model}");
                }
                g.set_viewer_image(img);
                g.set_viewer_caption(ss(caption));
            }
            Some(f) => {
                g.set_viewer_image(slint::Image::default());
                g.set_viewer_caption(ss(format!("{}\n{}", f.name, if f.is_dir { "Folder".into() } else { files::human_size(f.size) })));
            }
            None => {
                g.set_viewer_image(slint::Image::default());
                g.set_viewer_caption(ss(if sel.is_empty() { "No file selected".to_string() } else { format!("{} selected", sel.len()) }));
            }
        }
    }

    // ----------------------------------------------------- the selection

    fn click(&mut self, row: i32, ctrl: bool, shift: bool) {
        self.ui().global::<Files>().set_editing(-1);
        if row < 0 {
            if !ctrl && !shift {
                self.selected.iter_mut().for_each(|s| *s = false);
                self.anchor = None;
                self.refresh_now();
            }
            return;
        }
        let row = row as usize;
        let Some(&i) = self.order.get(row) else { return };
        if shift {
            let a = self.anchor.unwrap_or(row);
            if !ctrl {
                self.selected.iter_mut().for_each(|s| *s = false);
            }
            for r in a.min(row)..=a.max(row) {
                self.selected[self.order[r]] = true;
            }
        } else if ctrl {
            self.selected[i] = !self.selected[i];
            self.anchor = Some(row);
        } else {
            self.selected.iter_mut().for_each(|s| *s = false);
            self.selected[i] = true;
            self.anchor = Some(row);
        }
        self.cursor = Some(row);
        self.refresh_now();
    }

    fn move_cursor(&mut self, to: i64, shift: bool) {
        if self.order.is_empty() {
            return;
        }
        let to = to.clamp(0, self.order.len() as i64 - 1) as usize;
        if shift {
            let a = self.anchor.unwrap_or(self.cursor.unwrap_or(to));
            self.anchor = Some(a);
            self.selected.iter_mut().for_each(|s| *s = false);
            for r in a.min(to)..=a.max(to) {
                self.selected[self.order[r]] = true;
            }
        } else {
            self.selected.iter_mut().for_each(|s| *s = false);
            self.selected[self.order[to]] = true;
            self.anchor = Some(to);
        }
        self.cursor = Some(to);
        let ui = self.ui();
        let f = ui.global::<Files>();
        f.set_scroll_to(-1);
        f.set_scroll_to(to as i32);
        self.refresh_now();
    }

    fn select_all(&mut self, v: bool) {
        self.selected.iter_mut().for_each(|s| *s = v);
        self.refresh_now();
    }

    fn invert(&mut self) {
        self.selected.iter_mut().for_each(|s| *s = !*s);
        self.refresh_now();
    }

    fn activate(&mut self, row: i32) {
        let Some(&i) = self.order.get(row as usize) else { return };
        let f = &self.files[i];
        if f.is_dir {
            let p = f.path.clone();
            self.go(&p, true);
        } else {
            let _ = std::process::Command::new("xdg-open")
                .arg(&f.path)
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .spawn();
        }
    }

    fn sort_by(&mut self, key: i32) {
        let k = match key {
            1 => SortKey::NewName,
            2 => SortKey::Size,
            3 => SortKey::Kind,
            4 => SortKey::Modified,
            5 => SortKey::Created,
            6 => SortKey::Accessed,
            7 => SortKey::Subdir,
            _ => SortKey::Name,
        };
        if self.settings.sort.key == k {
            self.settings.sort.descending = !self.settings.sort.descending;
        } else {
            self.settings.sort.key = k;
            self.settings.sort.descending = false;
        }
        self.sync_settings();
        self.resort();
        self.refresh_now();
    }

    /// Moves the selected entries in the list (for numbering).
    fn reposition(&mut self, how: &str) {
        let sel_rows: Vec<usize> = (0..self.order.len()).filter(|&r| self.selected[self.order[r]]).collect();
        if sel_rows.is_empty() {
            return;
        }
        let n = self.order.len();
        match how {
            "up" if sel_rows[0] > 0 => {
                for &r in &sel_rows {
                    self.order.swap(r, r - 1);
                }
            }
            "down" if *sel_rows.last().unwrap() + 1 < n => {
                for &r in sel_rows.iter().rev() {
                    self.order.swap(r, r + 1);
                }
            }
            "top" | "bottom" => {
                let (picked, rest): (Vec<usize>, Vec<usize>) =
                    self.order.iter().partition(|&&i| self.selected[i]);
                self.order = if how == "top" {
                    picked.into_iter().chain(rest).collect()
                } else {
                    rest.into_iter().chain(picked).collect()
                };
            }
            "swap" if sel_rows.len() == 2 => self.order.swap(sel_rows[0], sel_rows[1]),
            "random" => {
                // A shuffle seeded from the clock (no randomness crate).
                let mut seed = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_nanos() as u64)
                    .unwrap_or(1)
                    | 1;
                for i in (1..n).rev() {
                    seed ^= seed << 13;
                    seed ^= seed >> 7;
                    seed ^= seed << 17;
                    self.order.swap(i, (seed % (i as u64 + 1)) as usize);
                }
            }
            _ => return,
        }
        // Now their order, for the numbering as well.
        self.base = self.order.clone();
        self.by_hand = true;
        self.refresh_now();
    }

    /// Takes entries out of the list (not off the disk).
    fn drop_from_list(&mut self, which: &str) {
        let keep: Vec<bool> = (0..self.files.len())
            .map(|i| match which {
                "selected" => !self.selected[i],
                "unselected" => self.selected[i],
                "unaffected" => self.selected[i] && matches!(self.previews[i].state, 1 | 3),
                _ => false,
            })
            .collect();
        let mut idx = 0;
        let mut map = vec![usize::MAX; self.files.len()];
        let mut files = Vec::new();
        let mut selected = Vec::new();
        let mut previews = Vec::new();
        for (i, f) in self.files.drain(..).enumerate() {
            if keep[i] {
                map[i] = idx;
                idx += 1;
                files.push(f);
                selected.push(self.selected[i]);
                previews.push(self.previews[i].clone());
            }
        }
        self.files = files;
        self.selected = selected;
        self.previews = previews;
        for order in [&mut self.base, &mut self.order] {
            *order = order.iter().filter(|&&i| keep[i]).map(|&i| map[i]).collect();
        }
        self.anchor = None;
        self.cursor = None;
        self.refresh_now();
    }

    fn select_from_clipboard(&mut self) {
        let text = self.clipboard_text();
        let names: HashSet<String> = text
            .lines()
            .map(|l| l.trim().rsplit('/').next().unwrap_or("").to_lowercase())
            .filter(|l| !l.is_empty())
            .collect();
        let mut n = 0;
        for (i, f) in self.files.iter().enumerate() {
            let hit = names.contains(&f.name.to_lowercase());
            self.selected[i] = hit;
            n += hit as usize;
        }
        self.toast(&format!("Selected {n} named on the clipboard"), n == 0);
        self.refresh_now();
    }

    fn copy_list(&mut self) {
        let mut out = String::from("Name\tNew name\tSize\tModified\n");
        for &i in &self.order {
            if self.selected[i] {
                let f = &self.files[i];
                out += &format!("{}\t{}\t{}\t{}\n", f.name, self.previews[i].new_name, f.size, date(f.modified));
            }
        }
        if self.clipboard.is_none() {
            self.clipboard = arboard::Clipboard::new().ok();
        }
        let ok = self.clipboard.as_mut().is_some_and(|c| c.set_text(out).is_ok());
        self.toast(if ok { "Copied the selected entries" } else { "The clipboard can't be reached" }, !ok);
    }

    // ----------------------------------------------------------- the tree

    fn init_tree(&mut self) {
        let h = home();
        self.tree = vec![
            Node {
                path: h.clone(),
                url: None,
                name: "Home".into(),
                depth: 0,
                expanded: false,
                has_children: true,
                root: true,
                group: false,
            },
            Node {
                path: PathBuf::from("/"),
                url: None,
                name: "File system".into(),
                depth: 0,
                expanded: false,
                has_children: true,
                root: true,
                group: false,
            },
        ];
        // The network places in Dolphin's Places panel, in a Remote group
        // (closed at the start).
        if !remote::places().is_empty() {
            self.tree.push(Node {
                path: PathBuf::new(),
                url: None,
                name: "Remote".into(),
                depth: 0,
                expanded: false,
                has_children: true,
                root: true,
                group: true,
            });
        }
        self.show_tree();
    }

    /// The network places in Dolphin's Places panel, under the Remote
    /// group, opened (through kio-fuse) when first used.
    fn remote_places(depth: i32) -> Vec<Node> {
        remote::places()
            .into_iter()
            .map(|p| Node {
                path: PathBuf::new(),
                url: Some(p.url),
                name: p.name,
                depth,
                expanded: false,
                has_children: true,
                root: true,
                group: false,
            })
            .collect()
    }

    /// Opens a network place of the tree (once): true when it can be
    /// listed.
    fn tree_mount(&mut self, i: usize) -> bool {
        let n = &self.tree[i];
        let Some(url) = n.url.clone().filter(|_| n.path.as_os_str().is_empty()) else { return true };
        match remote::mount(&url) {
            Ok(p) => {
                self.tree[i].path = p;
                true
            }
            Err(e) => {
                self.toast(&capitalised(&e), true);
                false
            }
        }
    }

    fn subfolders(&self, dir: &Path) -> Vec<(PathBuf, String)> {
        let hidden = self.rules.filters.hidden;
        let mut v: Vec<(PathBuf, String)> = std::fs::read_dir(dir)
            .map(|rd| {
                rd.filter_map(|e| e.ok())
                    .filter(|e| e.path().is_dir())
                    .map(|e| (e.path(), e.file_name().to_string_lossy().into_owned()))
                    .filter(|(_, n)| hidden || !n.starts_with('.'))
                    .collect()
            })
            .unwrap_or_default();
        v.sort_by(|a, b| files::natural_cmp(&a.1, &b.1));
        v
    }

    fn tree_expand(&mut self, i: usize) {
        if self.tree[i].expanded || !self.tree_mount(i) {
            return;
        }
        let depth = self.tree[i].depth + 1;
        if self.tree[i].group {
            let places = Self::remote_places(depth);
            self.tree[i].expanded = true;
            self.tree[i].has_children = !places.is_empty();
            self.tree.splice(i + 1..i + 1, places);
            return;
        }
        let kids = self.subfolders(&self.tree[i].path);
        self.tree[i].expanded = true;
        self.tree[i].has_children = !kids.is_empty();
        let nodes = kids.into_iter().map(|(path, name)| Node {
            path,
            url: None,
            name,
            depth,
            expanded: false,
            has_children: true,
            root: false,
            group: false,
        });
        self.tree.splice(i + 1..i + 1, nodes);
    }

    fn tree_collapse(&mut self, i: usize) {
        let depth = self.tree[i].depth;
        let end = (i + 1..self.tree.len()).find(|&j| self.tree[j].depth <= depth).unwrap_or(self.tree.len());
        self.tree.drain(i + 1..end);
        self.tree[i].expanded = false;
    }

    fn tree_toggle(&mut self, i: usize) {
        if i >= self.tree.len() {
            return;
        }
        if self.tree[i].expanded {
            self.tree_collapse(i);
        } else {
            self.tree_expand(i);
        }
        self.show_tree();
    }

    /// Opens the tree down to `dir`.
    /// Reads the tree again, opened down to the folder shown.
    fn refresh_tree(&mut self) {
        let f = self.folder.clone();
        self.init_tree();
        self.tree_reveal(&f);
    }

    fn tree_reveal(&mut self, dir: &Path) {
        // A network place not opened yet that `dir` is in: open it now
        // (opening the Remote group first).
        if let Some(url) = remote::url_of(dir) {
            if let Some(g) = self.tree.iter().position(|n| n.group) {
                self.tree_expand(g);
            }
            let inside = |place: &str| {
                let place = place.trim_end_matches('/');
                url == place || url.starts_with(&format!("{place}/"))
            };
            let unopened: Vec<usize> = (0..self.tree.len())
                .filter(|&i| self.tree[i].path.as_os_str().is_empty() && self.tree[i].url.as_deref().is_some_and(inside))
                .collect();
            for i in unopened {
                if let Ok(p) = remote::mount(self.tree[i].url.as_deref().unwrap_or_default()) {
                    self.tree[i].path = p;
                }
            }
        }
        // The place `dir` is in (the deepest: a network place in /run, home
        // in /). A network folder outside the places isn't shown under /.
        let root_idx = (0..self.tree.len())
            .filter(|&i| {
                let n = &self.tree[i];
                n.root && !n.path.as_os_str().is_empty() && dir.starts_with(&n.path)
            })
            .max_by_key(|&i| self.tree[i].path.components().count())
            .filter(|&i| self.tree[i].url.is_some() || remote::root_of(dir).is_none());
        if let Some(mut at) = root_idx {
            let mut path = self.tree[at].path.clone();
            if let Ok(rest) = dir.strip_prefix(&path) {
                let parts: Vec<_> = rest.components().map(|c| c.as_os_str().to_owned()).collect();
                for part in parts {
                    self.tree_expand(at);
                    path = path.join(&part);
                    match (at + 1..self.tree.len())
                        .take_while(|&j| self.tree[j].depth > self.tree[at].depth)
                        .find(|&j| self.tree[j].path == path)
                    {
                        Some(j) => at = j,
                        None => break,
                    }
                }
            }
            self.show_tree();
            // Scrolled to once the rows are laid out.
            let weak = self.ui.clone();
            let row = at as i32;
            slint::Timer::single_shot(Duration::ZERO, move || {
                if let Some(ui) = weak.upgrade() {
                    let t = ui.global::<Tree>();
                    t.set_reveal_row(row);
                    t.set_reveal_serial(t.get_reveal_serial().wrapping_add(1));
                }
            });
            return;
        }
        self.show_tree();
    }

    fn show_tree(&mut self) {
        let rows: Vec<TreeRow> = self
            .tree
            .iter()
            .map(|n| TreeRow {
                name: ss(&n.name),
                path: ss(if n.group { "Network places from Dolphin's Places panel".into() } else { n.url.clone().unwrap_or_else(|| tilde(&n.path)) }),
                depth: n.depth,
                expanded: n.expanded,
                has_children: n.has_children,
                current: n.path == self.folder,
                root: n.root,
                network: n.url.is_some() || n.group,
            })
            .collect();
        self.tree_rows.set_vec(rows);
    }

    // -------------------------------------------------------- renaming

    fn start_rename(&mut self) {
        self.rules = sync::read(&self.ui(), &self.rules);
        let items = match self.plan() {
            Ok(p) => p.items,
            Err(e) => {
                self.note("The rules can't be used", &e);
                return;
            }
        };
        if items.is_empty() {
            self.toast("Select the entries to rename first", true);
            return;
        }
        let ready = items.iter().filter(|i| i.status == Status::Ready).count();
        let bad = items.iter().filter(|i| i.status.is_error()).count();
        // Attributes and times are set on all but those in error.
        let set = if self.rules.sets_attributes() { items.len() - bad } else { 0 };
        if ready == 0 && set == 0 {
            self.toast(
                if bad > 0 { "None of the selected entries can be renamed (hover them to see why)" } else { "Nothing would change" },
                bad > 0,
            );
            return;
        }
        let what = match self.rules.location.mode {
            renom_core::rules::LocationMode::Copy => "Copy",
            renom_core::rules::LocationMode::Move => "Move",
            _ => "Rename",
        };
        let count = |n: usize| format!("{n} {}", if n == 1 { "entry" } else { "entries" });
        let mut text = match (ready, set) {
            (0, n) => format!("Set the attributes or times of {} of the {} selected? No name changes.", count(n), items.len()),
            (_, 0) => format!("{what} {} of the {} selected?", count(ready), items.len()),
            (_, n) => {
                format!("{what} {} of the {} selected, and set the attributes or times of {n}?", count(ready), items.len())
            }
        };
        let (title, yes) = if ready == 0 { ("Set attributes".to_string(), "Set") } else { (format!("{what} files"), what) };
        if bad > 0 {
            text += &format!("\n\n{bad} can't be renamed (a name taken, two the same, or an invalid name) and will be left as they are.");
        }
        if self.rules.options.overwrite {
            text += "\n\nOverwrite is on: files already called a new name will be replaced.";
        }
        if self.settings.confirm_before || bad > 0 || self.rules.options.overwrite {
            self.ask(Pending::Rename, &title, &text, yes, self.rules.options.overwrite);
        } else {
            self.rename_now();
        }
    }

    fn rename_now(&mut self) {
        let Planned { items, next, rules, .. } = match self.plan() {
            Ok(p) => p,
            Err(e) => {
                self.note("The rules can't be used", &e);
                return;
            }
        };
        let report = rename::execute(&items, &rules);
        // What went wrong besides the renaming itself.
        let mut besides = String::new();
        if !report.undo.steps.is_empty() {
            if let Err(e) = rename::save_undo(&report.undo) {
                besides += &format!("\n\nThe undo log could not be kept ({e}), so this can't be undone.");
            }
        }
        if !self.settings.log_path.is_empty() {
            let log = Path::new(&self.settings.log_path);
            if let Err(e) = rename::append_log(log, "renamed", &report.pairs(&items)) {
                besides += &format!("\n\nThe renaming could not be logged to {}: {e}", log.display());
            }
        }
        // Retain autonumber: the next batch carries on from here.
        if self.rules.options.retain_number && self.rules.numbering.mode != renom_core::rules::Placement::None {
            if let Some(next) = next {
                self.rules.numbering.start = next;
                sync::write(&self.ui(), &self.rules);
            }
        }
        // The same entries selected under their new names (of files copied,
        // those copied from).
        let copied = rules.location.mode == renom_core::rules::LocationMode::Copy;
        let keep = self
            .selected_paths()
            .into_iter()
            .map(|p| report.moved.get(&p).filter(|_| !copied).cloned().unwrap_or(p))
            .collect();
        self.list_selecting(keep);
        if folders_change(&report.undo) {
            self.refresh_tree();
        }
        let skipped = items.iter().filter(|i| i.status.is_error()).count();
        if report.ok() {
            let count = |n: usize| format!("{n} {}", if n == 1 { "entry" } else { "entries" });
            let done = match (report.renamed, report.changed) {
                (0, n) if n > 0 => format!("Set the attributes or times of {}", count(n)),
                (n, 0) => format!("Renamed {}", count(n)),
                (n, m) => format!("Renamed {}, and set the attributes or times of {m}", count(n)),
            };
            let msg = format!(
                "{done}{}",
                if skipped > 0 { format!(" ({skipped} left as they were)") } else { String::new() }
            );
            if !besides.is_empty() {
                self.note("Done, but…", &format!("{msg}.{besides}"));
            } else if self.settings.confirm_after {
                self.note("Done", &format!("{msg}.\n\nUndo (Ctrl+Z) puts them back."));
            } else {
                self.toast(&format!("{msg}. Ctrl+Z to undo."), false);
            }
        } else {
            let list: String = report
                .failed
                .iter()
                .take(30)
                .map(|(p, e)| format!("{}: {e}\n", p.display()))
                .collect();
            self.note(
                "Some entries could not be renamed",
                &format!(
                    "Renamed {}; {} failed:\n\n{list}{}",
                    report.renamed,
                    report.failed.len(),
                    if besides.is_empty() { "\nUndo (Ctrl+Z) puts back those that were renamed." } else { besides.trim_start_matches('\n') }
                ),
            );
        }
    }

    fn start_undo(&mut self) {
        match rename::load_undo() {
            None => self.toast("There is no renaming to undo", true),
            Some(log) => {
                let n = log.steps.iter().filter(|s| matches!(s, rename::Step::Rename { .. })).count();
                self.ask(
                    Pending::Undo,
                    "Undo renaming",
                    &format!("Undo the renaming of {} ({} steps, {n} of them renames)?", log.when, log.steps.len()),
                    "Undo",
                    false,
                );
            }
        }
    }

    fn undo_now(&mut self) {
        let Some(log) = rename::load_undo() else { return };
        let folders = folders_change(&log);
        let failed = rename::undo_saved(&log);
        if failed.is_empty() {
            self.toast("Undone", false);
        } else {
            let list: String = failed.iter().take(30).map(|(p, e)| format!("{}: {e}\n", p.display())).collect();
            self.note("Some steps could not be undone", &list);
        }
        if folders {
            self.refresh_tree();
        }
        // Back are the old names: keep the selection by them.
        let keep = self
            .selected_paths()
            .into_iter()
            .map(|p| Some(log.original(&p)).filter(|o| o.symlink_metadata().is_ok()).unwrap_or(p))
            .collect();
        self.list_selecting(keep);
    }

    fn manual_rename(&mut self, row: i32, name: &str) {
        self.ui().global::<Files>().set_editing(-1);
        let Some(&i) = self.order.get(row as usize) else { return };
        let f = self.files[i].clone();
        if name == f.name {
            self.ui().invoke_focus_list();
            return;
        }
        let mut rules = Rules::default();
        rules.options = self.rules.options.clone();
        rules.options.prevent_duplicates = false;
        // Not over another file: only the whole renaming asks about that.
        rules.options.overwrite = false;
        let items = rename::plan(&[&f], &[NewName { name: name.to_string(), ..Default::default() }], &rules);
        if let Some(item) = items.first().filter(|i| i.status.is_error()) {
            self.toast(&format!("{name}: {}", item.status.describe()), true);
            return;
        }
        let report = rename::execute(&items, &rules);
        if report.ok() {
            let _ = rename::save_undo(&report.undo);
            let mut keep: HashSet<PathBuf> = self.selected_paths().into_iter().collect();
            if let Some(to) = report.moved.get(&f.path) {
                keep.remove(&f.path);
                keep.insert(to.clone());
            }
            self.list_selecting(keep);
            if f.is_dir {
                self.refresh_tree();
            }
            self.toast(&format!("Renamed to {name}"), false);
        } else if let Some((_, e)) = report.failed.first() {
            self.toast(e, true);
        }
        self.ui().invoke_focus_list();
    }

    fn answer(&mut self, yes: bool) {
        self.ui().global::<AppGlobal>().set_ask_shown(false);
        let what = self.pending.take();
        if yes {
            match what {
                Some(Pending::Rename) => self.rename_now(),
                Some(Pending::Undo) => self.undo_now(),
                Some(Pending::Overwrite) => {
                    self.rules.options.overwrite = true;
                    self.refresh_now();
                }
                None => {}
            }
        }
        self.sync_menus();
        self.ui().invoke_focus_list();
    }

    fn show_list(&mut self, title: &str, help: &str, rows: Vec<PreviewRow>, yes: &str, purpose: Listing) {
        self.listing = purpose;
        let ui = self.ui();
        let g = ui.global::<AppGlobal>();
        g.set_list_title(ss(title));
        g.set_list_help(ss(help));
        g.set_list_rows(ModelRc::new(VecModel::from(rows)));
        g.set_list_yes(ss(yes));
        g.set_list_shown(true);
    }

    fn preview_dialog(&mut self) {
        self.rules = sync::read(&self.ui(), &self.rules);
        let items = match self.plan() {
            Ok(p) => p.items,
            Err(e) => {
                self.note("The rules can't be used", &e);
                return;
            }
        };
        let rows: Vec<PreviewRow> = items
            .iter()
            .map(|i| PreviewRow {
                old: ss(tilde(&i.from)),
                new: ss(match &i.status {
                    Status::Unchanged => "(unchanged)".to_string(),
                    s if s.is_error() => format!("✗ {}", s.describe()),
                    _ if i.from.parent() == i.to.parent() => {
                        i.to.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
                    }
                    _ => tilde(&i.to),
                }),
                state: match &i.status {
                    Status::Unchanged => 0,
                    s if s.is_error() => 2,
                    _ if i.adjusted => 3,
                    _ => 1,
                },
            })
            .collect();
        let ready = items.iter().filter(|i| i.status == Status::Ready).count();
        self.show_list(
            "Preview",
            &format!("{ready} of {} selected will be renamed.", items.len()),
            rows,
            if ready > 0 { "Rename" } else { "" },
            Listing::Rename,
        );
    }

    fn debug_new_name(&mut self) {
        let sel: Vec<usize> = (0..self.files.len()).filter(|&i| self.selected[i]).collect();
        if sel.len() != 1 {
            self.toast("Select one entry to see how its new name is made", true);
            return;
        }
        self.rules = sync::read(&self.ui(), &self.rules);
        let env = self.env();
        let c = match self.rules.compile_with(env) {
            Ok(c) => c,
            Err(e) => {
                self.note("The rules can't be used", &e.to_string());
                return;
            }
        };
        // The numbering counts the selected entries above it; with one
        // selected it starts here.
        let mut t = Trace::new();
        c.new_name(&self.files[sel[0]], &mut Counter::default(), Some(&mut t));
        let rows = t
            .into_iter()
            .map(|(panel, name)| PreviewRow {
                old: ss(panel),
                new: ss(name),
                state: 1,
            })
            .collect();
        self.show_list(
            "Debug New Name",
            "Each step that changed the name, in the order the panels apply.",
            rows,
            "",
            Listing::Info,
        );
    }

    // --------------------------------------------------------- presets

    fn preset_open(&mut self) {
        let mut d = rfd::FileDialog::new()
            .set_title("Open a preset")
            .add_filter("Renom presets", &["json", "renom"]);
        if let Some(dir) = renom_core::rename::state_dir() {
            let _ = dir;
        }
        if let Some(p) = &self.preset_path {
            if let Some(dir) = p.parent() {
                d = d.set_directory(dir);
            }
        }
        let Some(path) = d.pick_file() else { return };
        self.load_preset(&path);
    }

    pub fn load_preset(&mut self, path: &Path) {
        match renom_core::preset::load(path) {
            Ok(p) => {
                let filters = self.rules.filters.clone();
                self.rules = p.rules;
                self.saved_rules = self.rules.clone();
                self.preset_path = Some(path.to_path_buf());
                sync::write(&self.ui(), &self.rules);
                let folder = PathBuf::from(&p.folder);
                if !p.folder.is_empty() && folder.is_dir() && folder != self.folder {
                    self.go(&folder, true);
                } else if self.rules.filters != filters {
                    self.relist(true);
                } else {
                    self.refresh_now();
                }
                self.sync_menus();
                self.toast(&format!("Opened {}", path.display()), false);
            }
            Err(e) => self.note("The preset can't be read", &format!("{}: {e}", path.display())),
        }
    }

    fn preset_save(&mut self, ask: bool) {
        self.rules = sync::read(&self.ui(), &self.rules);
        let path = match (&self.preset_path, ask) {
            (Some(p), false) => p.clone(),
            _ => {
                let mut d = rfd::FileDialog::new()
                    .set_title("Save the rules as a preset")
                    .add_filter("Renom presets", &["json"])
                    .set_file_name("rules.json");
                if let Some(dir) = self.preset_path.as_ref().and_then(|p| p.parent()) {
                    d = d.set_directory(dir);
                }
                let Some(mut p) = d.save_file() else { return };
                if p.extension().is_none() {
                    p.set_extension("json");
                }
                p
            }
        };
        match renom_core::preset::save(&path, &self.rules, &self.folder.to_string_lossy()) {
            Ok(()) => {
                self.saved_rules = self.rules.clone();
                self.preset_path = Some(path.clone());
                self.update_status();
                self.toast(&format!("Saved {}", path.display()), false);
            }
            Err(e) => self.note("The preset can't be saved", &format!("{}: {e}", path.display())),
        }
    }

    fn import_pairs(&mut self) {
        let Some(path) = rfd::FileDialog::new()
            .set_title("Import rename pairs (old|new or old,new per line)")
            .add_filter("Text", &["txt", "csv", "tsv", "lst"])
            .add_filter("All files", &["*"])
            .set_directory(&self.folder)
            .pick_file()
        else {
            return;
        };
        match renom_core::preset::read_pairs(&path) {
            Ok(pairs) if !pairs.is_empty() => {
                let n = pairs.len();
                self.rules.pairs = pairs;
                self.toast(&format!("Imported {n} rename pairs: select the files to see them"), false);
                self.refresh_now();
            }
            Ok(_) => self.note(
                "No rename pairs",
                "The file holds no pairs. Write one per line: the old name (or its full path), then | or a comma, then the new name.",
            ),
            Err(e) => self.note("The file can't be read", &e.to_string()),
        }
    }

    // --------------------------------------------------------- editors

    fn open_editor(&mut self, what: &str) {
        self.rules = sync::read(&self.ui(), &self.rules);
        let (target, title, help, text, mono) = match what {
            "translations" => (
                Editing::Translations,
                "Character translations",
                "One per line: FROM=TO. Each side is characters separated by commas, each a character (A), two hex digits (41) or three decimal ones (065), else the text as written: ß=s,s  ·  41=066  ·  $=dollar. They apply after Replace (3), before Case (4).",
                self.rules.special.translations.clone(),
                true,
            ),
            "js" => (
                Editing::JavaScript,
                "JavaScript renaming",
                "Runs for each selected entry, last of all. Read name, ext (after the other panels), origName, origExt, location, subDir, counter; set newName, newExt, newLocation. Functions: object('folder'|'autonumber'|'autodate'|'isdir'|'size'|'modified'|'created'|'accessed'), exif('taken'|'%ma'|'%mo'…), fileProperty('exif:Model'|'hash:md5'|'id3:artist'), filePropertyNum, filePropertyDate, regEx(text, match, replace), getEnv, setEnv, include(file), require(file), clipboard(), alert(text).",
                self.rules.special.javascript.clone(),
                true,
            ),
            "condition" => (
                Editing::Condition,
                "Filter condition",
                "JavaScript: an entry is listed when it is true. name, ext, subDir and the functions of JavaScript renaming are there: object('size') > 10000  ·  name.startsWith('IMG')  ·  object('isdir') || ext == 'jpg'",
                self.rules.filters.condition.clone(),
                true,
            ),
            "duplicate-format" => (
                Editing::DuplicateFormat,
                "Prevent Duplicates: the format",
                "%name% is the new name (without its extension); a counter: %count% (1, 2, 3…), %count00% (01, 02…; up to %count0000%), %counta% (a, b, c…), %countA% (A, B, C…). Examples: %name%_%count%  ·  %name% (%count%)  ·  Copy (%count%) of %name%",
                self.rules.options.duplicate_format.clone(),
                false,
            ),
            _ => return,
        };
        self.editing = Some(target);
        let ui = self.ui();
        let g = ui.global::<AppGlobal>();
        g.set_editor_title(ss(title));
        g.set_editor_help(ss(help));
        g.set_editor_text(ss(text));
        g.set_editor_mono(mono);
        g.set_editor_shown(true);
    }

    fn editor_done(&mut self, ok: bool) {
        let ui = self.ui();
        let g = ui.global::<AppGlobal>();
        g.set_editor_shown(false);
        let what = self.editing.take();
        if !ok {
            ui.invoke_focus_list();
            return;
        }
        let text: String = g.get_editor_text().into();
        let r = ui.global::<R>();
        match what {
            Some(Editing::Translations) => r.set_sp_translations(ss(&text)),
            Some(Editing::JavaScript) => r.set_sp_js(ss(&text)),
            Some(Editing::Condition) => {
                r.set_f_condition(ss(text.trim()));
                self.rules = sync::read(&ui, &self.rules);
                self.relist(true);
                ui.invoke_focus_list();
                return;
            }
            Some(Editing::DuplicateFormat) => {
                self.rules.options.duplicate_format = if text.trim().is_empty() {
                    "%name%_%count%".into()
                } else {
                    text.trim().to_string()
                };
                self.rules.options.prevent_duplicates = true;
                self.sync_menus();
            }
            None => {}
        }
        self.rules_changed();
        ui.invoke_focus_list();
    }

    // -------------------------------------------------------- settings

    fn set_setting(&mut self, key: &str, v: bool) {
        let s = &mut self.settings;
        match key {
            "confirm-before" => s.confirm_before = v,
            "confirm-after" => s.confirm_after = v,
            "auto-select" => s.auto_select = v,
            "grid" => s.grid = v,
            "single-instance" => {
                s.single_instance = v;
                // Read by the next start: kept at once.
                s.save();
            }
            _ => return,
        }
        self.sync_settings();
    }

    // ----------------------------------------------------------- menus

    fn sync_menus(&self) {
        let e = |text: &str, shortcut: &str, id: &str| MenuEntry {
            text: ss(text),
            shortcut: ss(shortcut),
            id: ss(id),
            checkable: false,
            checked: false,
            enabled: true,
            separator: false,
            top: 0.0,
        };
        let c = |text: &str, shortcut: &str, id: &str, on: bool| MenuEntry {
            checkable: true,
            checked: on,
            ..e(text, shortcut, id)
        };
        let sep = || MenuEntry {
            separator: true,
            ..e("", "", "")
        };
        let s = &self.settings;
        let o = &self.rules.options;
        let ui = self.ui();
        let g = ui.global::<AppGlobal>();
        let list_size = g.get_list_size();
        let undo = rename::has_undo();
        let one = self.selected.iter().filter(|s| **s).count() == 1;
        let actions = vec![
            e("Rename", "Ctrl+R", "rename"),
            e("Preview", "Ctrl+P", "preview"),
            MenuEntry { enabled: undo, ..e("Undo renaming", "Ctrl+Z", "undo") },
            MenuEntry { enabled: undo, ..e("Create undo script…", "Ctrl+B", "undo-script") },
            sep(),
            e("Select all", "Ctrl+A", "select-all"),
            e("Select none", "Ctrl+D", "select-none"),
            e("Invert selection", "Ctrl+I", "invert"),
            e("Select from clipboard", "", "select-clipboard"),
            e("Copy the selected to the clipboard", "Ctrl+C", "copy-list"),
            sep(),
            e("Jump to path", "Ctrl+J", "jump"),
            MenuEntry { enabled: one, ..e("Rename one by hand", "F2", "manual") },
            e("Refresh files", "F5", "refresh"),
            e("Refresh tree", "Ctrl+F5", "refresh-tree"),
            sep(),
            e("Import rename pairs…", "", "pairs-import"),
            MenuEntry { enabled: !self.rules.pairs.is_empty(), ..e("View rename pairs", "", "pairs-view") },
            MenuEntry { enabled: !self.rules.pairs.is_empty(), ..e("Clear rename pairs", "", "pairs-clear") },
            sep(),
            MenuEntry { enabled: one, ..e("Debug new name", "", "debug") },
            e("Reset all renaming", "Ctrl+T", "reset-all"),
            e("Revert to the last saved", "Ctrl+E", "revert"),
            sep(),
            e("Open preset…", "Ctrl+O", "preset-open"),
            e("Save preset", "Ctrl+S", "preset-save"),
            e("Save preset as…", "Ctrl+Shift+S", "preset-save-as"),
            sep(),
            e("Quit", "Ctrl+Q", "quit"),
        ];
        let list = vec![
            e("Move up", "Alt+Up", "move-up"),
            e("Move down", "Alt+Down", "move-down"),
            e("Move to the top", "Alt+Home", "move-top"),
            e("Move to the bottom", "Alt+End", "move-bottom"),
            e("Swap the two selected", "", "move-swap"),
            e("Random order", "", "move-random"),
            sep(),
            e("Show only entries renamed", "", "only-affected"),
            e("Take the selected out of the list", "", "drop-selected"),
            e("Take the others out of the list", "", "drop-unselected"),
            e("Clear the list", "", "drop-all"),
            sep(),
            c("Select everything listed", "", "auto-select", s.auto_select),
        ];
        let display = vec![
            c("Folder tree", "F11", "toggle-tree", g.get_show_tree()),
            c("Picture viewer", "", "toggle-viewer", s.show_viewer),
            c("Bigger list", "Ctrl+F9", "list-bigger", list_size == 1),
            c("List only", "F9", "list-only", list_size == 2),
            sep(),
            c("Size", "", "col-size", s.show_size),
            c("Type", "", "col-kind", s.show_kind),
            c("Modified", "", "col-modified", s.show_modified),
            c("Created", "", "col-created", s.show_created),
            c("Accessed", "", "col-accessed", s.show_accessed),
            c("Alternate row shading", "", "grid", s.grid),
            sep(),
            c("Natural sorting (2 before 10)", "", "sort-natural", s.sort.natural),
            c("Renamed entries first", "", "sort-group", s.group_affected),
            c("Folders among the files", "", "sort-mixed", s.sort.mixed),
            sep(),
            e("Zoom in", "Ctrl++", "zoom-in"),
            e("Zoom out", "Ctrl+−", "zoom-out"),
            e("Zoom 100%", "Ctrl+0", "zoom-reset"),
            c("Fullscreen", "Ctrl+F11", "fullscreen", self.fullscreen),
            e("Settings…", "", "settings"),
        ];
        let options = vec![
            c("Retain autonumber", "", "retain-number", o.retain_number),
            c("Prevent duplicates", "", "prevent-duplicates", o.prevent_duplicates),
            e("Duplicates format…", "", "duplicate-format"),
            c("Overwrite existing files (careful)", "", "overwrite", o.overwrite),
            c("A / in a new name makes folders", "", "make-folders", o.make_folders),
            sep(),
            c("File extensions as part of the name", "", "file-ext", o.file_ext_in_name),
            c("Folder extensions as part of the name", "", "folder-ext", o.folder_ext_in_name),
            sep(),
            c("Ask before renaming", "", "confirm-before", s.confirm_before),
            c("Report after renaming", "", "confirm-after", s.confirm_after),
            c("Log renaming to a file…", "Ctrl+L", "log", !s.log_path.is_empty()),
        ];
        let special = vec![
            e("Character translations…", "", "edit-translations"),
            e("JavaScript renaming…", "", "edit-js"),
            e("Filter condition…", "", "edit-condition"),
            sep(),
            e("Attributes and timestamps are in Special (14)", "", "noop"),
        ];
        // Where each entry starts in its list (a line 30 px, a separator 9;
        // as main.slint draws them): the menus find the one under the pointer
        // from it.
        let placed = |mut v: Vec<MenuEntry>| {
            let mut top = 0.0;
            for m in &mut v {
                m.top = top;
                top += if m.separator { 9.0 } else { 30.0 };
            }
            ModelRc::new(VecModel::from(v))
        };
        g.set_menu_actions(placed(actions));
        g.set_menu_list(placed(list));
        g.set_menu_display(placed(display));
        g.set_menu_options(placed(options));
        g.set_menu_special(placed(special));
    }

    fn action(&mut self, id: &str) {
        let ui = self.ui();
        let g = ui.global::<AppGlobal>();
        match id {
            "rename" => self.start_rename(),
            "preview" => self.preview_dialog(),
            "undo" => self.start_undo(),
            "undo-script" => match rename::load_undo() {
                None => self.toast("There is no renaming to undo", true),
                Some(log) => {
                    if let Some(p) = rfd::FileDialog::new()
                        .set_title("Save a script that undoes the last renaming")
                        .set_file_name("undo-renom.sh")
                        .set_directory(&self.folder)
                        .save_file()
                    {
                        match std::fs::write(&p, rename::undo_script(&log)) {
                            Ok(()) => {
                                #[cfg(unix)]
                                {
                                    use std::os::unix::fs::PermissionsExt;
                                    let _ = std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755));
                                }
                                self.toast(&format!("Saved {}", p.display()), false);
                            }
                            Err(e) => self.toast(&e.to_string(), true),
                        }
                    }
                }
            },
            "select-all" => self.select_all(true),
            "select-none" => self.select_all(false),
            "invert" => self.invert(),
            "select-clipboard" => self.select_from_clipboard(),
            "copy-list" => self.copy_list(),
            "jump" => ui.invoke_focus_path(),
            "manual" => {
                let row = (0..self.order.len()).find(|&r| self.selected[self.order[r]]);
                if let Some(r) = row {
                    ui.global::<Files>().set_editing(r as i32);
                }
            }
            "refresh" => self.relist(true),
            "refresh-tree" => self.refresh_tree(),
            "pairs-import" => self.import_pairs(),
            "pairs-view" => {
                let rows = self
                    .rules
                    .pairs
                    .iter()
                    .map(|(a, b)| PreviewRow { old: ss(a), new: ss(b), state: 1 })
                    .collect();
                self.show_list(
                    "Rename pairs",
                    "Names (or full paths) matched without regard to case; select the files to see them in the list.",
                    rows,
                    "",
                    Listing::Info,
                );
            }
            "pairs-clear" => {
                self.rules.pairs.clear();
                self.refresh_now();
            }
            "debug" => self.debug_new_name(),
            "reset-all" => {
                self.rules = sync::read(&ui, &self.rules);
                self.rules.reset_renaming();
                sync::write(&ui, &self.rules);
                self.refresh_now();
            }
            "revert" => {
                let filters = self.rules.filters.clone();
                self.rules = self.saved_rules.clone();
                sync::write(&ui, &self.rules);
                if self.rules.filters != filters {
                    self.relist(true);
                } else {
                    self.refresh_now();
                }
            }
            "preset-open" => self.preset_open(),
            "preset-save" => self.preset_save(false),
            "preset-save-as" => self.preset_save(true),
            "quit" => {
                self.shutdown();
                let _ = slint::quit_event_loop();
            }
            "move-up" => self.reposition("up"),
            "move-down" => self.reposition("down"),
            "move-top" => self.reposition("top"),
            "move-bottom" => self.reposition("bottom"),
            "move-swap" => self.reposition("swap"),
            "move-random" => self.reposition("random"),
            "only-affected" => self.drop_from_list("unaffected"),
            "drop-selected" => self.drop_from_list("selected"),
            "drop-unselected" => self.drop_from_list("unselected"),
            "drop-all" => self.drop_from_list("all"),
            "auto-select" => self.set_setting("auto-select", !self.settings.auto_select),
            "toggle-tree" => {
                g.set_show_tree(!g.get_show_tree());
                self.settings.show_tree = g.get_show_tree();
            }
            "toggle-viewer" => {
                self.settings.show_viewer = !self.settings.show_viewer;
                self.sync_settings();
                self.update_viewer();
            }
            "list-bigger" => g.set_list_size(if g.get_list_size() == 1 { 0 } else { 1 }),
            "list-only" => g.set_list_size(if g.get_list_size() == 2 { 0 } else { 2 }),
            "col-size" | "col-kind" | "col-modified" | "col-created" | "col-accessed" | "grid" => {
                let s = &mut self.settings;
                match id {
                    "col-size" => s.show_size = !s.show_size,
                    "col-kind" => s.show_kind = !s.show_kind,
                    "col-modified" => s.show_modified = !s.show_modified,
                    "col-created" => s.show_created = !s.show_created,
                    "col-accessed" => s.show_accessed = !s.show_accessed,
                    _ => s.grid = !s.grid,
                }
                self.sync_settings();
            }
            "sort-natural" | "sort-group" | "sort-mixed" => {
                let s = &mut self.settings;
                match id {
                    "sort-natural" => s.sort.natural = !s.sort.natural,
                    "sort-group" => s.group_affected = !s.group_affected,
                    _ => s.sort.mixed = !s.sort.mixed,
                }
                self.sync_settings();
                self.resort();
                self.refresh_now();
            }
            "zoom-in" => self.zoom_by(1),
            "zoom-out" => self.zoom_by(-1),
            "zoom-reset" => self.zoom_by(0),
            "fullscreen" => self.toggle_fullscreen(),
            "settings" => g.set_settings_shown(true),
            "retain-number" | "prevent-duplicates" | "make-folders" | "file-ext" | "folder-ext" => {
                let o = &mut self.rules.options;
                match id {
                    "retain-number" => o.retain_number = !o.retain_number,
                    "prevent-duplicates" => o.prevent_duplicates = !o.prevent_duplicates,
                    "make-folders" => o.make_folders = !o.make_folders,
                    "file-ext" => o.file_ext_in_name = !o.file_ext_in_name,
                    _ => o.folder_ext_in_name = !o.folder_ext_in_name,
                }
                self.refresh_now();
            }
            "overwrite" => {
                if self.rules.options.overwrite {
                    self.rules.options.overwrite = false;
                    self.refresh_now();
                } else {
                    self.ask(
                        Pending::Overwrite,
                        "Overwrite existing files?",
                        "With this on, a file already called a new name is deleted to make way, and that can't be undone. Copy the files to a new folder (New Location (13)) or keep a backup first.",
                        "Turn on",
                        true,
                    );
                }
            }
            "duplicate-format" => self.open_editor("duplicate-format"),
            "confirm-before" => self.set_setting("confirm-before", !self.settings.confirm_before),
            "confirm-after" => self.set_setting("confirm-after", !self.settings.confirm_after),
            "log" => {
                if self.settings.log_path.is_empty() {
                    if let Some(p) = rfd::FileDialog::new()
                        .set_title("Log renaming to")
                        .set_file_name("renom.log")
                        .save_file()
                    {
                        self.settings.log_path = p.to_string_lossy().into_owned();
                    }
                } else {
                    self.settings.log_path.clear();
                }
                self.sync_settings();
            }
            "log-off" => {
                self.settings.log_path.clear();
                self.sync_settings();
            }
            "edit-translations" => self.open_editor("translations"),
            "edit-js" => self.open_editor("js"),
            "edit-condition" => self.open_editor("condition"),
            "back" => {
                if let Some(p) = self.back.pop() {
                    self.forward.push(self.folder.clone());
                    self.go(&p, false);
                }
            }
            "forward" => {
                if let Some(p) = self.forward.pop() {
                    self.back.push(self.folder.clone());
                    self.go(&p, false);
                }
            }
            "up" => {
                // Not above a share, into kio-fuse's own folders.
                if let Some(p) = self.folder.parent().map(Path::to_path_buf).filter(|p| !remote::is_above_share(p)) {
                    let was = self.folder.clone();
                    self.go(&p, true);
                    // The folder come from selected, as file managers do.
                    if let Some(i) = self.files.iter().position(|f| f.path == was) {
                        self.selected[i] = true;
                        if let Some(r) = self.order.iter().position(|&x| x == i) {
                            self.anchor = Some(r);
                            self.cursor = Some(r);
                            ui.global::<Files>().set_scroll_to(r as i32);
                        }
                        self.refresh_now();
                    }
                }
            }
            "about" => g.set_about_shown(true),
            "open-page" => {
                let url = env!("CARGO_PKG_REPOSITORY");
                if let Err(e) = std::process::Command::new("xdg-open").arg(url).spawn() {
                    log::warn!("could not open {url}: {e}");
                }
            }
            "close-about" => {
                g.set_about_shown(false);
                ui.invoke_focus_list();
            }
            "close-note" => {
                g.set_note_shown(false);
                ui.invoke_focus_list();
            }
            "noop" => {}
            other => log::warn!("unknown action {other}"),
        }
        self.sync_menus();
    }

    /// Keys not taken by the field with the focus.
    fn key(&mut self, text: &str, ctrl: bool, shift: bool, alt: bool) -> bool {
        use slint::platform::Key;
        let Some(k) = text.chars().next() else { return false };
        let is = |key: Key| k == char::from(key);
        let page = 15;
        let cur = self.cursor.map(|c| c as i64).unwrap_or(-1);
        let last = self.order.len() as i64 - 1;
        let id = if ctrl {
            match k.to_ascii_lowercase() {
                'a' if !shift => "select-all",
                'd' => "select-none",
                'i' => "invert",
                'c' => "copy-list",
                'j' => "jump",
                'r' => "rename",
                'p' => "preview",
                'z' => "undo",
                'b' => "undo-script",
                't' => "reset-all",
                'e' => "revert",
                'o' => "preset-open",
                's' if shift => "preset-save-as",
                's' => "preset-save",
                'q' => "quit",
                'l' => "log",
                '+' | '=' => "zoom-in",
                '-' => "zoom-out",
                '0' => "zoom-reset",
                _ if is(Key::F5) => "refresh-tree",
                _ if is(Key::F9) => "list-bigger",
                _ if is(Key::F11) => "fullscreen",
                _ if is(Key::Return) => "rename",
                _ => "",
            }
        } else if alt {
            match () {
                _ if is(Key::LeftArrow) => "back",
                _ if is(Key::RightArrow) => "forward",
                _ if is(Key::UpArrow) && !self.selected.iter().any(|s| *s) => "up",
                _ if is(Key::UpArrow) => "move-up",
                _ if is(Key::DownArrow) => "move-down",
                _ if is(Key::Home) => "move-top",
                _ if is(Key::End) => "move-bottom",
                _ => "",
            }
        } else {
            match () {
                _ if is(Key::F2) => "manual",
                _ if is(Key::F5) => "refresh",
                _ if is(Key::F9) => "list-only",
                _ if is(Key::F11) && shift => "fullscreen",
                _ if is(Key::F11) => "toggle-tree",
                _ if is(Key::Backspace) => "up",
                _ if is(Key::UpArrow) => {
                    self.move_cursor(if cur < 0 { last } else { cur - 1 }, shift);
                    return true;
                }
                _ if is(Key::DownArrow) => {
                    self.move_cursor(cur + 1, shift);
                    return true;
                }
                _ if is(Key::PageUp) => {
                    self.move_cursor(cur - page, shift);
                    return true;
                }
                _ if is(Key::PageDown) => {
                    self.move_cursor(cur.max(0) + page, shift);
                    return true;
                }
                _ if is(Key::Home) => {
                    self.move_cursor(0, shift);
                    return true;
                }
                _ if is(Key::End) => {
                    self.move_cursor(last, shift);
                    return true;
                }
                _ if is(Key::Return) => {
                    if let Some(c) = self.cursor {
                        self.activate(c as i32);
                    }
                    return true;
                }
                _ if k == ' ' => {
                    if let Some(c) = self.cursor {
                        let i = self.order[c];
                        self.selected[i] = !self.selected[i];
                        self.refresh_now();
                    }
                    return true;
                }
                _ => "",
            }
        };
        if id.is_empty() {
            return false;
        }
        self.action(id);
        true
    }
}

/// Whether a renaming (or undoing it) changed what folders there are, so
/// the tree must be read again.
fn folders_change(log: &rename::UndoLog) -> bool {
    log.steps.iter().any(|s| match s {
        rename::Step::Rename { from, to } => to.is_dir() || from.is_dir(),
        rename::Step::MakeDir { .. } => true,
        rename::Step::Copy { to, .. } => to.is_dir(),
        _ => false,
    })
}

/// The folder for paths given to open (the first folder among them, else
/// the first file's own), and the files among them, to select.
fn folder_and_selection(paths: &[PathBuf]) -> (Option<PathBuf>, Vec<PathBuf>) {
    let mut select: Vec<PathBuf> = vec![];
    let mut folder = None;
    for p in paths {
        // A link to a file is itself, in its own folder.
        let real = match (p.is_dir(), p.parent(), p.file_name()) {
            (false, Some(dir), Some(name)) => {
                let dir = if dir.as_os_str().is_empty() { Path::new(".") } else { dir };
                std::fs::canonicalize(dir).map(|d| d.join(name))
            }
            _ => std::fs::canonicalize(p),
        };
        let p = real.unwrap_or_else(|_| p.clone());
        if p.is_dir() && folder.is_none() {
            folder = Some(p);
        } else if p.symlink_metadata().is_ok() {
            if folder.is_none() {
                folder = p.parent().map(Path::to_path_buf);
            }
            select.push(p);
        }
    }
    (folder, select)
}
