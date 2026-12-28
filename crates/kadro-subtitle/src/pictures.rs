//! The subtitles of Blu-ray discs, which are pictures. The disc calls them
//! presentation graphics: one or two small pictures lie on a canvas as large
//! as the disc's films, with a byte for each pixel, and a palette says what
//! the bytes look like.
//!
//! What is on the canvas comes as a set of segments. It stays until the next
//! set, and one that names no picture clears the canvas. A set may count on
//! what came with those before it, back to one that starts anew.

use std::{collections::HashMap, sync::Arc};

use miniz_oxide::deflate::compress_to_vec_zlib;

use crate::inside::number;

const PALETTE: usize = 0x14;
const OBJECT: usize = 0x15;
const COMPOSITION: usize = 0x16;

/// No canvas has more pixels.
const LARGEST: usize = 4096 * 2304;
/// What is left out of a picture. Every palette has nothing there.
const NOTHING: u8 = 0xff;

/// Something said, as a picture.
#[derive(Clone, Debug, PartialEq)]
pub struct Picture {
    /// Its place on the canvas, in pixels.
    pub x: usize,
    pub y: usize,
    pub width: usize,
    pub height: usize,
    /// How large the canvas is. The film is in its middle, as large as it can
    /// be there.
    pub canvas: (usize, usize),
    /// A PNG.
    pub data: Arc<[u8]>,
}

/// Red, green, blue, and how much each covers what is below, for every byte.
type Palette = [[u8; 4]; 256];

/// A picture as the disc has it.
struct Object {
    width: usize,
    height: usize,
    /// Its pixels, packed.
    runs: Vec<u8>,
}

/// An object in its place.
struct Placed {
    object: usize,
    x: usize,
    y: usize,
    /// Only this part of it is to be seen: from where on, and how large.
    part: Option<[usize; 4]>,
}

/// What a set puts on the canvas.
pub(crate) struct Composition {
    canvas: (usize, usize),
    palette: usize,
    placed: Vec<Placed>,
}

/// What the sets that follow may count on.
#[derive(Default)]
pub(crate) struct Disc {
    palettes: HashMap<usize, Palette>,
    objects: HashMap<usize, Object>,
}

impl Disc {
    /// Takes in a set. `None` when it is damaged.
    pub fn take(&mut self, mut set: &[u8]) -> Option<Composition> {
        let mut composition = None;
        while !set.is_empty() {
            let kind = number(&mut set, 1)?;
            let len = number(&mut set, 2)?;
            let (segment, rest) = set.split_at_checked(len)?;
            set = rest;
            match kind {
                COMPOSITION => composition = Some(self.compose(segment)?),
                PALETTE => {
                    let Composition { canvas, .. } = composition.as_ref()?;
                    self.color(segment, canvas.1 > 576)?;
                }
                OBJECT => self.gather(segment)?,
                _ => {}
            }
        }
        composition
    }

    /// The pictures of a set that was just taken in. `None` when it counts on
    /// something that never came.
    pub fn paint(&self, composition: &Composition) -> Option<Vec<Picture>> {
        let Composition {
            canvas,
            palette,
            placed,
        } = composition;
        let painted = placed.iter().map(|placed| {
            let object = self.objects.get(&placed.object)?;
            let fits = object.width <= canvas.0 && object.height <= canvas.1;
            if !fits || canvas.0 * canvas.1 > LARGEST {
                return None;
            }
            let [left, top, width, height] =
                placed.part.unwrap_or([0, 0, object.width, object.height]);
            let left = left.min(object.width);
            let top = top.min(object.height);
            let width = width.min(object.width - left);
            let height = height.min(object.height - top);
            if width == 0 || height == 0 {
                return None;
            }
            let pixels = object.pixels();
            let lines = pixels.chunks_exact(object.width).skip(top).take(height);
            let lines = lines.map(|line| &line[left..left + width]);
            Some(Picture {
                x: placed.x,
                y: placed.y,
                width,
                height,
                canvas: *canvas,
                data: png(width, height, self.palettes.get(palette)?, lines).into(),
            })
        });
        painted.collect()
    }

    fn compose(&mut self, mut data: &[u8]) -> Option<Composition> {
        let mut next = |len| number(&mut data, len);
        let canvas = (next(2)?, next(2)?);
        // How many a second there are, and which one this is.
        next(3)?;
        if next(1)? & 0xc0 != 0 {
            *self = Disc::default();
        }
        // Whether it changes nothing but the palette.
        next(1)?;
        let palette = next(1)?;
        let mut placed = Vec::new();
        for _ in 0..next(1)? {
            let object = next(2)?;
            // The window it is in, which is there to spare the disc's player
            // work.
            next(1)?;
            let is_cut = next(1)? & 0x80 != 0;
            let (x, y) = (next(2)?, next(2)?);
            let part = match is_cut {
                true => Some([next(2)?, next(2)?, next(2)?, next(2)?]),
                false => None,
            };
            placed.push(Placed { object, x, y, part });
        }
        Some(Composition {
            canvas,
            palette,
            placed,
        })
    }

    fn color(&mut self, mut data: &[u8], fine: bool) -> Option<()> {
        let id = number(&mut data, 1)?;
        // The palette's version.
        number(&mut data, 1)?;
        let palette = self.palettes.entry(id).or_insert([[0; 4]; 256]);
        for [index, light, red, blue, cover] in data.as_chunks().0 {
            palette[usize::from(*index)] = color(*light, *red, *blue, *cover, fine);
        }
        Some(())
    }

    fn gather(&mut self, mut data: &[u8]) -> Option<()> {
        let id = number(&mut data, 2)?;
        // The object's version.
        number(&mut data, 1)?;
        if number(&mut data, 1)? & 0x80 == 0 {
            // More of a large one, which does not fit into one segment.
            self.objects.get_mut(&id)?.runs.extend_from_slice(data);
            return Some(());
        }
        // How long it is altogether.
        number(&mut data, 3)?;
        let (width, height) = (number(&mut data, 2)?, number(&mut data, 2)?);
        let runs = data.to_vec();
        let object = Object {
            width,
            height,
            runs,
        };
        self.objects.insert(id, object);
        Some(())
    }
}

impl Object {
    /// Its pixels, line by line. It has some.
    fn pixels(&self) -> Vec<u8> {
        let mut pixels = vec![NOTHING; self.width * self.height];
        let mut lines = pixels.chunks_exact_mut(self.width);
        let mut line = lines.next().unwrap_or_default();
        let mut runs = self.runs.iter().copied();
        while let Some(first) = runs.next() {
            let (color, count) = match first {
                0 => {
                    let mut next = || runs.next().unwrap_or(0);
                    let flags = next();
                    if flags == 0 {
                        let Some(next) = lines.next() else { break };
                        line = next;
                        continue;
                    }
                    let mut count = usize::from(flags & 0x3f);
                    if flags & 0x40 != 0 {
                        count = count << 8 | usize::from(next());
                    }
                    (if flags & 0x80 != 0 { next() } else { 0 }, count)
                }
                color => (color, 1),
            };
            let (run, rest) = line.split_at_mut(count.min(line.len()));
            run.fill(color);
            line = rest;
        }
        pixels
    }
}

/// A colour of the disc's: how light it is, how far from gray towards red and
/// blue, and how much it covers. `fine` pictures have another formula than
/// those of television.
fn color(light: u8, red: u8, blue: u8, cover: u8, fine: bool) -> [u8; 4] {
    let light = 1.164 * (f32::from(light) - 16.0);
    let (red, blue) = (f32::from(red) - 128.0, f32::from(blue) - 128.0);
    let (r, gr, gb, b) = match fine {
        true => (1.793, 0.533, 0.213, 2.112),
        false => (1.596, 0.813, 0.392, 2.017),
    };
    let byte = |value: f32| value.round().clamp(0.0, 255.0) as u8;
    [
        byte(light + r * red),
        byte(light - gr * red - gb * blue),
        byte(light + b * blue),
        cover,
    ]
}

/// The pixels of `lines` as a PNG, which can have a palette too.
fn png<'a>(
    width: usize,
    height: usize,
    palette: &Palette,
    lines: impl Iterator<Item = &'a [u8]>,
) -> Vec<u8> {
    let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut chunk = |kind: &[u8; 4], data: &[u8]| {
        png.extend((data.len() as u32).to_be_bytes());
        let from = png.len();
        png.extend(kind);
        png.extend(data);
        png.extend(checksum(&png[from..]).to_be_bytes());
    };
    let size = [width as u32, height as u32].map(u32::to_be_bytes).concat();
    // Eight bits, by a palette.
    chunk(b"IHDR", &[&size[..], &[8, 3, 0, 0, 0]].concat());
    let colors: Vec<u8> = palette.iter().flat_map(|color| &color[..3]).copied().collect();
    chunk(b"PLTE", &colors);
    chunk(b"tRNS", &palette.map(|color| color[3]));
    let mut pixels = Vec::with_capacity((width + 1) * height);
    for line in lines {
        // As it is, not as what differs from its neighbours.
        pixels.push(0);
        pixels.extend_from_slice(line);
    }
    chunk(b"IDAT", &compress_to_vec_zlib(&pixels, 1));
    chunk(b"IEND", &[]);
    png
}

/// The CRC-32 of a chunk.
fn checksum(data: &[u8]) -> u32 {
    let sum = data.iter().fold(!0, |sum, byte| {
        (0..8).fold(sum ^ u32::from(*byte), |sum, _| match sum & 1 {
            1 => sum >> 1 ^ 0xedb8_8320,
            _ => sum >> 1,
        })
    });
    !sum
}

#[cfg(test)]
mod tests {
    use miniz_oxide::inflate::decompress_to_vec_zlib;

    use super::*;

    #[test]
    fn unpacks_runs() {
        let object = |width, height, runs: &[u8]| {
            let runs = runs.to_vec();
            Object { width, height, runs }.pixels()
        };
        // One, none, more of a colour, the end of a line.
        assert_eq!(object(6, 2, &[7, 0, 2, 0, 0x83, 9, 0, 0, 5]), *b"\x07\0\0\x09\x09\x09\x05\xff\xff\xff\xff\xff");
        // Long ones, of nothing and of a colour.
        let long = object(700, 1, &[0, 0x41, 0x2c, 0, 0xc1, 0x2c, 3]);
        assert_eq!(long.iter().position(|pixel| *pixel == 3), Some(300));
        assert_eq!(long.iter().position(|pixel| *pixel == NOTHING), Some(600));
        // More than there is room for.
        assert_eq!(object(2, 1, &[0, 0x85, 4, 1, 0, 0, 6, 6]), [4, 4]);
    }

    #[test]
    fn knows_the_colours_of_television() {
        for fine in [true, false] {
            assert_eq!(color(16, 128, 128, 9, fine), [0, 0, 0, 9]);
            assert_eq!(color(235, 128, 128, 255, fine), [255, 255, 255, 255]);
        }
        // Yellow, in both.
        assert_eq!(color(219, 138, 16, 255, true), [254, 255, 0, 255]);
        assert_eq!(color(210, 146, 16, 255, false), [255, 255, 0, 255]);
    }

    #[test]
    fn writes_a_png() {
        let mut palette = [[0; 4]; 256];
        palette[1] = [10, 20, 30, 40];
        let lines = [&[1, 0, 1][..], &[0, 1, 0]];
        let png = png(3, 2, &palette, lines.into_iter());
        let mut rest = png.strip_prefix(b"\x89PNG\r\n\x1a\n").unwrap();
        let mut chunks = Vec::new();
        while !rest.is_empty() {
            let len = number(&mut rest, 4).unwrap();
            let (chunk, more) = rest.split_at(len + 4);
            rest = more;
            assert_eq!(number(&mut rest, 4).unwrap(), checksum(chunk) as usize);
            chunks.push(chunk.split_at(4));
        }
        let kinds: Vec<_> = chunks.iter().map(|(kind, _)| *kind).collect();
        assert_eq!(kinds, [b"IHDR", b"PLTE", b"tRNS", b"IDAT", b"IEND"]);
        assert_eq!(checksum(b"IEND"), 0xae42_6082);
        assert_eq!(chunks[0].1, [0, 0, 0, 3, 0, 0, 0, 2, 8, 3, 0, 0, 0]);
        assert_eq!((&chunks[1].1[3..6], chunks[2].1[1]), (&[10, 20, 30][..], 40));
        let pixels = decompress_to_vec_zlib(chunks[3].1).unwrap();
        assert_eq!(pixels, [0, 1, 0, 1, 0, 0, 1, 0]);
    }
}
