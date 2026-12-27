//! What becomes of a stream when its decoder is changed, or fails. The
//! graphics card is played by an element that says it is one.

use std::{
    sync::{Mutex, MutexGuard},
    time::Duration,
};

use super::{
    tests::{Rig, clip_of, with_clip},
    *,
};
use crate::decoders;

/// How wide the clip is that the card decodes: the other tests' clips are not
/// its business.
const WIDTH: u32 = 176;

mod card {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use gst::{glib, prelude::*, subclass::prelude::*};

    /// How many pictures it decodes before it fails.
    pub static LASTS: AtomicUsize = AtomicUsize::new(usize::MAX);

    mod imp {
        use std::sync::LazyLock;

        use super::*;

        #[derive(Default)]
        pub struct Card;

        #[glib::object_subclass]
        impl ObjectSubclass for Card {
            const NAME: &'static str = "KadroTestCard";
            type Type = super::Card;
            type ParentType = gst::Bin;
        }

        impl ObjectImpl for Card {
            fn constructed(&self) {
                self.parent_constructed();
                let bin = self.obj();
                let decoder = gst::ElementFactory::make("vp8dec").build().unwrap();
                bin.add(&decoder).unwrap();
                for name in ["sink", "src"] {
                    let pad = decoder.static_pad(name).unwrap();
                    let ghost = gst::GhostPad::builder_with_target(&pad).unwrap();
                    bin.add_pad(&ghost.name(name).build()).unwrap();
                }
                let (card, decoded) = (bin.downgrade(), AtomicUsize::new(0));
                let out = decoder.static_pad("src").unwrap();
                out.add_probe(gst::PadProbeType::BUFFER, move |_, info| {
                    if decoded.fetch_add(1, Ordering::Relaxed) < LASTS.load(Ordering::Relaxed) {
                        return gst::PadProbeReturn::Ok;
                    }
                    if let Some(card) = card.upgrade() {
                        gst::element_error!(card, gst::StreamError::Decode, ["out of order"]);
                    }
                    info.data = None;
                    info.flow_res = Err(gst::FlowError::Error);
                    gst::PadProbeReturn::Handled
                });
            }
        }

        impl GstObjectImpl for Card {}

        impl ElementImpl for Card {
            fn metadata() -> Option<&'static gst::subclass::ElementMetadata> {
                static METADATA: LazyLock<gst::subclass::ElementMetadata> = LazyLock::new(|| {
                    gst::subclass::ElementMetadata::new(
                        "A graphics card",
                        "Codec/Decoder/Video/Hardware",
                        "Decodes until told to fail",
                        "Kadro",
                    )
                });
                Some(&METADATA)
            }

            fn pad_templates() -> &'static [gst::PadTemplate] {
                static TEMPLATES: LazyLock<Vec<gst::PadTemplate>> = LazyLock::new(|| {
                    let coming = gst::Caps::builder("video/x-vp8")
                        .field("width", super::super::WIDTH as i32)
                        .build();
                    let going = gst::Caps::builder("video/x-raw").build();
                    let always = gst::PadPresence::Always;
                    vec![
                        gst::PadTemplate::new("sink", gst::PadDirection::Sink, always, &coming)
                            .unwrap(),
                        gst::PadTemplate::new("src", gst::PadDirection::Src, always, &going)
                            .unwrap(),
                    ]
                });
                &TEMPLATES
            }
        }

        impl BinImpl for Card {}
    }

    glib::wrapper! {
        pub struct Card(ObjectSubclass<imp::Card>) @extends gst::Bin, gst::Element, gst::Object;
    }
}

/// Puts the card in, to fail after `lasts` pictures. It is every test's here:
/// one at a time.
fn insert(lasts: usize) -> MutexGuard<'static, ()> {
    static CARD: Mutex<()> = Mutex::new(());
    let card = CARD.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    gst::init().unwrap();
    if gst::ElementFactory::find("testcard").is_none() {
        let rank = gst::Rank::PRIMARY + 100;
        gst::Element::register(None, "testcard", rank, card::Card::static_type()).unwrap();
    }
    card::LASTS.store(lasts, std::sync::atomic::Ordering::Relaxed);
    decoders::set(true);
    decoders::apply();
    card
}

fn decoder(rig: &Rig) -> String {
    let video = rig.engine.facts().video;
    video.map(|video| video.decoder).unwrap_or_default()
}

fn times(rig: &Rig, event: &str) -> usize {
    let events = rig.events.borrow();
    events.iter().filter(|heard| heard.starts_with(event)).count()
}

#[test]
fn the_processor_goes_on_when_the_card_fails() {
    // Two seconds of film.
    let _card = insert(50);
    with_clip(clip_of(WIDTH), 1.0, |rig| {
        let video = rig.engine.facts().video.unwrap();
        assert!(video.hardware && !video.fell_back, "{video:?}");
        assert_eq!((video.width, video.height, video.bits), (WIDTH, 90, 8));
        assert_eq!((video.codec.as_str(), video.frame_rate), ("VP8", Some(25.0)));
        rig.engine.play();
        rig.until("the processor", || decoder(rig) == "vp8dec");
        rig.until("the way back", || rig.engine.prepared.get());
        rig.settle();
        let at = rig.engine.position().seconds_f64();
        assert!((0.8..2.5).contains(&at), "went on at {at} s");
        rig.listen().assert_at(1.0);
        let video = rig.engine.facts().video.unwrap();
        assert!(!video.hardware && video.fell_back, "{video:?}");
        assert_eq!((times(rig, "Prepared"), times(rig, "Failed")), (1, 0));

        // Asked to try the card again, it gives way again.
        rig.engine.choose_decoder();
        rig.until("the way back", || rig.engine.prepared.get());
        rig.settle();
        assert_eq!(decoder(rig), "testcard");
        rig.until("the processor", || decoder(rig) == "vp8dec");
        rig.until("the way back", || rig.engine.prepared.get());
        assert_eq!((times(rig, "Prepared"), times(rig, "Failed")), (1, 0));
    });
}

#[test]
fn a_card_that_never_shows_a_picture_is_passed_over() {
    let _card = insert(0);
    with_clip(clip_of(WIDTH), 2.0, |rig| {
        rig.engine.play();
        rig.settle();
        rig.listen().assert_at(2.0);
        assert_eq!(decoder(rig), "vp8dec");
        assert_eq!((times(rig, "Prepared"), times(rig, "Failed")), (1, 0));
    });
}

#[test]
fn another_decoder_goes_on_from_where_it_is() {
    let _card = insert(usize::MAX);
    with_clip(clip_of(WIDTH), 2.0, |rig| {
        rig.engine.seek(gst::ClockTime::from_seconds(5));
        rig.settle();
        rig.engine.play();
        rig.run_for(Duration::from_millis(500));
        let mut before = rig.engine.position();
        for (on, name) in [(false, "vp8dec"), (true, "testcard")] {
            assert!(decoders::set(on) && !decoders::set(on));
            rig.engine.choose_decoder();
            assert!(rig.engine.position() >= before, "at once");
            rig.until("the other decoder", || rig.engine.prepared.get());
            rig.settle();
            assert_eq!(decoder(rig), name);
            let moved = rig.engine.position().seconds_f64() - before.seconds_f64();
            assert!((0.0..0.7).contains(&moved), "{moved} s on");
            rig.listen().assert_at(2.0);
            before = rig.engine.position();
        }
        assert_eq!((times(rig, "Prepared"), times(rig, "Failed")), (1, 0));
    });
}

#[test]
fn another_decoder_leaves_a_film_that_ended_alone() {
    let _card = insert(usize::MAX);
    with_clip(clip_of(WIDTH), 1.0, |rig| {
        rig.engine.seek(gst::ClockTime::from_mseconds(19_500));
        rig.settle();
        rig.engine.play();
        rig.until("the end", || rig.engine.ended.get());
        decoders::set(false);
        rig.engine.choose_decoder();
        rig.run_for(Duration::from_millis(300));
        assert_eq!(times(rig, "Ended"), 1);
        decoders::set(true);
    });
}

#[test]
fn fields_stay_off_the_card() {
    gst::init().unwrap();
    let caps = |text: &str| text.parse::<gst::Caps>().unwrap();
    assert!(has_fields(&caps("video/x-h264, coded-picture-structure=field")));
    assert!(!has_fields(&caps("video/x-h264, coded-picture-structure=frame")));
    assert!(has_fields(&caps("video/mpeg, mpegversion=2, interlace-mode=mixed")));
    assert!(!has_fields(&caps("video/mpeg, mpegversion=2, interlace-mode=progressive")));
    assert!(!has_fields(&caps("video/x-av1")));

    let taken = caps(
        "video/x-raw(memory:DMABuf), format=DMA_DRM; video/x-raw(memory:GLMemory), format=NV12; \
         video/x-raw(memory:SystemMemory, meta:GstVideoOverlayComposition), format=NV12; \
         video/x-raw, format={ NV12, I420 }",
    );
    let left = without_card_memory(&taken);
    assert_eq!(left.size(), 2, "{left:?}");
    assert!(!left.to_string().contains("GLMemory") && !left.to_string().contains("DMABuf"));
}
