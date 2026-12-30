//! Linux: what NSH leaves open about the window.
//!
//! To keep it above the others: GTK has no say in that any more. An X11 window
//! manager can be asked. Under Wayland the desktop hears the user alone, in the
//! menu it has for every window.

use std::{cell::RefCell, error::Error, time::Duration};

use gtk::{
    gdk::{self, EventType},
    gio, glib,
    prelude::*,
};
use tokio::sync::oneshot;
use x11rb::{
    connection::Connection,
    protocol::xproto::{ClientMessageEvent, ConnectionExt, EventMask},
};

thread_local! {
    /// The last button or finger that went down or up on the window: desktops
    /// show their menu in answer to one, and where it was.
    static PRESS: RefCell<Option<gdk::Event>> = const { RefCell::new(None) };
}

fn window() -> Option<gtk::Window> {
    let app = gio::Application::default().and_downcast::<gtk::Application>();
    app?.active_window()
}

/// Where nothing blends windows together, NSH puts a line around them instead of
/// a shadow. The size it keeps for the next start is without that line, so the
/// window got smaller with every start. As an outline it takes no room.
pub fn draw_edge() {
    const STYLE: &str = "
        window.nsh-window.solid-csd {
            border: none; outline: 1px solid alpha(currentColor, 0.16); outline-offset: -1px;
        }
        window.nsh-window.solid-csd.maximized, window.nsh-window.solid-csd.fullscreen,
        window.nsh-window.solid-csd.tiled { outline: none; }
    ";
    /// Above what NSH says of it.
    const PRIORITY: u32 = gtk::STYLE_PROVIDER_PRIORITY_USER + 2;

    let style = gtk::CssProvider::new();
    style.load_from_string(STYLE);
    if let Some(display) = gdk::Display::default() {
        gtk::style_context_add_provider_for_display(&display, &style, PRIORITY);
    }
}

/// Whether [`keep_above`] works here. If not, [`show_menu`] does from now on.
pub fn can_keep_above() -> bool {
    let x11 = gdk::Display::default().and_downcast::<gdk_x11::X11Display>();
    if x11.is_some_and(|x11| x11.screen().supports_net_wm_hint("_NET_WM_STATE_ABOVE")) {
        return true;
    }
    if let Some(window) = window() {
        let presses = gtk::EventControllerLegacy::new();
        presses.set_propagation_phase(gtk::PropagationPhase::Capture);
        presses.connect_event(|_, event| {
            use EventType::{ButtonPress, ButtonRelease, TouchBegin, TouchEnd};
            if let ButtonPress | ButtonRelease | TouchBegin | TouchEnd = event.event_type() {
                PRESS.set(Some(event.clone()));
            }
            glib::Propagation::Proceed
        });
        window.add_controller(presses);
    }
    false
}

/// Has the window stay above the others, or no longer.
pub fn keep_above(on: bool) {
    let surface = window().and_then(|window| window.surface());
    let Some(surface) = surface.and_downcast::<gdk_x11::X11Surface>() else {
        return;
    };
    if let Err(error) = ask(surface.xid() as u32, on) {
        log::warn!("the window manager was not asked to keep the window on top: {error}");
    }
}

/// Changes the state of a window that is shown, as the window managers'
/// specification has it: with a message to the root window.
fn ask(window: u32, on: bool) -> Result<(), Box<dyn Error>> {
    /// It is an app that asks, not a pager.
    const APP: u32 = 1;

    let (x11, screen) = x11rb::connect(None)?;
    let atom = |name: &[u8]| Ok::<_, Box<dyn Error>>(x11.intern_atom(false, name)?.reply()?.atom);
    let (state, above) = (atom(b"_NET_WM_STATE")?, atom(b"_NET_WM_STATE_ABOVE")?);
    let message = ClientMessageEvent::new(32, window, state, [u32::from(on), above, 0, APP, 0]);
    let managers = EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY;
    x11.send_event(false, x11.setup().roots[screen].root, managers, message)?.check()?;
    Ok(())
}

/// Shows the desktop's menu of the window, and tells whether there is one.
///
/// Desktops do that while the pointer is on the window. The app's own menu,
/// from which the user comes, holds it until it has faded.
pub fn show_menu(shown: oneshot::Sender<bool>) {
    let mut shown = Some(shown);
    let mut tries = 20;
    glib::timeout_add_local(Duration::from_millis(50), move || {
        tries -= 1;
        let window = window().and_then(|window| window.surface()).filter(pointed_at);
        if window.is_none() && tries > 0 {
            return glib::ControlFlow::Continue;
        }
        let window = window.and_downcast::<gdk::Toplevel>();
        let asked = PRESS.with_borrow(|press| match (window, press) {
            (Some(window), Some(press)) => window.show_window_menu(press),
            _ => false,
        });
        if let Some(shown) = shown.take() {
            // Nobody waits for it any more.
            let _ = shown.send(asked);
        }
        glib::ControlFlow::Break
    });
}

fn pointed_at(surface: &gdk::Surface) -> bool {
    let pointer = surface.display().default_seat().and_then(|seat| seat.pointer());
    pointer.is_some_and(|pointer| surface.device_position(&pointer).is_some())
}
