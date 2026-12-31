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

/// Whether the pointer is on the window's own buttons, on whichever side the desktop has
/// them. They lie over the app, which hears that the pointer left.
pub fn is_on_buttons() -> bool {
    window().is_some_and(|window| under_pointer(&window).is_some_and(|widget| is_button(&widget)))
}

fn is_button(widget: &gtk::Widget) -> bool {
    widget.ancestor(gtk::WindowControls::static_type()).is_some()
}

/// What of the window the pointer is on, if it is on the window. GTK marks that too, but
/// under X11 not what comes up under a pointer that rests.
fn under_pointer(window: &gtk::Window) -> Option<gtk::Widget> {
    // An X11 server tells the place in a window that another one covers as well.
    if !window.state_flags().contains(gtk::StateFlags::PRELIGHT) {
        return None;
    }
    let surface = window.surface()?;
    let pointer = surface.display().default_seat()?.pointer()?;
    let (x, y, _) = surface.device_position(&pointer)?;
    let (left, top) = window.surface_transform();
    window.pick(x - left, y - top, gtk::PickFlags::DEFAULT)
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use super::*;

    fn until(what: &str, done: impl Fn() -> bool) {
        let end = Instant::now() + Duration::from_secs(10);
        while !done() {
            assert!(Instant::now() < end, "waited for {what}");
            glib::MainContext::default().iteration(false);
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    #[test]
    fn knows_when_the_pointer_is_on_the_windows_buttons() {
        if gtk::init().is_err() {
            eprintln!("skipped: no display");
            return;
        }
        let film = gtk::DrawingArea::new();
        let over = gtk::Overlay::new();
        over.set_child(Some(&film));
        let window = gtk::Window::builder().child(&over).default_width(400).default_height(300).build();
        window.present();
        until("the window", || film.width() > 0);
        let Some(surface) = window.surface().and_downcast::<gdk_x11::X11Surface>() else {
            eprintln!("skipped: only X11 has a pointer that anyone can move");
            return;
        };
        let (x11, _) = x11rb::connect(None).unwrap();
        let point_at = |window: u32, x: f64, y: f64| {
            let (x, y) = ((x * surface.scale()) as i16, (y * surface.scale()) as i16);
            x11.warp_pointer(x11rb::NONE, window, 0, 0, 0, 0, x, y).unwrap().check().unwrap();
        };
        let (left, top) = window.surface_transform();
        let (width, height) = (f64::from(window.width()), f64::from(window.height()));
        let film_at = || point_at(surface.xid() as u32, left + width / 2.0, top + height / 2.0);
        let corner_at = || point_at(surface.xid() as u32, left + width - 20.0, top + 20.0);
        let on_film = || under_pointer(&window).is_some_and(|widget| widget == film);
        let on_buttons = || under_pointer(&window).is_some_and(|widget| is_button(&widget));

        // As NSH puts them over the app: here under a pointer that rests.
        corner_at();
        until("the pointer in the corner", on_film);
        let buttons = gtk::WindowControls::new(gtk::PackType::End);
        buttons.set_decoration_layout(Some(":minimize,maximize,close"));
        buttons.set_halign(gtk::Align::End);
        buttons.set_valign(gtk::Align::Start);
        over.add_overlay(&buttons);
        until("the buttons under the pointer", on_buttons);
        film_at();
        until("the pointer on the film", on_film);
        corner_at();
        until("the pointer on the buttons", on_buttons);

        // Another window over them.
        let above = gtk::Window::builder().default_width(400).default_height(300).build();
        above.present();
        until("the window above", || above.is_mapped() && under_pointer(&above).is_some());
        assert!(under_pointer(&window).is_none());
        above.destroy();
        until("the buttons again", on_buttons);
        window.destroy();
    }
}
