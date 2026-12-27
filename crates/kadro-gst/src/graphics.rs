//! The graphics card the desktop is drawn with, and what NVIDIA's driver asks
//! of an app that plays video.

use std::{fs, path::Path};

use gst_gl::prelude::*;

/// The kernel driver of the graphics card that draws the desktop.
///
/// A machine may have several. The one its firmware started with is the one
/// desktops take: in a laptop, the processor's own rather than the NVIDIA card
/// next to it.
pub(crate) fn driver() -> Option<String> {
    driver_among(Path::new("/sys/class/drm"))
}

fn driver_among(cards: &Path) -> Option<String> {
    let mut any = None;
    for card in fs::read_dir(cards).ok()?.flatten() {
        // `card0`, and neither its outputs (`card0-DP-1`) nor `renderD128`.
        let name = card.file_name();
        let number = name.to_str().and_then(|name| name.strip_prefix("card"));
        if !number.is_some_and(|number| number.bytes().all(|digit| digit.is_ascii_digit())) {
            continue;
        }
        let device = card.path().join("device");
        let Ok(driver) = fs::canonicalize(device.join("driver")) else {
            continue;
        };
        let driver = driver.file_name().map(|name| name.to_string_lossy().into_owned());
        if fs::read_to_string(device.join("boot_vga")).is_ok_and(|first| first.trim() == "1") {
            return driver;
        }
        any = any.or(driver);
    }
    any
}

/// Asks GTK for desktop OpenGL on NVIDIA's driver.
///
/// NVIDIA's decoders share their frames with desktop OpenGL only, and GTK
/// takes OpenGL ES where it can: every frame would leave the card, and go back
/// to be drawn (4K at 60 a second: a whole processor core instead of half of
/// one). GTK reads the choice when it starts and has no function for it. Where
/// it cannot do as asked it takes OpenGL ES as before, and [`match_gtk`]
/// follows.
extern "C" fn before_main() {
    if driver().as_deref() != Some("nvidia") {
        return;
    }
    const WISH: &str = "gl-prefer-gl";
    let debug = match std::env::var("GDK_DEBUG") {
        Ok(debug) if debug.contains("gl-") => return,
        Ok(debug) if !debug.is_empty() => format!("{debug},{WISH}"),
        _ => WISH.to_owned(),
    };
    // SAFETY: it runs before `main`, while the process has a single thread.
    unsafe { std::env::set_var("GDK_DEBUG", debug) };
}

/// Runs [`before_main`]: what is in this section runs when the program is
/// loaded.
#[used]
#[unsafe(link_section = ".init_array")]
static BEFORE_MAIN: extern "C" fn() = before_main;

/// Has GStreamer make the kind of OpenGL context GTK has: two kinds cannot
/// share frames, and GStreamer tries only the first it can make.
pub(crate) fn match_gtk(sink: &gst::Element) {
    let gtk = ask::<gst_gl::GLContext>(sink, "gst.gl.app_context", |context| {
        context.structure().get("context").ok()
    });
    let display = ask::<gst_gl::GLDisplay>(sink, "gst.gl.GLDisplay", |context| {
        context.gl_display()
    });
    if let (Some(gtk), Some(display)) = (gtk, display) {
        display.filter_gl_api(gtk.gl_api());
    }
}

fn ask<T>(sink: &gst::Element, what: &str, read: fn(&gst::ContextRef) -> Option<T>) -> Option<T> {
    // Its pad answers; the element itself does not.
    let mut query = gst::query::Context::new(what);
    if !sink.static_pad("sink")?.query(&mut query) {
        return None;
    }
    read(query.context()?)
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::symlink;

    use super::*;

    #[test]
    fn finds_the_card_the_desktop_is_drawn_with() {
        let folder = std::env::temp_dir().join(format!("kadro-cards-{}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        assert_eq!(driver_among(&folder), None);

        let add = |card: &str, driver: &str, first: Option<&str>| {
            let device = folder.join(card).join("device");
            fs::create_dir_all(&device).unwrap();
            fs::create_dir_all(folder.join("drivers").join(driver)).unwrap();
            symlink(folder.join("drivers").join(driver), device.join("driver")).unwrap();
            if let Some(first) = first {
                fs::write(device.join("boot_vga"), format!("{first}\n")).unwrap();
            }
        };
        // Outputs and render nodes stand next to the cards.
        add("card0-DP-1", "output", Some("1"));
        add("renderD128", "render", Some("1"));
        assert_eq!(driver_among(&folder), None);
        // A board with one card and no firmware to speak of.
        add("card1", "nvidia", None);
        assert_eq!(driver_among(&folder).as_deref(), Some("nvidia"));
        // A laptop with two.
        fs::write(folder.join("card1/device/boot_vga"), "0\n").unwrap();
        add("card0", "i915", Some("1"));
        assert_eq!(driver_among(&folder).as_deref(), Some("i915"));
        fs::remove_dir_all(&folder).unwrap();
    }
}
