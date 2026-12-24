//! Renom: a window to rename many files at once, or (with options) the same
//! from the command line.

mod app;
mod cli;
mod desktop;
mod icons;
mod settings;
mod single;
mod sync;
mod update;

slint::include_modules!();

fn main() {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("warn")).init();
    let mut args = match cli::Args::read(std::env::args_os()) {
        Ok(a) => a,
        Err(e) => {
            // Help and the version go to stdout with status 0; mistakes to
            // stderr with status 2.
            let _ = e.print();
            std::process::exit(if e.use_stderr() { 2 } else { 0 });
        }
    };
    // Network addresses (smb://nas/photos) as folders, through kio-fuse;
    // file:// addresses as paths.
    match renom_core::remote::resolve_all(&args.paths) {
        Ok(p) => args.paths = p,
        Err(e) => {
            eprintln!("renom: {e}");
            std::process::exit(2);
        }
    }
    let code = if args.wants_cli() {
        // `renom … | head`: end quietly when nobody reads on, as other
        // commands do (Rust otherwise panics).
        #[cfg(unix)]
        // SAFETY: the default handling, which runs no code of ours.
        unsafe {
            libc::signal(libc::SIGPIPE, libc::SIG_DFL);
        }
        match cli::run(&args) {
            Ok(code) => code,
            Err(e) => {
                eprintln!("renom: {e:#}");
                2
            }
        }
    } else {
        // The window on a thread with a big stack: Slint builds all the
        // panels in one function, which needs more than the main thread's.
        let run = std::thread::Builder::new()
            .name("window".into())
            .stack_size(256 << 20)
            .spawn(move || window(&args).map_err(|e| format!("{e:#}")))
            .map_err(|e| e.to_string())
            .and_then(|h| h.join().unwrap_or_else(|_| Err("the window stopped".into())));
        match run {
            Ok(()) => 0,
            Err(e) => {
                eprintln!("renom: {e}");
                eprintln!("(no display? Run `renom --help` for the command line.)");
                1
            }
        }
    };
    std::process::exit(code);
}

/// Opens the window and runs until it is closed.
fn window(args: &cli::Args) -> anyhow::Result<()> {
    let settings = settings::Settings::load();
    // Options given with --gui (or a preset) set the panels.
    let given = args.gui && format!("{:?}", cli::Args { paths: args.paths.clone(), gui: true, ..Default::default() }) != format!("{args:?}");
    let rules = if given || args.preset.is_some() { Some(args.rules()?) } else { None };
    // A preset file given as a path opens as a preset.
    let mut paths = Vec::new();
    let mut preset = args.preset.clone();
    for p in &args.paths {
        if p.is_file() && p.extension().is_some_and(|e| e == "json") && renom_core::preset::load(p).is_ok() {
            preset = Some(p.clone());
        } else {
            paths.push(p.clone());
        }
    }
    let rules = match (&rules, &preset) {
        (None, Some(p)) => Some(renom_core::preset::load(p)?.rules),
        _ => rules,
    };
    // Plain paths go to a window already open; rules or a preset given
    // ask for a window of their own.
    let dir = settings::config_dir();
    if let Some(dir) = dir.as_deref().filter(|_| settings.single_instance && rules.is_none() && preset.is_none()) {
        if single::hand_over(dir, &paths) {
            return Ok(());
        }
    }
    desktop::select_backend(false, settings.window, settings.maximized);
    let ui = MainWindow::new()?;
    icons::install(&ui);
    let app = app::App::start(&ui, settings, app::Start { paths, rules, preset })?;
    // Later starts hand their paths to this window.
    let _listening = {
        let weak = std::rc::Rc::downgrade(&app);
        let window = ui.as_weak();
        single::on_open(move |paths| {
            let (Some(app), Some(ui)) = (weak.upgrade(), window.upgrade()) else { return };
            single::raise(ui.window());
            if let Ok(mut a) = app.try_borrow_mut() {
                a.open_paths(&paths);
            };
        });
        dir.as_deref().and_then(single::listen)
    };
    ui.run()?;
    app.borrow_mut().shutdown_public();
    Ok(())
}
