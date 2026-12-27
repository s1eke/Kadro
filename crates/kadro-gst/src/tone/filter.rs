//! The element that does it on the graphics card, between `glupload` and
//! `glcolorconvert`. Films made for usual screens pass through untouched.
//!
//! It lets through what lies in OpenGL's textures only. `glupload` would also
//! hand frames on as they lie in the system's memory (`DMABuf`), and GTK, which
//! is not told what their values mean, takes all of them for standard
//! definition: skin turns out too red. [`offer_textures`] belongs to this.
//!
//! It takes the decoder's own planes, with all of their bits. Eight bits, as
//! `glcolorconvert` gives them, are too few for HDR: skies would come out in
//! steps.

use gst::glib;
use gst_gl::prelude::*;

glib::wrapper! {
    pub(crate) struct ToneFilter(ObjectSubclass<imp::ToneFilter>)
        @extends gst_gl::GLFilter, gst_gl::GLBaseFilter, gst_gl::gst_base::BaseTransform,
            gst::Element, gst::Object;
}

impl ToneFilter {
    pub(crate) fn new() -> Self {
        glib::Object::new()
    }
}

/// Has the processor's decoders write into memory that goes to the card as
/// textures. GStreamer 1.28 offers them another kind first (`udmabuf`), which
/// the card is to read where it lies. NVIDIA's driver refuses that, and nobody
/// notices: the picture stays green.
pub(crate) fn offer_textures(upload: &gst::Element) {
    let Some(pad) = upload.static_pad("sink") else {
        return;
    };
    let answered = gst::PadProbeType::QUERY_DOWNSTREAM | gst::PadProbeType::PULL;
    pad.add_probe(answered, |_, info| {
        if let Some(gst::QueryViewMut::Allocation(answer)) =
            info.query_mut().map(gst::QueryRef::view_mut)
        {
            let others: Vec<u32> = (0..)
                .zip(answer.allocation_pools())
                .filter(|(_, (pool, ..))| {
                    !pool.as_ref().is_some_and(|pool| pool.is::<gst_gl::GLBufferPool>())
                })
                .map(|(index, _)| index)
                .collect();
            for index in others.into_iter().rev() {
                answer.remove_nth_allocation_pool(index);
            }
        }
        gst::PadProbeReturn::Ok
    });
}

mod imp {
    use std::sync::{LazyLock, Mutex};

    use gst_gl::{
        GLContext, GLMemory, GLSLProfile, GLSLStage, GLSLVersion, GLShader,
        GLVideoFrameRef, gst_base::subclass::BaseTransformMode, subclass::GLFilterMode,
        subclass::prelude::*,
    };
    use gst_video::{VideoColorRange, VideoFormat, VideoInfo};

    use super::*;
    use crate::tone::Tone;

    const VERTEX_SHADER: u32 = 0x8B31;
    const FRAGMENT_SHADER: u32 = 0x8B30;
    const TEXTURE_2D: u32 = 0x0DE1;
    const TEXTURE0: u32 = 0x84C0;
    /// The base class takes the first texture unit for itself, and the second
    /// for the first plane.
    const UNIT: u32 = 2;

    /// Pictures whose planes are read here, by the names caps have for them.
    const PLANAR: &[VideoFormat] = &[
        VideoFormat::P01010le,
        VideoFormat::P012Le,
        VideoFormat::P016Le,
        VideoFormat::I42010le,
        VideoFormat::I42012le,
        VideoFormat::I42210le,
        VideoFormat::I42212le,
        VideoFormat::Y44410le,
        VideoFormat::Y44412le,
    ];

    const VERTEX: &str = "
        in vec4 a_position;
        in vec2 a_texcoord;
        out vec2 v_texcoord;
        void main() {
            gl_Position = a_position;
            v_texcoord = a_texcoord;
        }";

    #[derive(Default)]
    pub(crate) struct ToneFilter {
        film: Mutex<Option<Film>>,
    }

    /// The film that comes in.
    struct Film {
        tone: Tone,
        input: VideoInfo,
        output: VideoInfo,
        /// Its pictures came from another part of the system as they are: the
        /// card turns them into colours while it reads them.
        external: bool,
        gl: Option<Program>,
    }

    /// What the graphics card needs for it.
    struct Program {
        shader: GLShader,
        active_texture: unsafe extern "system" fn(u32),
        bind_texture: unsafe extern "system" fn(u32, u32),
    }

    #[glib::object_subclass]
    impl ObjectSubclass for ToneFilter {
        const NAME: &'static str = "KadroToneFilter";
        type Type = super::ToneFilter;
        type ParentType = gst_gl::GLFilter;
    }

    impl ObjectImpl for ToneFilter {}
    impl GstObjectImpl for ToneFilter {}

    impl ElementImpl for ToneFilter {
        fn metadata() -> Option<&'static gst::subclass::ElementMetadata> {
            static METADATA: LazyLock<gst::subclass::ElementMetadata> = LazyLock::new(|| {
                gst::subclass::ElementMetadata::new(
                    "HDR on usual screens",
                    "Filter/Effect/Video",
                    "Brings the light and the colours of HDR down to a usual screen's",
                    "Kadro",
                )
            });
            Some(&METADATA)
        }

        fn pad_templates() -> &'static [gst::PadTemplate] {
            static TEMPLATES: LazyLock<Vec<gst::PadTemplate>> = LazyLock::new(|| {
                let textures = "video/x-raw(memory:GLMemory);
                    video/x-raw(memory:GLMemory, meta:GstVideoOverlayComposition)";
                let textures: gst::Caps = textures.parse().expect("caps");
                [("sink", gst::PadDirection::Sink), ("src", gst::PadDirection::Src)]
                    .map(|(name, direction)| {
                        let always = gst::PadPresence::Always;
                        gst::PadTemplate::new(name, direction, always, &textures)
                            .expect("a pad template")
                    })
                    .into()
            });
            TEMPLATES.as_ref()
        }
    }

    impl BaseTransformImpl for ToneFilter {
        const MODE: BaseTransformMode = BaseTransformMode::NeverInPlace;
        const PASSTHROUGH_ON_SAME_CAPS: bool = true;
        const TRANSFORM_IP_ON_PASSTHROUGH: bool = false;

        fn transform_caps(
            &self,
            direction: gst::PadDirection,
            caps: &gst::Caps,
            filter: Option<&gst::Caps>,
        ) -> Option<gst::Caps> {
            let caps = match direction {
                gst::PadDirection::Sink => shown_as(caps),
                _ => made_from(caps),
            };
            Some(match filter {
                Some(filter) => filter.intersect_with_mode(&caps, gst::CapsIntersectMode::First),
                None => caps,
            })
        }
    }

    impl GLBaseFilterImpl for ToneFilter {
        fn gl_stop(&self) {
            // The card's things go on its own thread, which this is.
            if let Some(film) = &mut *self.film.lock().unwrap() {
                film.gl = None;
            }
            self.parent_gl_stop();
        }
    }

    impl GLFilterImpl for ToneFilter {
        const MODE: GLFilterMode = GLFilterMode::Buffer;
        const ADD_RGBA_PAD_TEMPLATES: bool = false;

        fn set_caps(
            &self,
            input: &gst::Caps,
            output: &gst::Caps,
        ) -> Result<(), gst::LoggableError> {
            let external = input.structure(0).is_some_and(|picture| {
                picture.get::<&str>("texture-target") == Ok("external-oes")
            });
            let film = Tone::of(input).filter(|_| input != output).map(|tone| {
                Ok::<_, glib::BoolError>(Film {
                    tone,
                    input: VideoInfo::from_caps(input)?,
                    output: VideoInfo::from_caps(output)?,
                    external,
                    gl: None,
                })
            });
            *self.film.lock().unwrap() = film.transpose()?;
            GLFilterImplExt::parent_set_caps(self, input, output)
        }

        fn filter(
            &self,
            input: &gst::Buffer,
            output: &gst::Buffer,
        ) -> Result<(), gst::LoggableError> {
            let mut film = self.film.lock().unwrap();
            let film = film.as_mut().ok_or_else(|| failure("no caps were set"))?;
            self.draw(film, input, output)
        }
    }

    impl ToneFilter {
        fn draw(
            &self,
            film: &mut Film,
            input: &gst::Buffer,
            output: &gst::Buffer,
        ) -> Result<(), gst::LoggableError> {
            // Mapped, planes that are still in memory go to the card.
            let _read = GLVideoFrameRef::from_buffer_ref_readable(input, &film.input)?;
            // SAFETY: the base class made it for this picture, and waits.
            let written = unsafe { gst::BufferRef::from_mut_ptr(output.as_ptr().cast_mut()) };
            let _written = GLVideoFrameRef::from_buffer_ref_writable(written, &film.output)?;

            let planes = (0..input.n_memory())
                .map(|index| plane(input, index))
                .collect::<Result<Vec<_>, _>>()?;
            let target = plane(output, 0)?;
            if film.gl.is_none() {
                film.gl = Some(Program::new(planes[0].context(), film)?);
            }
            let Some(gl) = &film.gl else {
                return Err(failure("there is no program"));
            };
            gl.shader.use_();
            for (unit, (name, plane)) in (UNIT..).zip(["tex_u", "tex_v"].iter().zip(&planes[1..])) {
                // SAFETY: this is the thread of the context they belong to.
                unsafe {
                    (gl.active_texture)(TEXTURE0 + unit);
                    (gl.bind_texture)(TEXTURE_2D, plane.texture_id());
                }
                gl.shader.set_uniform_1i(name, unit as i32);
            }
            self.obj().render_to_target_with_shader(&planes[0], &target, &gl.shader);
            Ok(())
        }
    }

    impl Program {
        fn new(context: &GLContext, film: &Film) -> Result<Self, gst::LoggableError> {
            let es = context.gl_api().contains(gst_gl::GLAPI::GLES2);
            let (version, profile, first) = if es {
                (GLSLVersion::_300, GLSLProfile::ES, "#version 300 es\n")
            } else {
                (GLSLVersion::_150, GLSLProfile::CORE, "#version 150\n")
            };
            let planes = match film.input.format_info().is_yuv() {
                true => film.input.n_planes(),
                false => 1,
            };
            let mut head = first.to_owned();
            // Extensions come before everything else.
            if film.external {
                head += "#extension GL_OES_EGL_image_external_essl3 : require\n#define EXTERNAL\n";
            }
            head += &format!("#define PLANES {planes}\n");
            if film.tone.hlg {
                head += "#define HLG\n";
            }
            let compiled = |kind, sources: &[&str]| {
                let stage = GLSLStage::with_strings(context, kind, version, profile, sources);
                stage.compile().map_err(failure)?;
                Ok::<_, gst::LoggableError>(stage)
            };
            let shader = GLShader::new(context);
            shader.attach(&compiled(VERTEX_SHADER, &[first, VERTEX])?)?;
            shader.attach(&compiled(FRAGMENT_SHADER, &[&head, include_str!("shader.frag")])?)?;
            // Where the base class looks for them once, for all shaders.
            shader.bind_attribute_location(0, "a_position");
            shader.bind_attribute_location(1, "a_texcoord");
            shader.link().map_err(failure)?;

            shader.use_();
            let Tone { peak, white, knee, .. } = film.tone;
            shader.set_uniform_1f("peak", peak);
            shader.set_uniform_1f("white", white);
            shader.set_uniform_1f("knee", knee);
            if planes > 1 {
                let [y, y0, c, c0] = values_of(&film.input);
                shader.set_uniform_4f("values", y, y0, c, c0);
                let [rv, gu, gv, bu] = colours_of(&film.input);
                shader.set_uniform_4f("colours", rv, gu, gv, bu);
            }

            let function = |name: &str| match context.proc_address(name) {
                0 => Err(failure(format!("OpenGL has no {name}"))),
                address => Ok(address),
            };
            let (active, bind) = (function("glActiveTexture")?, function("glBindTexture")?);
            // SAFETY: these are their signatures, on every system.
            let (active_texture, bind_texture) = unsafe {
                (
                    std::mem::transmute::<usize, unsafe extern "system" fn(u32)>(active),
                    std::mem::transmute::<usize, unsafe extern "system" fn(u32, u32)>(bind),
                )
            };
            Ok(Program { shader, active_texture, bind_texture })
        }
    }

    /// What goes out for what comes in: HDR becomes red, green and blue for a
    /// usual screen, everything else stays as it is.
    fn shown_as(caps: &gst::Caps) -> gst::Caps {
        caps.iter_with_features()
            .map(|(picture, features)| {
                let mut picture = picture.to_owned();
                let one = gst::Caps::builder_full_with_any_features()
                    .structure(picture.clone())
                    .build();
                let readable = picture.get::<&str>("format").is_ok_and(|format| {
                    format == "RGBA"
                        || PLANAR.iter().any(|own| own.to_str() == format)
                            && picture.get::<&str>("texture-target") != Ok("external-oes")
                });
                if readable && features.contains("memory:GLMemory") && Tone::of(&one).is_some() {
                    picture.remove_fields([
                        "chroma-site",
                        "content-light-level",
                        "mastering-display-info",
                    ]);
                    picture.set("format", "RGBA");
                    picture.set("colorimetry", "sRGB");
                    picture.set("texture-target", "2D");
                }
                (picture, features.to_owned())
            })
            .collect()
    }

    /// What may come in for what goes out: the same, and HDR where red, green
    /// and blue for a usual screen are taken.
    fn made_from(caps: &gst::Caps) -> gst::Caps {
        let usual = "video/x-raw(ANY), format=RGBA, colorimetry=sRGB, texture-target=2D";
        let usual: gst::Caps = usual.parse().expect("caps");
        let mut all = caps.clone();
        for (picture, features) in caps.intersect(&usual).iter_with_features() {
            let planar = PLANAR.iter().map(|format| format.to_str());
            let mut add = |formats: gst::List, targets: gst::List| {
                let mut picture = picture.to_owned();
                picture.remove_field("colorimetry");
                picture.set("format", formats);
                picture.set("texture-target", targets);
                all.make_mut().append_structure_full(picture, Some(features.to_owned()));
            };
            add(gst::List::new(["RGBA"]), gst::List::new(["2D", "external-oes"]));
            add(gst::List::new(planar), gst::List::new(["2D"]));
        }
        all
    }

    /// How a texture's values, 0 to 1, become brightness and colour: a factor
    /// and what to take away then, for each.
    fn values_of(picture: &VideoInfo) -> [f32; 4] {
        let format = picture.format_info();
        let (depth, shift) = (format.depth()[0], format.shift()[0]);
        let unit = (1u32 << (depth - 8)) as f32;
        let whole = ((1u32 << depth) - 1) as f32;
        let (black, light, grey, colour) = match picture.colorimetry().range() {
            VideoColorRange::Range0_255 => (0.0, whole, 128.0 * unit, whole),
            _ => (16.0 * unit, 219.0 * unit, 128.0 * unit, 224.0 * unit),
        };
        let read = 65535.0 / (1u32 << shift) as f32;
        [read / light, black / light, read / colour, grey / colour]
    }

    /// How much of the two colours goes into red, green, green and blue.
    fn colours_of(picture: &VideoInfo) -> [f32; 4] {
        let (kr, kb) = picture.colorimetry().matrix().kr_kb().unwrap_or((0.2627, 0.0593));
        let kg = 1.0 - kr - kb;
        [
            2.0 * (1.0 - kr),
            -2.0 * kb * (1.0 - kb) / kg,
            -2.0 * kr * (1.0 - kr) / kg,
            2.0 * (1.0 - kb),
        ]
        .map(|part| part as f32)
    }

    fn plane(buffer: &gst::BufferRef, index: usize) -> Result<GLMemory, gst::LoggableError> {
        let memory = buffer.memory(index).ok_or_else(|| failure("a plane is missing"))?;
        memory
            .downcast_memory::<GLMemory>()
            .map_err(|_| failure("a plane is not on the graphics card"))
    }

    fn failure(why: impl std::fmt::Display) -> gst::LoggableError {
        gst::loggable_error!(gst::CAT_RUST, "HDR: {why}")
    }
}

#[cfg(test)]
mod tests {
    use gst_gl::{GLAPI, GLDisplay};
    use gst_video::VideoFormat;

    use super::*;
    use crate::tone::Tone;

    /// Each colour fills a square of so many pixels.
    const SIDE: usize = 32;

    /// Red, green and blue as an HDR film has them: greys from black to the
    /// brightest, a face, a sky, a lamp, and colours no usual screen has.
    const COLOURS: [[f32; 3]; 12] = [
        [0.0, 0.0, 0.0],
        [0.2, 0.2, 0.2],
        [0.4, 0.4, 0.4],
        [0.5807, 0.5807, 0.5807],
        [0.68, 0.68, 0.68],
        [0.7518, 0.7518, 0.7518],
        [0.52, 0.45, 0.42],
        [0.45, 0.52, 0.61],
        [0.74, 0.62, 0.4],
        [0.5, 0.05, 0.05],
        [0.1, 0.5, 0.1],
        [0.1, 0.1, 0.6],
    ];

    /// The colours side by side as a film has them, and what they are after
    /// the rounding.
    fn film(format: VideoFormat) -> (Vec<u8>, Vec<[f32; 3]>) {
        if format == VideoFormat::Rgba {
            let bytes = COLOURS.map(|colour| colour.map(|part| (part * 255.0).round() as u8));
            let row = bytes.iter().flat_map(|[r, g, b]| [*r, *g, *b, 255].repeat(SIDE));
            let row: Vec<u8> = row.collect();
            let rounded = bytes.map(|colour| colour.map(|part| f32::from(part) / 255.0));
            return (row.repeat(SIDE), rounded.into());
        }
        // Brightness and colour of BT.2020 in ten bits.
        let values = COLOURS.map(|[r, g, b]| {
            let y = 0.2627 * r + 0.6780 * g + 0.0593 * b;
            let (cb, cr) = ((b - y) / 1.8814, (r - y) / 1.4746);
            [876.0 * y + 64.0, 896.0 * cb + 512.0, 896.0 * cr + 512.0].map(f32::round)
        });
        let rounded = values.map(|[y, cb, cr]| {
            let (y, cb, cr) = ((y - 64.0) / 876.0, (cb - 512.0) / 896.0, (cr - 512.0) / 896.0);
            let (r, b) = (y + 1.4746 * cr, y + 1.8814 * cb);
            [r, (y - 0.2627 * r - 0.0593 * b) / 0.6780, b].map(|part| part.clamp(0.0, 1.0))
        });
        let shift = if format == VideoFormat::P01010le { 6 } else { 0 };
        let row = |parts: &[usize], each: usize| -> Vec<u8> {
            let one = |value: &[f32; 3]| -> Vec<u8> {
                let bytes = parts.iter().flat_map(|&part| ((value[part] as u16) << shift).to_le_bytes());
                bytes.collect()
            };
            values.iter().flat_map(|value| one(value).repeat(each)).collect()
        };
        let mut picture = row(&[0], SIDE).repeat(SIDE);
        if format == VideoFormat::P01010le {
            picture.extend(row(&[1, 2], SIDE / 2).repeat(SIDE / 2));
        } else {
            picture.extend(row(&[1], SIDE / 2).repeat(SIDE / 2));
            picture.extend(row(&[2], SIDE / 2).repeat(SIDE / 2));
        }
        (picture, rounded.into())
    }

    struct Running(gst::Pipeline);

    impl Drop for Running {
        fn drop(&mut self) {
            let _ = self.0.set_state(gst::State::Null);
        }
    }

    /// Runs a chain of elements to its end with one kind of OpenGL. An error
    /// says why it did not work.
    fn run(api: GLAPI, chain: &[&gst::Element]) -> Result<Running, String> {
        let display = GLDisplay::new();
        display.filter_gl_api(api);
        let mut context = gst::Context::new("gst.gl.GLDisplay", true);
        context.get_mut().unwrap().set_gl_display(Some(&display));
        let pipeline = gst::Pipeline::new();
        pipeline.set_context(&context);
        pipeline.add_many(chain).unwrap();
        gst::Element::link_many(chain).unwrap();
        let running = Running(pipeline);
        let _ = running.0.set_state(gst::State::Playing);
        let end = running.0.bus().unwrap().timed_pop_filtered(
            gst::ClockTime::from_seconds(20),
            &[gst::MessageType::Eos, gst::MessageType::Error],
        );
        match end.as_ref().map(|end| end.view()) {
            Some(gst::MessageView::Eos(_)) => Ok(running),
            other => Err(format!("{other:?}")),
        }
    }

    fn make(name: &str) -> gst::Element {
        gst::ElementFactory::make(name).build().unwrap()
    }

    /// What the card makes of a film with these caps: the middle of each
    /// colour.
    fn shown(api: GLAPI, caps: &gst::Caps, picture: Vec<u8>) -> Vec<[f32; 3]> {
        let source = gst_app::AppSrc::builder().caps(caps).format(gst::Format::Time).build();
        let sink = gst_app::AppSink::builder()
            .caps(&"video/x-raw,format=RGBA".parse().unwrap())
            .sync(false)
            .wait_on_eos(false)
            .build();
        let upload = make("glupload");
        offer_textures(&upload);
        let filter = ToneFilter::new();
        source.push_buffer(gst::Buffer::from_slice(picture)).unwrap();
        source.end_of_stream().unwrap();
        let chain = [
            source.upcast_ref(),
            &upload,
            filter.upcast_ref(),
            &make("gldownload"),
            sink.upcast_ref(),
        ];
        let _running = run(api, &chain).unwrap_or_else(|why| panic!("{caps}: {why}"));
        let sample = sink.pull_sample().unwrap();
        let caps = sample.caps().unwrap().to_owned();
        let colours = caps.structure(0).unwrap().get::<String>("colorimetry").unwrap();
        assert_eq!(colours, "sRGB");
        let pixels = sample.buffer().unwrap().map_readable().unwrap();
        // Many pixels: the pattern against bands evens out.
        let middle = |patch: usize| {
            let mut sum = [0.0; 3];
            for (x, y) in (8..24).flat_map(|x| (8..24).map(move |y| (x, y))) {
                let at = ((y * COLOURS.len() + patch) * SIDE + x) * 4;
                for (sum, value) in sum.iter_mut().zip(&pixels[at..at + 3]) {
                    *sum += f32::from(*value) / 256.0;
                }
            }
            sum
        };
        (0..COLOURS.len()).map(middle).collect()
    }

    #[test]
    fn the_card_shows_what_the_processor_does() {
        gst::init().unwrap();
        for (api, name) in [(GLAPI::OPENGL3, "OpenGL"), (GLAPI::GLES2, "OpenGL ES")] {
            let test = make("gltestsrc");
            test.set_property("num-buffers", 1);
            if let Err(why) = run(api, &[&test, &make("fakesink")]) {
                eprintln!("skipped: no {name} here ({why})");
                continue;
            }
            for (format, colours) in [
                (VideoFormat::P01010le, "bt2100-pq"),
                (VideoFormat::I42010le, "bt2100-pq"),
                (VideoFormat::P01010le, "bt2100-hlg"),
                (VideoFormat::Rgba, "1:1:14:7"),
            ] {
                let caps: gst::Caps = format!(
                    "video/x-raw,format={format},width={},height={SIDE},framerate=1/1,\
                     colorimetry={colours}",
                    COLOURS.len() * SIDE,
                )
                .parse()
                .unwrap();
                let tone = Tone::of(&caps).unwrap();
                let (picture, values) = film(format);
                for (shown, value) in shown(api, &caps, picture).iter().zip(values) {
                    let own = tone.show(value).map(|part| part * 255.0);
                    let apart = shown.iter().zip(own).map(|(a, b)| (a - b).abs());
                    let apart = apart.fold(0.0, f32::max);
                    assert!(
                        apart < 1.0,
                        "{name}, {format}, {colours}: {value:?} is {shown:?} and not {own:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn leaves_usual_films_alone_and_offers_textures_only() {
        gst::init().unwrap();
        let film = make("videotestsrc");
        film.set_property("num-buffers", 3);
        let (upload, filter) = (make("glupload"), ToneFilter::new());
        offer_textures(&upload);
        let sink = make("fakesink");
        let any = GLAPI::OPENGL3 | GLAPI::GLES2 | GLAPI::OPENGL;
        let chain = [&film, &upload, filter.upcast_ref(), &sink];
        let _running = match run(any, &chain) {
            Ok(running) => running,
            Err(why) => return eprintln!("skipped: no OpenGL here ({why})"),
        };
        assert!(filter.is_passthrough());

        let pad = upload.static_pad("sink").unwrap();
        let mut query = gst::query::Allocation::new(pad.current_caps().as_ref(), true);
        assert!(pad.query(&mut query));
        let pools: Vec<_> = query.allocation_pools().collect();
        assert!(!pools.is_empty());
        for (pool, ..) in &pools {
            assert!(pool.as_ref().unwrap().is::<gst_gl::GLBufferPool>(), "{pool:?}");
        }
    }
}
