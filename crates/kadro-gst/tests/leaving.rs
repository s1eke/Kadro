//! A program that ends while a film plays. The film's pipeline has to be down
//! by then: what goes on while the graphics card's driver is unloaded crashes.
//! Needs a display, as `gtk.rs` does.

#![cfg(target_os = "linux")]

mod films;

use std::{cell::Cell, rc::Rc, time::Duration};

use gtk::{gio, glib, prelude::*};
use kadro_gst::{StillError, Stills};

#[test]
fn nothing_plays_on_when_the_application_ends() {
    if gtk::init().is_err() {
        eprintln!("skipped: no display");
        return;
    }
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("film.mkv");
    gst::init().unwrap();
    let pictures: Vec<_> = (0..30).map(|at| (at, 100)).collect();
    films::make(&path, &pictures, "vp8enc deadline=1 ! matroskamux");

    let app = gtk::Application::builder()
        .application_id("app.kadro.test")
        .flags(gio::ApplicationFlags::NON_UNIQUE)
        .build();
    let played = Rc::new(Cell::new(false));
    let kept = Rc::new(Cell::new(None));
    app.connect_activate({
        let (path, played, kept) = (path.clone(), played.clone(), kept.clone());
        move |app| {
            kadro_gst::install().unwrap();
            let stream = gtk::MediaFile::for_filename(&path);
            let picture = gtk::Picture::for_paintable(&stream);
            let window = gtk::ApplicationWindow::builder().application(app).child(&picture).build();
            window.present();
            stream.play();
            let played = played.clone();
            stream.connect_timestamp_notify(move |stream| {
                if stream.timestamp() > 300_000 && !played.replace(true) {
                    assert_eq!(kadro_gst::open_streams(), 1);
                    window.close();
                }
            });
            // As NSH does with GTK before 4.24.2.
            kept.set(Some(stream));
        }
    });
    glib::timeout_add_local_once(Duration::from_secs(20), {
        let app = app.clone();
        move || app.quit()
    });
    let uri = glib::filename_to_uri(&path, None).unwrap();
    let still = Stills::open(&uri, Some(160)).unwrap();
    assert!(still.at(10.0, false).is_ok());

    app.run_with_args::<&str>(&[]);

    assert!(played.get());
    let stream = kept.take().unwrap();
    assert_eq!(kadro_gst::open_streams(), 0);
    assert_eq!((stream.intrinsic_width(), stream.error()), (0, None));
    assert!(still.at(20.0, false).is_err());
    assert!(matches!(Stills::open(&uri, None), Err(StillError::Leaving)));
}
