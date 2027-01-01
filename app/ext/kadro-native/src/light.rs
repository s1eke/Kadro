//! The light a picture throws on the page around it: one colour each for its
//! left, its middle and its right.

use zune_jpeg::{
    JpegDecoder, JpegScale,
    errors::DecodeErrors,
    zune_core::{bytestream::ZCursor, options::DecoderOptions},
};

/// A picture is shrunk to this before it is looked at, whatever its shape.
const WIDTH: usize = 48;
const HEIGHT: usize = 27;
const THIRD: usize = WIDTH / 3;

/// Red, green and blue, 0 to 1.
type Colour = [f32; 3];

/// The colours of the left, the middle and the right third of a JPEG, as
/// `#rrggbb`. `None` for what is no JPEG.
pub fn of(jpeg: &[u8]) -> Option<Vec<String>> {
    let pixels = match eighth(jpeg) {
        Ok((pixels, size)) => shrunk(&pixels, size),
        Err(error) => {
            log::debug!("a picture gives no light: {error:?}");
            return None;
        }
    };
    let third = |at: usize| pixels.iter().flat_map(move |row| &row[at * THIRD..(at + 1) * THIRD]);
    Some((0..3).map(|at| hex(mean(third(at)))).collect())
}

/// A picture at an eighth of its size, and that size: the means of 8 × 8 pixels each
/// are what a JPEG is made of, so that the rest need not be worked out.
fn eighth(jpeg: &[u8]) -> Result<(Vec<u8>, (usize, usize)), DecodeErrors> {
    let options = DecoderOptions::default().jpeg_set_scale(JpegScale::Eighth);
    let mut decoder = JpegDecoder::new_with_options(ZCursor::new(jpeg), options);
    let pixels = decoder.decode()?;
    let size = decoder.output_dimensions().ok_or(DecodeErrors::FormatStatic("no size"))?;
    Ok((pixels, size))
}

/// Shrinks rows of red, green and blue to `HEIGHT` rows of `WIDTH`: each pixel is the
/// mean of those it covers, and of parts of them.
fn shrunk(pixels: &[u8], (width, height): (usize, usize)) -> [[Colour; WIDTH]; HEIGHT] {
    let (across, down) = (covered::<WIDTH>(width), covered::<HEIGHT>(height));
    std::array::from_fn(|y| {
        std::array::from_fn(|x| {
            let mut mean = Colour::default();
            for &(row, high) in &down[y] {
                for &(column, wide) in &across[x] {
                    let pixel = &pixels[(row * width + column) * 3..][..3];
                    for (sum, value) in mean.iter_mut().zip(pixel) {
                        *sum += high * wide * f32::from(*value) / 255.0;
                    }
                }
            }
            mean
        })
    })
}

/// Which of `from` pixels in a row each of `TO` covers, and what part of it each of
/// them is.
fn covered<const TO: usize>(from: usize) -> [Vec<(usize, f32)>; TO] {
    let step = from as f32 / TO as f32;
    std::array::from_fn(|at| {
        let (start, end) = (at as f32 * step, (at + 1) as f32 * step);
        let pixels = start as usize..from.min(end.ceil() as usize);
        pixels.map(|n| (n, (end.min(n as f32 + 1.0) - start.max(n as f32)) / step)).collect()
    })
}

/// The mean of colours in which the strong and the light ones count for more: they
/// are what a picture is remembered by.
fn mean<'a>(pixels: impl Iterator<Item = &'a Colour>) -> Colour {
    let (mut sum, mut all) = (Colour::default(), 0.0);
    for pixel in pixels {
        let [red, green, blue] = *pixel;
        let chroma = red.max(green).max(blue) - red.min(green).min(blue);
        let weight = (0.04 + chroma) * (0.05 + (red + green + blue) / 3.0);
        sum.iter_mut().zip(pixel).for_each(|(sum, value)| *sum += weight * value);
        all += weight;
    }
    sum.map(|sum| sum / all)
}

fn hex(colour: Colour) -> String {
    let [red, green, blue] = colour.map(|value| (value * 255.0).round() as u8);
    format!("#{red:02x}{green:02x}{blue:02x}")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 48 by 32 pixels: grey above orange on the left, black in the middle, blue on
    /// the right.
    const THIRDS: &[u8] = include_bytes!("light/thirds.jpg");

    /// Red, green and blue as they are in `#rrggbb`. Decoders may be off by a step.
    fn is_near(hex: &str, colour: [u8; 3]) -> bool {
        let value = |at: usize| u8::from_str_radix(&hex[1 + 2 * at..][..2], 16).unwrap();
        hex.len() == 7 && (0..3).all(|at| value(at).abs_diff(colour[at]) <= 3)
    }

    #[test]
    fn tells_the_colour_of_each_third() {
        let light = of(THIRDS).unwrap();
        let [left, middle, right] = &light[..] else { panic!("{light:?}") };
        // Half of it is grey, which is no light to speak of.
        assert!(is_near(left, [250, 127, 5]), "{left}");
        assert!(is_near(middle, [0, 0, 0]), "{middle}");
        assert!(is_near(right, [32, 64, 192]), "{right}");
    }

    #[test]
    fn what_is_no_picture_gives_no_light() {
        for broken in [&b""[..], b"RIFF", &[0; 4096], &THIRDS[..20]] {
            assert_eq!(of(broken), None, "{} bytes", broken.len());
        }
    }

    #[test]
    fn every_pixel_counts_as_much_as_the_others() {
        for from in [1, 5, 12, 27, 48, 80, 160, 1001] {
            let mut counted = vec![0.0; from];
            for shares in covered::<WIDTH>(from) {
                shares.iter().for_each(|(pixel, share)| counted[*pixel] += share);
                let whole: f32 = shares.iter().map(|(_, share)| share).sum();
                assert!((whole - 1.0).abs() < 1e-3, "{from}: {whole}");
            }
            let each = WIDTH as f32 / from as f32;
            assert!(counted.iter().all(|count| (count - each).abs() < 1e-2), "{from}: {counted:?}");
        }
    }
}
