//! Fitting in on the desktop: which window system to use, the desktop entry
//! that lets a Wayland compositor show Renom's icon, and the window's icon
//! on Windows.

/// The id the window gives the window manager (Wayland app id, X11
/// WM_CLASS); desktop entries and taskbars match it to `renom.desktop`.
#[cfg_attr(windows, allow(dead_code))]
pub const APP_ID: &str = "renom";

/// Picks the winit backend: through XWayland on a Wayland desktop, unless
/// native Wayland is asked for (in Settings, or `RENOM_WAYLAND=1`).
pub fn select_backend(
    native_wayland: bool,
    place: Option<crate::settings::WindowPlace>,
    maximized: bool,
) {
    let _ = PLACE.set((place, maximized));
    let native_wayland = match std::env::var("RENOM_WAYLAND").as_deref() {
        Ok("1") | Ok("true") => true,
        Ok("0") | Ok("false") => false,
        _ => native_wayland,
    };
    // Only Linux desktops have a choice to make.
    #[cfg(not(all(unix, not(target_os = "macos"), not(target_os = "android"))))]
    let _ = native_wayland;
    #[allow(unused_mut)]
    let mut selector = slint::BackendSelector::new()
        .backend_name("winit".into())
        .with_winit_window_attributes_hook(window_attributes);
    #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
    {
        use slint::winit_030::winit::platform::wayland::EventLoopBuilderExtWayland;
        use slint::winit_030::winit::platform::x11::EventLoopBuilderExtX11;
        let on_wayland = std::env::var_os("WAYLAND_DISPLAY").is_some();
        let has_x11 = std::env::var_os("DISPLAY").is_some();
        let mut b = slint::winit_030::winit::event_loop::EventLoop::<
            slint::winit_030::SlintEvent,
        >::with_user_event();
        // The window runs on a thread of its own (see main.rs).
        EventLoopBuilderExtX11::with_any_thread(&mut b, true);
        EventLoopBuilderExtWayland::with_any_thread(&mut b, true);
        if on_wayland && has_x11 && !native_wayland {
            b.with_x11();
            log::info!("using XWayland (the window icon works there)");
        } else if on_wayland {
            install_desktop_entry();
        }
        selector = selector.with_winit_event_loop_builder(b);
    }
    if let Err(e) = selector.select() {
        log::warn!("could not set up the window system as asked: {e}");
    }
}

/// Where the window was last time, and whether it was maximised: it opens
/// that way.
static PLACE: std::sync::OnceLock<(Option<crate::settings::WindowPlace>, bool)> =
    std::sync::OnceLock::new();

fn window_attributes(
    a: slint::winit_030::winit::window::WindowAttributes,
) -> slint::winit_030::winit::window::WindowAttributes {
    let a = placed(a);
    #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
    {
        use slint::winit_030::winit::platform::{wayland, x11};
        let a = wayland::WindowAttributesExtWayland::with_name(a, APP_ID, APP_ID);
        x11::WindowAttributesExtX11::with_name(a, APP_ID, "Renom")
    }
    // The icon built into the .exe (on Windows), for the title bar,
    // Alt+Tab and the taskbar.
    #[cfg(windows)]
    {
        use slint::winit_030::winit::platform::windows::{
            IconExtWindows, WindowAttributesExtWindows,
        };
        use slint::winit_030::winit::window::Icon;
        let big = Icon::from_resource(1, None).ok();
        let small = Icon::from_resource(1, Some((16, 16).into())).ok();
        a.with_window_icon(small).with_taskbar_icon(big)
    }
    #[cfg(not(any(
        windows,
        all(unix, not(target_os = "macos"), not(target_os = "android"))
    )))]
    a
}

/// The window put where it was last time (its size, its corner where the
/// window system lets it say, and maximised or not).
fn placed(
    mut a: slint::winit_030::winit::window::WindowAttributes,
) -> slint::winit_030::winit::window::WindowAttributes {
    use slint::winit_030::winit::dpi::PhysicalPosition;
    let Some(&(place, maximized)) = PLACE.get() else {
        return a;
    };
    // (Its size is the window's preferred size: see `App::start`.)
    if let Some((Some(x), Some(y))) = place.map(|p| (p.x, p.y)) {
        a = a.with_position(PhysicalPosition::new(x, y));
    }
    a.with_maximized(maximized)
}

/// On Wayland a window has no icon of its own: the compositor shows the one
/// of the desktop entry matching its app id. When no `renom.desktop` is
/// installed (an AppImage, or `cargo run`), one is written to the user's
/// applications folder, with the icon beside it in the icon theme.
#[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
fn install_desktop_entry() {
    use std::path::PathBuf;
    let data_home = std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/share")));
    let Some(data_home) = data_home else { return };
    let data_dirs =
        std::env::var("XDG_DATA_DIRS").unwrap_or_else(|_| "/usr/local/share:/usr/share".into());
    let installed = std::iter::once(data_home.clone())
        .chain(
            data_dirs
                .split(':')
                .filter(|d| !d.is_empty())
                .map(PathBuf::from),
        )
        .any(|d| d.join("applications/renom.desktop").is_file());
    let icon_dir = data_home.join("icons/hicolor/scalable/apps");
    let icon = include_bytes!("../../../assets/renom-icon.svg");
    if installed {
        // One written before keeps up with the icon.
        let ours = icon_dir.join("renom.svg");
        if data_home.join("applications/renom.desktop").is_file()
            && std::fs::read(&ours).is_ok_and(|old| old != icon)
        {
            let _ = std::fs::write(&ours, icon);
        }
        return;
    }
    // An AppImage is run through $APPIMAGE; the binary itself would be gone
    // once it exits.
    let exe = std::env::var_os("APPIMAGE")
        .map(PathBuf::from)
        .or_else(|| std::env::current_exe().ok());
    let Some(exe) = exe else { return };
    let apps = data_home.join("applications");
    let entry = include_str!("../../../packaging/linux/renom.desktop")
        .replace("Exec=renom %F", &format!("Exec=\"{}\" %F", exe.display()));
    let result = (|| -> std::io::Result<()> {
        std::fs::create_dir_all(&icon_dir)?;
        std::fs::write(icon_dir.join("renom.svg"), icon)?;
        std::fs::create_dir_all(&apps)?;
        std::fs::write(apps.join("renom.desktop"), entry)
    })();
    match result {
        Ok(()) => log::info!("installed {}", apps.join("renom.desktop").display()),
        Err(e) => log::warn!("could not install a desktop entry: {e}"),
    }
}
