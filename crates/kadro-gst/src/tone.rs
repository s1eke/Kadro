//! HDR films on usual screens.
//!
//! The values of an HDR picture stand for light, up to 10,000 cd/m² ("PQ") or
//! up to as much as the screen has ("HLG"), and its colours reach further than
//! a usual screen's. GStreamer hands them on as they are, and GTK shows them
//! as if they were made for it: grey and washed out. Here they become what a
//! usual screen shows, the way ITU-R BT.2390 brings a film's light down to a
//! screen's: what is darker than about half of white stays as it is, and
//! everything above shares what is left.
//!
//! The same is done twice: by the graphics card for films ([`filter`]), and
//! here by the processor for stills.

pub(crate) mod filter;

use gst_video::{
    VideoColorimetry, VideoContentLightLevel, VideoMasteringDisplayInfo, VideoTransferFunction,
};

/// The white of a page, in cd/m² (ITU-R BT.2408).
const WHITE: f32 = 203.0;
/// What 1 stands for where light is a number, in cd/m².
const FULL: f32 = 10_000.0;
/// The brightest light of a film that does not tell, and of HLG's screen.
const USUAL: f32 = 1_000.0;
/// What screens make of a value, about.
const GAMMA: f32 = 2.2;
/// The parts of red, green and blue in the light of an HDR picture.
const LUMA: [f32; 3] = [0.2627, 0.6780, 0.0593];

/// How an HDR picture becomes one for usual screens.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Tone {
    /// Its values are HLG's, not PQ's.
    pub hlg: bool,
    /// The brightest light in the film, as a PQ value.
    pub peak: f32,
    /// White, as a part of `peak`.
    pub white: f32,
    /// Up to here, as a part of `peak`, all stays as it is.
    pub knee: f32,
}

impl Tone {
    /// What a picture with these caps needs: `None` when it is made for usual
    /// screens.
    pub fn of(caps: &gst::CapsRef) -> Option<Self> {
        let picture = caps.structure(0)?;
        let colours: VideoColorimetry = picture.get::<&str>("colorimetry").ok()?.parse().ok()?;
        match colours.transfer() {
            VideoTransferFunction::Smpte2084 => Some(Tone::new(false, brightest(caps))),
            VideoTransferFunction::AribStdB67 => Some(Tone::new(true, USUAL)),
            _ => None,
        }
    }

    fn new(hlg: bool, nits: f32) -> Self {
        let peak = pq(nits.clamp(WHITE, FULL) / FULL);
        let white = pq(WHITE / FULL) / peak;
        Tone {
            hlg,
            peak,
            white,
            knee: (1.5 * white - 0.5).min(1.0),
        }
    }

    /// The colour a usual screen is to be given for one of the film's.
    fn show(&self, [r, g, b]: [f32; 3]) -> [f32; 3] {
        let mut light = if self.hlg {
            let scene = [r, g, b].map(hlg_scene);
            let bright = dot(scene, LUMA).max(1e-6);
            scene.map(|part| part * bright.powf(0.2) * (USUAL / FULL))
        } else {
            [r, g, b].map(pq_light)
        };
        let most = light.into_iter().fold(1e-7, f32::max);
        let value = (pq(most) / self.peak).min(1.0);
        if value > self.knee {
            let least = pq_light(self.bend(value) * self.peak) / most;
            light = light.map(|part| part * least);
        }
        let [r, g, b] = light.map(|part| part * (FULL / WHITE));
        let shown = [
            1.6605 * r - 0.5876 * g - 0.0728 * b,
            -0.1246 * r + 1.1329 * g - 0.0083 * b,
            -0.0182 * r - 0.1006 * g + 1.1187 * b,
        ];
        // A colour the screen does not have loses some of its strength.
        let grey = dot(shown, [0.2126, 0.7152, 0.0722]);
        let least = shown.into_iter().fold(0.0, f32::min);
        let kept = if least < 0.0 { grey / (grey - least) } else { 1.0 };
        shown.map(|part| (grey + (part - grey) * kept).clamp(0.0, 1.0).powf(1.0 / GAMMA))
    }

    /// The curve above the knee: from there to white, for what goes from
    /// there to 1.
    fn bend(&self, value: f32) -> f32 {
        let t = (value - self.knee) / (1.0 - self.knee);
        let (t2, t3) = (t * t, t * t * t);
        (2.0 * t3 - 3.0 * t2 + 1.0) * self.knee
            + (t3 - 2.0 * t2 + t) * (1.0 - self.knee)
            + (3.0 * t2 - 2.0 * t3) * self.white
    }

    /// Makes a picture of `RGBA64_LE` one for usual screens, where it lies.
    pub fn convert(&self, pixels: &mut [u8]) {
        const PIXEL: usize = 8;
        // A frame of a 4K film would take one processor two seconds.
        let hands = std::thread::available_parallelism().map_or(1, usize::from);
        let part = (pixels.len() / PIXEL).div_ceil(hands).max(16_384) * PIXEL;
        std::thread::scope(|scope| {
            for part in pixels.chunks_mut(part) {
                scope.spawn(move || {
                    for pixel in part.as_chunks_mut::<PIXEL>().0 {
                        self.convert_one(pixel);
                    }
                });
            }
        });
    }

    fn convert_one(&self, pixel: &mut [u8; 8]) {
        let colour = [0, 2, 4]
            .map(|at| f32::from(u16::from_le_bytes([pixel[at], pixel[at + 1]])) / 65535.0);
        for (to, value) in pixel.as_chunks_mut().0.iter_mut().zip(self.show(colour)) {
            *to = ((value * 65535.0).round() as u16).to_le_bytes();
        }
    }
}

/// The brightest light in a film, in cd/m², as far as it tells.
fn brightest(caps: &gst::CapsRef) -> f32 {
    let measured = VideoContentLightLevel::from_caps(caps)
        .map_or(0.0, |level| f32::from(level.max_content_light_level()));
    let mastered = VideoMasteringDisplayInfo::from_caps(caps)
        .map_or(0.0, |screen| screen.max_display_mastering_luminance() as f32 / 10_000.0);
    // Either may be missing, or 0, which says the same.
    match (measured > 0.0, mastered > 0.0) {
        (true, true) => measured.min(mastered),
        (true, false) => measured,
        (false, true) => mastered,
        (false, false) => USUAL,
    }
}

fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

const PQ: [f32; 5] = [0.159_301_76, 78.843_75, 0.835_937_5, 18.851_563, 18.687_5];

/// SMPTE ST 2084: the value for a light.
fn pq(light: f32) -> f32 {
    let [m1, m2, c1, c2, c3] = PQ;
    let part = light.max(0.0).powf(m1);
    ((c1 + c2 * part) / (1.0 + c3 * part)).powf(m2)
}

/// SMPTE ST 2084: the light a value stands for.
fn pq_light(value: f32) -> f32 {
    let [m1, m2, c1, c2, c3] = PQ;
    let part = value.clamp(0.0, 1.0).powf(1.0 / m2);
    ((part - c1).max(0.0) / (c2 - c3 * part)).powf(1.0 / m1)
}

/// ARIB STD-B67: what the camera saw for a value.
fn hlg_scene(value: f32) -> f32 {
    let value = value.clamp(0.0, 1.0);
    if value <= 0.5 {
        value * value / 3.0
    } else {
        (((value - 0.559_910_7) / 0.178_832_77).exp() + 0.284_668_92) / 12.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn caps(more: &str) -> gst::Caps {
        gst::init().unwrap();
        format!("video/x-raw, colorimetry=bt2100-pq{more}").parse().unwrap()
    }

    fn near(a: f32, b: f32, by: f32) {
        assert!((a - b).abs() <= by, "{a} is not {b}");
    }

    #[test]
    fn knows_hdr_by_its_caps() {
        gst::init().unwrap();
        let tone = |colorimetry: &str| {
            Tone::of(&format!("video/x-raw, colorimetry={colorimetry}").parse::<gst::Caps>().unwrap())
        };
        assert_eq!(tone("bt709"), None);
        assert_eq!(tone("bt2020-10"), None, "wide colours alone");
        assert!(tone("bt2100-hlg").unwrap().hlg);
        assert!(!tone("bt2100-pq").unwrap().hlg);
        assert_eq!(Tone::of(&"video/x-raw".parse::<gst::Caps>().unwrap()), None);
    }

    #[test]
    fn asks_the_film_how_bright_it_gets() {
        let screen = "35400:14600:8500:39850:6550:2300:15635:16450";
        assert_eq!(brightest(&caps("")), 1000.0);
        assert_eq!(brightest(&caps(", content-light-level=(string)\"650:120\"")), 650.0);
        let mastered = |nits: u32| {
            format!(", mastering-display-info=(string)\"{screen}:{}:50\"", nits * 10_000)
        };
        assert_eq!(brightest(&caps(&mastered(4000))), 4000.0);
        let both = format!("{}, content-light-level=(string)\"0:0\"", mastered(4000));
        assert_eq!(brightest(&caps(&both)), 4000.0, "0 is no answer");
        let both = format!("{}, content-light-level=(string)\"900:0\"", mastered(4000));
        assert_eq!(brightest(&caps(&both)), 900.0);
    }

    #[test]
    fn values_and_light_belong_together() {
        // The table in ITU-R BT.2408: 203 cd/m² are 58 % of PQ and 75 % of HLG.
        near(pq(WHITE / FULL), 0.5807, 0.0005);
        near(pq(0.1), 0.7518, 0.0005);
        for value in [0.0, 0.1, 0.5, 0.9, 1.0] {
            near(pq(pq_light(value)), value, 0.001);
        }
        let grey = hlg_scene(0.75);
        near(grey * grey.powf(0.2) * USUAL, WHITE, 1.0);
    }

    #[test]
    fn leaves_the_dark_alone_and_keeps_all_of_the_light() {
        let film = Tone::new(false, 1000.0);
        let grey = |nits: f32| {
            let [r, g, b] = film.show([pq(nits / FULL); 3]);
            near(r, g, 0.002);
            near(g, b, 0.002);
            g
        };
        near(grey(0.0), 0.0, 0.001);
        // As bright as an SDR film has it.
        near(grey(20.0), (20.0 / WHITE).powf(1.0 / GAMMA), 0.002);
        near(grey(60.0), (60.0 / WHITE).powf(1.0 / GAMMA), 0.002);
        // The brightest is white, and what comes before it can be told apart.
        near(grey(1000.0), 1.0, 0.002);
        let mut last = 0.0;
        for step in 1..=14 {
            let now = grey(step as f32 * 50.0);
            assert!(now > last && now < 1.0, "{step}: {now}");
            last = now;
        }
    }

    #[test]
    fn keeps_a_film_that_is_no_brighter_than_a_page() {
        let film = Tone::new(false, 100.0);
        for nits in [5.0, 50.0, 150.0, 203.0] {
            let [_, shown, _] = film.show([pq(nits / FULL); 3]);
            near(shown, (nits / WHITE).powf(1.0 / GAMMA), 0.002);
        }
    }

    #[test]
    fn keeps_the_hue_of_colours_a_screen_lacks() {
        let film = Tone::new(false, 1000.0);
        // The green of BT.2020 at 100 cd/m²: no blue and no red may appear
        // beyond what makes it paler, and it must stay green.
        let [r, g, b] = film.show([0.0, pq(100.0 / FULL), 0.0]);
        assert!(g > 0.6 && g > r + 0.3 && g > b + 0.3, "{r} {g} {b}");
        assert!([r, g, b].iter().all(|part| (0.0..=1.0).contains(part)));
    }

    #[test]
    fn converts_pixels_where_they_lie() {
        let film = Tone::new(false, 1000.0);
        let [low, high] = ((pq(0.1) * 65535.0) as u16).to_le_bytes();
        // More of them than one thread takes.
        let mut picture = [[low, high, low, high, low, high, 7, 7], [0, 0, 0, 0, 0, 0, 7, 7]]
            .concat()
            .repeat(20_000);
        film.convert(&mut picture);
        for pixels in picture.as_chunks::<16>().0 {
            assert!(pixels[1] >= 0xFE && pixels[3] >= 0xFE && pixels[5] >= 0xFE);
            assert_eq!(pixels[8..14], [0; 6]);
            assert_eq!([pixels[6], pixels[7], pixels[14], pixels[15]], [7; 4], "no colour");
        }
    }
}
