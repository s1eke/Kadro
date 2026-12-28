//! Which decoders video goes through: the graphics card's, or the processor's.
//!
//! GStreamer tries the decoders for a stream in the order of their rank, and
//! ranks those of graphics cards first. `playbin3` has nothing to say
//! otherwise (`force-sw-decoders` does nothing there), so the ranks are what
//! is changed here. They are the whole process's: what is set holds for every
//! stream that opens from then on.

use std::sync::{
    Mutex, OnceLock,
    atomic::{AtomicBool, Ordering},
};

use gst::prelude::*;

/// Whether the graphics card may decode.
static HARDWARE: AtomicBool = AtomicBool::new(true);

/// How many streams that open now keep it from it ([`Software`]).
static HELD: Mutex<usize> = Mutex::new(0);

/// Whether an element of `factory` decodes video.
pub(crate) fn decodes_video(factory: &gst::ElementFactory) -> bool {
    factory.has_type(gst::ElementFactoryType::DECODER | gst::ElementFactoryType::MEDIA_VIDEO)
}

/// Whether `decoder` runs on the graphics card.
pub(crate) fn is_hardware(decoder: &gst::Element) -> bool {
    decoder
        .factory()
        .is_some_and(|factory| factory.has_type(gst::ElementFactoryType::HARDWARE))
}

/// The graphics cards' decoders, with the rank each has while they are used.
/// Those GStreamer never picks by itself are left out.
pub(crate) fn hardware() -> &'static [(gst::ElementFactory, gst::Rank)] {
    static ALL: OnceLock<Vec<(gst::ElementFactory, gst::Rank)>> = OnceLock::new();
    ALL.get_or_init(|| {
        let nvidia = crate::graphics::driver().is_none_or(|driver| driver == "nvidia");
        gst::ElementFactory::factories_with_type(
            gst::ElementFactoryType::DECODER | gst::ElementFactoryType::MEDIA_VIDEO,
            gst::Rank::MARGINAL,
        )
        .into_iter()
        .filter(|factory| factory.has_type(gst::ElementFactoryType::HARDWARE))
        .map(|factory| {
            // Where the desktop is drawn by another card, a frame decoded on
            // NVIDIA's has to go through memory to be seen: that card's own
            // decoders go first.
            let there = nvidia || factory.name().starts_with("nv");
            let rank = factory.rank() + if there { 0 } else { 1 };
            (factory, rank)
        })
        .collect()
    })
}

/// Brings the ranks in line with what is asked for. GStreamer must run.
pub(crate) fn apply() {
    let held = HELD.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    apply_with(*held);
}

fn apply_with(held: usize) {
    let used = held == 0 && HARDWARE.load(Ordering::Relaxed);
    let registry = gst::Registry::get();
    for (factory, rank) in hardware() {
        factory.set_rank(if used { *rank } else { gst::Rank::NONE });
        // A pipeline that was open before keeps its list of decoders until
        // the registry changes, which a rank is not.
        registry.remove_feature(factory);
        let _ = registry.add_feature(factory);
    }
}

/// Lets the graphics card decode, or not, in streams that open from now on.
/// Says whether that is a change. GStreamer may start later: see [`apply`].
pub(crate) fn set(on: bool) -> bool {
    if HARDWARE.swap(on, Ordering::Relaxed) == on {
        return false;
    }
    // SAFETY: it only asks whether GStreamer was started.
    if unsafe { gst::ffi::gst_is_initialized() } != gst::glib::ffi::GFALSE {
        apply();
    }
    true
}

/// While one lives, streams that open are decoded by the processor.
pub(crate) struct Software(());

impl Software {
    pub(crate) fn hold() -> Self {
        let mut held = HELD.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        *held += 1;
        apply_with(*held);
        Software(())
    }
}

impl Drop for Software {
    fn drop(&mut self) {
        let mut held = HELD.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        *held -= 1;
        apply_with(*held);
    }
}

/// The video decoder at work in `pipeline`.
pub(crate) fn of(pipeline: &gst::Element) -> Option<gst::Element> {
    find(pipeline, |element| element.factory().is_some_and(|factory| decodes_video(&factory)))
}

/// The first element in `pipeline` that is what is looked for.
pub(crate) fn find(
    pipeline: &gst::Element,
    wanted: impl Fn(&gst::Element) -> bool,
) -> Option<gst::Element> {
    let mut elements = pipeline.dynamic_cast_ref::<gst::Bin>()?.iterate_recurse();
    loop {
        match elements.next() {
            Ok(Some(element)) if wanted(&element) => return Some(element),
            Ok(Some(_)) => {}
            // It changed underneath: look again from the start.
            Err(gst::IteratorError::Resync) => elements.resync(),
            Ok(None) | Err(_) => return None,
        }
    }
}

/// Tells `made` of each video decoder that comes to be in `pipeline`.
pub(crate) fn watch(
    pipeline: &gst::Element,
    made: impl Fn(&gst::Element) + Send + Sync + 'static,
) {
    fn decodes(element: &gst::Element) -> bool {
        element.factory().is_some_and(|factory| decodes_video(&factory))
    }
    pipeline.connect("deep-element-added", false, move |args| {
        let element = args.get(2).and_then(|value| value.get::<gst::Element>().ok());
        if let Some(element) = element
            && decodes(&element)
        {
            // Some are made of others: the outermost is the one chosen.
            let mut parent = element.parent();
            while let Some(object) = parent {
                if object.downcast_ref::<gst::Element>().is_some_and(decodes) {
                    return None;
                }
                parent = object.parent();
            }
            made(&element);
        }
        None
    });
}
