//! Films for the tests, with a picture only when something changes.

use std::path::Path;

use gst::prelude::*;

/// Writes a film to `path`: at each of these seconds a picture of this grey
/// comes up. `encoded` is what makes a file of them, in the words of
/// `gst-launch`.
pub fn make(path: &Path, pictures: &[(u64, u8)], encoded: &str) {
    let pipeline = gst::parse::launch(&format!(
        "appsrc name=pictures format=time \
           caps=video/x-raw,format=I420,width=64,height=36,framerate=1/1 \
         ! {encoded} ! filesink location=\"{}\"",
        path.display()
    ))
    .unwrap();
    let source = pipeline.dynamic_cast_ref::<gst::Bin>().unwrap().by_name("pictures").unwrap();
    let source = source.downcast::<gst_app::AppSrc>().unwrap();
    pipeline.set_state(gst::State::Playing).unwrap();
    for (seconds, grey) in pictures {
        // The brightness of every point, then colours: none.
        let points = [vec![*grey; 64 * 36], vec![128; 64 * 36 / 2]].concat();
        let mut picture = gst::Buffer::from_slice(points);
        picture.get_mut().unwrap().set_pts(gst::ClockTime::from_seconds(*seconds));
        source.push_buffer(picture).unwrap();
    }
    source.end_of_stream().unwrap();
    let done = pipeline.bus().unwrap().timed_pop_filtered(
        gst::ClockTime::from_seconds(60),
        &[gst::MessageType::Eos, gst::MessageType::Error],
    );
    pipeline.set_state(gst::State::Null).unwrap();
    let done = done.expect("the film is made in time");
    assert_eq!(done.type_(), gst::MessageType::Eos, "{done:?}");
}
