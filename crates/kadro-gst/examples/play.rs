//! Plays a file the way NSH's `Video` does (`gtk::MediaFile` in a
//! `gtk::Picture`), to try the backend without the app, and tells what it is
//! and which decoder it goes through:
//!
//! ```sh
//! cargo run -p kadro-gst --example play -- video.mp4 1.5
//! ```

#[cfg(not(target_os = "linux"))]
fn main() {}

#[cfg(target_os = "linux")]
fn main() {
    use gtk::{glib, prelude::*};

    let mut args = std::env::args().skip(1);
    let source = args.next().expect("a path or URL to play");
    let rate: f64 = args.next().map_or(1.0, |r| r.parse().expect("a speed"));

    gtk::init().expect("a display");
    kadro_gst::install().expect("the backend installs");
    kadro_gst::set_rate(&source, rate);
    let file = if source.contains("://") {
        gtk::gio::File::for_uri(&source)
    } else {
        gtk::gio::File::for_path(&source)
    };
    let stream = gtk::MediaFile::for_file(&file);
    println!("backend: {}", stream.type_().name());

    let picture = gtk::Picture::for_paintable(&stream);
    let window = gtk::Window::builder()
        .title("kadro-gst")
        .default_width(960)
        .default_height(540)
        .child(&picture)
        .build();
    let main_loop = glib::MainLoop::new(None, false);
    window.connect_close_request({
        let main_loop = main_loop.clone();
        move |_| {
            main_loop.quit();
            glib::Propagation::Proceed
        }
    });
    stream.connect_error_notify(|stream| eprintln!("error: {:?}", stream.error()));
    stream.play();
    window.present();
    let playing = source.clone();
    glib::timeout_add_seconds_local_once(2, move || match kadro_gst::facts(&playing) {
        Some(facts) => println!("{facts:#?}"),
        None => println!("nothing plays"),
    });
    main_loop.run();
    // An application ([`gtk::Application`]) has this done when it ends.
    kadro_gst::release(&source);
}
