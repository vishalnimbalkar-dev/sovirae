//! What the windows need from X11 that GPUI does not do.
//!
//! The floating player is an ordinary window that the window manager keeps
//! above others, leaves out of the taskbar, and never focuses.
//!
//! It does not stay the pop-up GPUI makes: that bypasses the window manager,
//! so it could not be dragged, lowered when "Keep above other windows" is off, or
//! given the keyboard when expanded.

use gpui::{point, px, Bounds, Pixels, Point, Window, WindowBackgroundAppearance, WindowBounds, WindowDecorations, WindowKind, WindowOptions};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use x11rb::connection::Connection;
use x11rb::properties::{WmHints, WmSizeHints, WmSizeHintsSpecification};
use x11rb::protocol::xproto::{AtomEnum, ChangeWindowAttributesAux, ClientMessageEvent, ConfigureWindowAux, ConnectionExt as _, EventMask, PropMode};
use x11rb::wrapper::ConnectionExt as _;

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

x11rb::atom_manager! {
    Atoms: AtomsCookie {
        _NET_WM_STATE,
        _NET_WM_STATE_ABOVE,
        _NET_WM_STATE_STICKY,
        _NET_WM_STATE_SKIP_TASKBAR,
        _NET_WM_STATE_SKIP_PAGER,
        _NET_WM_WINDOW_TYPE,
        _NET_WM_WINDOW_TYPE_UTILITY,
        _NET_WM_USER_TIME,
        _MOTIF_WM_HINTS,
    }
}

/// `_MOTIF_WM_HINTS`: the decorations field is set, to none.
const NO_FRAME: [u32; 5] = [2, 0, 0, 0, 0];

/// The window manager reads the hints when a window appears, but GPUI shows
/// every window at once, whatever `show` says. So the player starts as a
/// pop-up, which the window manager leaves alone and never focuses, and
/// `prepare_player` hands it over with the hints in place.
pub fn player_options(bounds: Bounds<Pixels>) -> WindowOptions {
    WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        titlebar: None,
        focus: false,
        kind: WindowKind::PopUp,
        is_resizable: false,
        is_minimizable: false,
        window_background: WindowBackgroundAppearance::Transparent,
        window_decorations: Some(WindowDecorations::Client),
        ..Default::default()
    }
}

pub fn prepare_player(window: &Window, topmost: bool) {
    if let Err(e) = show(window, topmost) {
        log::error!("player window: {e}");
    }
}

pub fn set_topmost(window: &Window, topmost: bool) {
    if let Err(e) = connect(window).and_then(|x| x.set_state(topmost, &[x.atoms._NET_WM_STATE_ABOVE])) {
        log::error!("player window: {e}");
    }
}

/// Moves and sizes the player; `false` if this system cannot.
pub fn place_player(window: &Window, to: Bounds<Pixels>) -> bool {
    let scale = window.scale_factor();
    let at = |v: Pixels| (f32::from(v) * scale).round();
    let placed = connect(window).and_then(|x| {
        let to = ConfigureWindowAux::new()
            .x(at(to.origin.x) as i32)
            .y(at(to.origin.y) as i32)
            .width(at(to.size.width) as u32)
            .height(at(to.size.height) as u32);
        x.conn.configure_window(x.id, &to)?.check()?;
        // The window manager moves a window that is not shown yet only when
        // it gets to it; `show` reads the place from here meanwhile.
        let mut hints = WmSizeHints::get_normal_hints(&x.conn, x.id)?.reply()?.unwrap_or_default();
        hints.position = Some((WmSizeHintsSpecification::UserSpecified, to.x.unwrap_or(0), to.y.unwrap_or(0)));
        hints.set_normal_hints(&x.conn, x.id)?.check()?;
        Ok(())
    });
    if let Err(e) = &placed {
        log::error!("player window: {e}");
    }
    placed.is_ok()
}

/// Where the player is now, asked from the server: GPUI's own record is out
/// of date after a move that also changed the size.
pub fn player_origin(window: &Window) -> Point<Pixels> {
    let scale = window.scale_factor();
    let found = connect(window).and_then(|x| Ok(x.conn.translate_coordinates(x.id, x.root, 0, 0)?.reply()?));
    match found {
        Ok(at) => point(px(at.dst_x as f32 / scale), px(at.dst_y as f32 / scale)),
        Err(_) => window.bounds().origin,
    }
}

/// Lets the player take the keyboard, or gives it back. Only the player
/// with its text open may have it (spec §10.3).
pub fn set_keyable(window: &Window, keyable: bool, topmost: bool) {
    let done = connect(window).and_then(|x| {
        WmHints { input: Some(keyable), ..Default::default() }.set(&x.conn, x.id)?;
        if !keyable && window.is_window_active() {
            // The desktop gives the keyboard to the app that had it before
            // when the window goes; shown again, it does not take it back.
            x.conn.unmap_window(x.id)?.check()?;
            return show(window, topmost);
        }
        x.conn.get_input_focus()?.reply()?;
        Ok(())
    });
    match done {
        Ok(()) if keyable => window.activate_window(),
        Ok(()) => {}
        Err(e) => log::error!("player window: {e}"),
    }
}

fn show(window: &Window, topmost: bool) -> Result<()> {
    let x11 = connect(window)?;
    let (conn, id, a) = (&x11.conn, x11.id, &x11.atoms);
    let mut size = WmSizeHints::get_normal_hints(conn, id)?.reply()?.unwrap_or_default();
    let (x, y) = match size.position {
        Some((_, x, y)) => (x, y),
        None => conn.get_geometry(id)?.reply().map(|g| (g.x as i32, g.y as i32))?,
    };
    let atoms = |property: u32, values: &[u32]| conn.change_property32(PropMode::REPLACE, id, property, AtomEnum::ATOM, values);
    atoms(a._NET_WM_WINDOW_TYPE, &[a._NET_WM_WINDOW_TYPE_UTILITY])?;
    // Zero means "do not focus when shown"; no input means "nor on a click".
    conn.change_property32(PropMode::REPLACE, id, a._NET_WM_USER_TIME, AtomEnum::CARDINAL, &[0])?;
    WmHints { input: Some(false), ..Default::default() }.set(conn, id)?;
    conn.change_property32(PropMode::REPLACE, id, a._MOTIF_WM_HINTS, a._MOTIF_WM_HINTS, &NO_FRAME)?;
    size.position = Some((WmSizeHintsSpecification::UserSpecified, x, y));
    size.set_normal_hints(conn, id)?;
    conn.configure_window(id, &ConfigureWindowAux::new().x(x).y(y))?;
    // From here on it is the window manager's.
    conn.unmap_window(id)?;
    conn.change_window_attributes(id, &ChangeWindowAttributesAux::new().override_redirect(0))?;
    conn.map_window(id)?;
    // GNOME drops these when they are only set as a property before the
    // window appears, so they are asked for once it is there.
    x11.set_state(topmost, &[a._NET_WM_STATE_ABOVE])?;
    x11.set_state(true, &[a._NET_WM_STATE_STICKY, a._NET_WM_STATE_SKIP_TASKBAR])?;
    x11.set_state(true, &[a._NET_WM_STATE_SKIP_PAGER])?;
    // Wait for the server, so a failure is reported here.
    conn.get_input_focus()?.reply()?;
    conn.flush()?;
    Ok(())
}

/// Our own connection to a window; GPUI does not share its own.
struct Remote {
    conn: x11rb::rust_connection::RustConnection,
    root: u32,
    id: u32,
    atoms: Atoms,
}

fn connect(window: &Window) -> Result<Remote> {
    let id = match HasWindowHandle::window_handle(window)?.as_raw() {
        RawWindowHandle::Xcb(h) => h.window.get(),
        other => return Err(format!("not an X11 window: {other:?}").into()),
    };
    let (conn, screen) = x11rb::connect(None)?;
    let root = conn.setup().roots[screen].root;
    let atoms = Atoms::new(&conn)?.reply()?;
    Ok(Remote { conn, root, id, atoms })
}

impl Remote {
    /// Asks the window manager to add or remove up to two window states.
    fn set_state(&self, on: bool, states: &[u32]) -> Result<()> {
        const FROM_APPLICATION: u32 = 1;
        let data = [on as u32, states[0], states.get(1).copied().unwrap_or(0), FROM_APPLICATION, 0];
        let message = ClientMessageEvent::new(32, self.id, self.atoms._NET_WM_STATE, data);
        let mask = EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY;
        self.conn.send_event(false, self.root, mask, message)?.check()?;
        Ok(())
    }
}
