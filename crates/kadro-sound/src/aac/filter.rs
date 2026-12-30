//! From the spectra of AAC to samples: the transform (ISO/IEC 14496-3, 4.6.11), its
//! windows, and what of a frame is heard together with the next one.

use std::{
    array::from_fn,
    f64::consts::PI,
    sync::{Arc, LazyLock},
};

use oxideav_aac::ics_info::{WindowSequence, WindowShape};

/// The lines a frame has, and its samples.
pub const LINES: usize = 1024;

/// A frame may have eight short windows in a row instead of a long one, for what is
/// sudden. They lie in its middle, and have so many lines each.
const SHORT: usize = LINES / 8;
const BESIDE: usize = (LINES - SHORT) / 2;

/// What goes on from frame to frame in a channel.
pub struct Channel {
    tables: Arc<Tables>,
    /// What is still to come of the frame before, and the shape of its window.
    rest: Vec<f64>,
    shape: Option<WindowShape>,
}

impl Default for Channel {
    fn default() -> Channel {
        Channel { tables: TABLES.clone(), rest: vec![0.0; LINES], shape: None }
    }
}

impl Channel {
    /// The samples of the next frame, by its spectrum: one window's lines behind the
    /// other's.
    pub fn next(&mut self, spectrum: &[f64], sequence: WindowSequence, shape: WindowShape) -> Vec<f64> {
        // A window begins as the one before it ended.
        let before = self.shape.replace(shape).unwrap_or(shape);
        let tables = &*self.tables;
        let mut samples = std::mem::replace(&mut self.rest, vec![0.0; LINES]);
        if sequence == WindowSequence::EightShort {
            let mut both = [0.0; 2 * LINES];
            for (at, lines) in spectrum.as_chunks::<SHORT>().0.iter().enumerate() {
                let (begun, rest) = both[BESIDE + at * SHORT..][..2 * SHORT].split_at_mut(SHORT);
                let rise = tables.short.rise(if at == 0 { before } else { shape });
                tables.short.turn.apart(lines, rise, tables.short.rise(shape), begun, rest);
            }
            for (sample, more) in samples.iter_mut().zip(&both) {
                *sample += more;
            }
            self.rest.copy_from_slice(&both[LINES..]);
            return samples;
        }
        // Beside short windows a long one is as steep as they are.
        let half = |steep: bool, shape| {
            let halves = if steep { &tables.steep } else { &tables.long.rises };
            halves[place(shape)].as_slice()
        };
        let rise = half(sequence == WindowSequence::LongStop, before);
        let fall = half(sequence == WindowSequence::LongStart, shape);
        tables.long.turn.apart(spectrum, rise, fall, &mut samples, &mut self.rest);
        samples
    }
}

/// What never changes: it takes longer to make than a frame.
static TABLES: LazyLock<Arc<Tables>> = LazyLock::new(|| {
    let (long, short) = (Windows::new(LINES, 4.0), Windows::new(SHORT, 6.0));
    let steep = from_fn(|shape| {
        let mut rise = vec![0.0; BESIDE];
        rise.extend(&short.rises[shape]);
        rise.resize(LINES, 1.0);
        rise
    });
    Arc::new(Tables { long, short, steep })
});

struct Tables {
    long: Windows,
    short: Windows,
    /// The rising halves of long windows with short ones before them.
    steep: [Vec<f64>; 2],
}

fn place(shape: WindowShape) -> usize {
    match shape {
        WindowShape::Sine => 0,
        WindowShape::Kbd => 1,
    }
}

/// Windows with so many lines.
struct Windows {
    turn: Turn,
    /// Their rising halves. They fall as they rise.
    rises: [Vec<f64>; 2],
}

impl Windows {
    fn new(lines: usize, alpha: f64) -> Windows {
        let sine = (0..lines).map(|at| (PI / (2 * lines) as f64 * (at as f64 + 0.5)).sin()).collect();
        Windows { turn: Turn::new(lines), rises: [sine, kaiser(lines, alpha)] }
    }

    fn rise(&self, shape: WindowShape) -> &[f64] {
        &self.rises[place(shape)]
    }
}

/// The rising half of a window after Kaiser and Bessel.
fn kaiser(lines: usize, alpha: f64) -> Vec<f64> {
    // I0, by its series.
    let bessel = |of: f64| {
        let (mut term, mut sum) = (1.0, 1.0);
        for at in 1..256 {
            term *= (of / 2.0 / at as f64).powi(2);
            sum += term;
            if term < sum * 1e-18 {
                break;
            }
        }
        sum
    };
    let middle = lines as f64 / 2.0;
    let kernel = |at: usize| bessel(PI * alpha * (1.0 - (at as f64 / middle - 1.0).powi(2)).max(0.0).sqrt());
    let all: f64 = (0..=lines).map(kernel).sum();
    let sums = (0..lines).scan(0.0, |sum, at| {
        *sum += kernel(at);
        Some((*sum / all).sqrt())
    });
    sums.collect()
}

/// The transform for so many lines, by way of a Fourier transform of half as many
/// points.
struct Turn {
    /// Where each point goes before the first step, and what it is turned by.
    before: Vec<(usize, f64, f64)>,
    /// The turns of each step, the real parts and the others.
    steps: Vec<(Vec<f64>, Vec<f64>)>,
    after: Vec<(f64, f64)>,
}

/// The most points there are.
const POINTS: usize = LINES / 2;

impl Turn {
    fn new(lines: usize) -> Turn {
        let points = lines / 2;
        let bits = points.ilog2();
        let turned = |part: f64| (part * PI).sin_cos();
        let before = (0..points).map(|at| {
            let (sin, cos) = turned(-(at as f64) / lines as f64);
            (at.reverse_bits() >> (usize::BITS - bits), cos, sin)
        });
        // The first two steps need none.
        let steps = (2..bits).map(|step| {
            let half = 1 << step;
            (0..half).map(|at| turned(-(at as f64) / half as f64)).map(|(sin, cos)| (cos, sin)).unzip()
        });
        let after = (0..points).map(|at| {
            let (sin, cos) = turned(-(at as f64 + 0.25) / lines as f64);
            (cos / lines as f64, sin / lines as f64)
        });
        Turn { before: before.collect(), steps: steps.collect(), after: after.collect() }
    }

    /// Adds what is in some lines to `begun`, under the window's first half, and to
    /// `rest`, under its second.
    fn apart(&self, lines: &[f64], rise: &[f64], fall: &[f64], begun: &mut [f64], rest: &mut [f64]) {
        let count = lines.len();
        let half = count / 2;
        let (mut real, mut other) = ([0.0; POINTS], [0.0; POINTS]);
        let (real, other) = (&mut real[..half], &mut other[..half]);
        let pairs = lines.iter().step_by(2).zip(lines.iter().rev().step_by(2));
        for ((a, b), (to, cos, sin)) in pairs.zip(&self.before) {
            real[*to] = a * cos - b * sin;
            other[*to] = a * sin + b * cos;
        }
        self.step(real, other);
        let mut turned = [0.0; LINES];
        for (at, (cos, sin)) in self.after.iter().enumerate() {
            turned[2 * at] = real[at] * cos - other[at] * sin;
            turned[count - 1 - 2 * at] = -(real[at] * sin + other[at] * cos);
        }
        // Each half of the window has the same samples twice, forwards and backwards.
        let (behind, front) = turned[..count].split_at(half);
        for (at, value) in front.iter().enumerate() {
            begun[at] += value * rise[at];
            begun[count - 1 - at] -= value * rise[count - 1 - at];
        }
        for (at, value) in behind.iter().enumerate() {
            rest[half - 1 - at] -= value * fall[half + at];
            rest[half + at] -= value * fall[half - 1 - at];
        }
    }

    /// The Fourier transform, of points in the order `before` puts them.
    fn step(&self, real: &mut [f64], other: &mut [f64]) {
        for (real, other) in real.as_chunks_mut::<4>().0.iter_mut().zip(other.as_chunks_mut::<4>().0) {
            let ([a, b, c, d], [e, f, g, h]) = (*real, *other);
            let (sum, less, more, rest) = (a + b, a - b, c + d, c - d);
            let (sum2, less2, more2, rest2) = (e + f, e - f, g + h, g - h);
            *real = [sum + more, less + rest2, sum - more, less - rest2];
            *other = [sum2 + more2, less2 - rest, sum2 - more2, less2 + rest];
        }
        for (cos, sin) in &self.steps {
            let half = cos.len();
            for (real, other) in real.chunks_exact_mut(2 * half).zip(other.chunks_exact_mut(2 * half)) {
                let ((a, b), (e, f)) = (real.split_at_mut(half), other.split_at_mut(half));
                let turns = cos.iter().zip(sin);
                for ((((a, b), e), f), (cos, sin)) in a.iter_mut().zip(b).zip(e).zip(f).zip(turns) {
                    let (turned, turned2) = (*b * cos - *f * sin, *b * sin + *f * cos);
                    (*a, *b) = (*a + turned, *a - turned);
                    (*e, *f) = (*e + turned2, *e - turned2);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What a frame's lines stand for, as the standard has it.
    fn plain(lines: &[f64]) -> Vec<f64> {
        let all = 2 * lines.len();
        let step = 2.0 * PI / all as f64;
        let middle = (lines.len() + 1) as f64 / 2.0;
        let wave = |at: usize, line: usize| (step * (at as f64 + middle) * (line as f64 + 0.5)).cos();
        let sample = |at| lines.iter().enumerate().map(|(line, value)| value * wave(at, line)).sum::<f64>();
        (0..all).map(|at| sample(at) * 2.0 / all as f64).collect()
    }

    /// Lines without any order in them.
    fn lines(count: usize, seed: u32) -> Vec<f64> {
        let mut state = seed;
        let mut next = || {
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            f64::from(state as i32 >> 12)
        };
        (0..count).map(|_| next()).collect()
    }

    fn near(made: &[f64], wanted: &[f64]) {
        assert_eq!(made.len(), wanted.len());
        let most = made.iter().zip(wanted).map(|(a, b)| (a - b).abs()).fold(0.0, f64::max);
        assert!(most < 1e-6, "off by {most}");
    }

    #[test]
    fn turns_lines_into_samples() {
        for count in [LINES, SHORT] {
            let lines = lines(count, 7);
            let wanted = plain(&lines);
            let even = vec![1.0; count];
            let (mut begun, mut rest) = (vec![0.0; count], vec![0.0; count]);
            Turn::new(count).apart(&lines, &even, &even, &mut begun, &mut rest);
            near(&begun, &wanted[..count]);
            near(&rest, &wanted[count..]);
        }
    }

    #[test]
    fn windows_fit_together() {
        for windows in [&TABLES.long, &TABLES.short] {
            for rise in &windows.rises {
                let count = rise.len();
                assert!(rise.is_sorted() && rise[0] > 0.0);
                for at in 0..count {
                    let sum = rise[at].powi(2) + rise[count - 1 - at].powi(2);
                    assert!((sum - 1.0).abs() < 1e-12, "{at} of {count}: {sum}");
                }
            }
        }
        // How steep those after Kaiser and Bessel are, as other decoders have them.
        assert!((TABLES.long.rises[1][0] - 0.000_292_561_5).abs() < 1e-9);
        assert!((TABLES.short.rises[1][0] - 0.000_043_795_7).abs() < 1e-9);
    }

    #[test]
    fn every_kind_of_frame_is_as_the_standard_has_it() {
        use {WindowSequence::*, WindowShape::*};
        let frames = [
            (OnlyLong, Sine),
            (OnlyLong, Kbd),
            (LongStart, Kbd),
            (EightShort, Sine),
            (EightShort, Kbd),
            (LongStop, Sine),
            (OnlyLong, Sine),
        ];
        let mut channel = Channel::default();
        let mut wanted = vec![0.0; (frames.len() + 1) * LINES];
        let mut before = Sine;
        let mut made = Vec::new();
        for (at, (sequence, shape)) in frames.into_iter().enumerate() {
            let spectrum = lines(LINES, at as u32);
            made.extend(channel.next(&spectrum, sequence, shape));
            let rise = |count: usize, shape| match count {
                LINES => &TABLES.long.rises[place(shape)],
                _ => &TABLES.short.rises[place(shape)],
            };
            // A window's halves: where each begins to rise, and has fallen.
            let mut add =
                |lines: &[f64], from: usize, left: (usize, WindowShape), right: (usize, WindowShape)| {
                    let count = lines.len();
                    let value = |edge: (usize, WindowShape), at: usize| {
                        let beside = (count - edge.0) / 2;
                        match at.checked_sub(beside) {
                            None => 0.0,
                            Some(at) => rise(edge.0, edge.1).get(at).copied().unwrap_or(1.0),
                        }
                    };
                    for (n, sample) in plain(lines).into_iter().enumerate() {
                        let window = if n < count { value(left, n) } else { value(right, 2 * count - 1 - n) };
                        wanted[at * LINES + from + n] += sample * window;
                    }
                };
            match sequence {
                EightShort => {
                    for (window, lines) in spectrum.chunks(SHORT).enumerate() {
                        let left = if window == 0 { before } else { shape };
                        add(lines, BESIDE + window * SHORT, (SHORT, left), (SHORT, shape));
                    }
                }
                _ => {
                    let edge = |steep| if steep { SHORT } else { LINES };
                    add(
                        &spectrum,
                        0,
                        (edge(sequence == LongStop), before),
                        (edge(sequence == LongStart), shape),
                    );
                }
            }
            before = shape;
        }
        near(&made, &wanted[..made.len()]);
    }
}
