//! The subtitles inside a film.
//!
//! Their texts lie between the pictures and the sounds of the same moment.
//! Nobody reads a film from end to end for them: a [`Reading`] takes them out
//! around the moment that plays, at the places the file lists, or by going from
//! block to block where it lists none.
//!
//! Of a film from the network it looks only at what is here. The player needs
//! that stretch as well, so nothing is ever fetched for subtitles, and they are
//! there when their moment comes.

use std::{collections::BTreeMap, io, path::Path, sync::Arc};

use super::{
    Contents, Point, Source, at_once,
    mkv::blocks::{Blocks, Walk},
    tracks::Kind,
};
use crate::{Role, Session};

/// How long before the moment that plays a text may have begun, where the file
/// does not say how long it is shown, in seconds.
const BEFORE: f64 = 10.0;
/// How far ahead of that moment they are read.
const AHEAD: f64 = 30.0;
/// How much of what was read is kept, before and after that moment.
const KEPT: f64 = 600.0;
/// No text is longer, and hardly a picture of one.
pub(super) const LONGEST: u64 = 4 * 1024 * 1024;
/// How many sets of pictures one may count on: a sign that fades away.
const MOST_BEFORE: usize = 64;

/// A track to be read.
#[derive(Clone, Debug, PartialEq)]
pub struct Subtitle {
    /// The file's number for it.
    pub number: u32,
    pub coding: Coding,
    /// What goes for all of its texts: the styles of an ASS script.
    pub setup: Arc<[u8]>,
    /// It has only what everybody needs to read, whatever they understand:
    /// signs, or a language nobody in the film speaks usually.
    pub forced: bool,
    /// Where its texts are, in their order, when the file says so of each.
    pub(super) listed: Arc<[Listed]>,
    /// How to find them when it does not.
    pub(super) blocks: Option<Blocks>,
}

impl Subtitle {
    /// One without any texts.
    pub fn new(number: u32, coding: Coding) -> Self {
        Subtitle {
            number,
            coding,
            setup: [].into(),
            forced: false,
            listed: [].into(),
            blocks: None,
        }
    }
}

/// How the texts of a track are written.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Coding {
    /// Text with the tags of SRT.
    Srt,
    /// The fields of a line of an ASS or SSA script.
    Ass,
    WebVtt,
    /// WebVTT as WebM has it: a cue's name and its settings in lines before it.
    WebmVtt,
    /// WebVTT as MP4 has it, in boxes.
    Mp4Vtt,
    /// The timed text of MP4 and QuickTime.
    Timed,
    /// The pictures of Blu-ray discs.
    Pgs,
    /// Nothing that Kadro reads.
    Other,
}

/// A place the file names.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Listed {
    pub time: f64,
    /// `None` when only the text itself tells.
    pub end: Option<f64>,
    pub place: Place,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Place {
    /// These bytes.
    Bytes { pos: u64, len: u32 },
    /// The block so many bytes into the cluster at `cluster`.
    Block { cluster: u64, within: u64 },
}

/// One text, as the file has it.
#[derive(Clone, Debug, PartialEq)]
pub struct Text {
    /// In seconds.
    pub start: f64,
    /// `None` where it stays until the next one.
    pub end: Option<f64>,
    pub data: Vec<u8>,
}

/// What a [`Reading`] has around a moment.
#[derive(Clone, Debug, PartialEq)]
pub struct Said {
    /// In the order they begin.
    pub texts: Vec<Text>,
    /// None is missing up to this moment. It is infinite once there are no
    /// more.
    pub until: f64,
}

/// Whether a set of a disc's pictures counts on none before it. The first of
/// its segments says so: what is on the canvas, and whether that is an epoch's
/// beginning or a place to join it.
fn stands_alone(set: &[u8]) -> bool {
    set.first() != Some(&0x16) || set.get(10).is_none_or(|state| state & 0xc0 != 0)
}

/// It is not here yet.
pub(super) struct Missing;

/// The texts of a track, as far as they were read.
pub struct Reading {
    track: Subtitle,
    /// Where going through the file may begin.
    marks: Vec<Point>,
    /// By their place in the list. `None` for one that is damaged.
    texts: BTreeMap<usize, Option<Text>>,
    /// By the mark each began at.
    walks: BTreeMap<usize, Walk>,
}

impl Reading {
    /// The track that has this number, if it is one to be read.
    pub fn new(contents: &Contents, number: u32) -> Option<Self> {
        let track = contents.tracks.iter().find_map(|track| match &track.kind {
            Kind::Subtitle(subtitle) if subtitle.number == number => Some(subtitle.clone()),
            _ => None,
        })?;
        let first = track.blocks.as_ref().map(|blocks| Point { time: 0.0, pos: blocks.first });
        let points = contents.index.as_ref().map_or(&[][..], |index| index.points());
        let after = |point: &&Point| first.is_none_or(|first| point.pos > first.pos);
        let marks = first.into_iter().chain(points.iter().filter(after).copied()).collect();
        Some(Reading {
            track,
            marks,
            texts: BTreeMap::new(),
            walks: BTreeMap::new(),
        })
    }

    pub fn track(&self) -> &Subtitle {
        &self.track
    }

    /// What is said around `time` in the film `session` has open.
    pub async fn around(&mut self, time: f64, session: &Session) -> Said {
        self.read(&Source::Stream(session.clone(), Role::Index), time).await
    }

    /// The same of a file on this device.
    pub fn around_in_file(&mut self, time: f64, path: &Path) -> io::Result<Said> {
        let source = Source::file(path)?;
        let read = async { Ok(self.read(&source, time).await) };
        at_once(read).map_err(io::Error::other)
    }

    async fn read(&mut self, source: &Source, time: f64) -> Said {
        let near = |start: f64, end: f64| start < time + KEPT && end > time - KEPT;
        self.texts.retain(|_, text| {
            text.as_ref().is_none_or(|text| near(text.start, text.end.unwrap_or(text.start)))
        });
        let marks = &self.marks;
        self.walks.retain(|index, walk| near(marks[*index].time, walk.time));
        let mut said = match self.track.listed.is_empty() {
            false => self.pick(source, time).await,
            true => self.walk(source, time).await,
        };
        said.texts.sort_by(|a, b| a.start.total_cmp(&b.start));
        said
    }

    /// Reads those the file lists.
    async fn pick(&mut self, source: &Source, time: f64) -> Said {
        let list = self.track.listed.clone();
        let end = list.partition_point(|listed| listed.time < time + AHEAD);
        let mut until = if end == list.len() { f64::INFINITY } else { time + AHEAD };
        let mut texts = Vec::new();
        // Of those that stay until the next one, it is known which is there.
        let there = match self.track.coding {
            Coding::Pgs => Some(self.epoch(source, time).await),
            _ => None,
        };
        for (index, listed) in list[..end].iter().enumerate().skip(there.unwrap_or(0)) {
            if there.is_none() {
                let known = self.texts.get(&index).and_then(|text| text.as_ref()?.end);
                if known.or(listed.end).unwrap_or(listed.time + BEFORE) <= time {
                    continue;
                }
            }
            match self.text(source, index).await {
                Ok(text) => texts.extend(text.cloned()),
                Err(Missing) => until = until.min(listed.time.max(time)),
            }
        }
        Said { texts, until }
    }

    /// Which of the listed sets of pictures is the first that matters at
    /// `time`: the one that is on the screen, or one before it that it counts
    /// on.
    async fn epoch(&mut self, source: &Source, time: f64) -> usize {
        let after = self.track.listed.partition_point(|listed| listed.time <= time);
        let there = after.saturating_sub(1);
        let mut first = there;
        while first > 0
            && let Ok(Some(set)) = self.text(source, first).await
            && !stands_alone(&set.data)
        {
            first -= 1;
            if there - first > MOST_BEFORE {
                return there;
            }
        }
        first
    }

    /// One of those the file lists. It is `None` when it is damaged.
    async fn text(&mut self, source: &Source, index: usize) -> Result<Option<&Text>, Missing> {
        if !self.texts.contains_key(&index) {
            let text = self.fetch(source, &self.track.listed[index]).await?;
            self.texts.insert(index, text);
        }
        Ok(self.texts[&index].as_ref())
    }

    async fn fetch(&self, source: &Source, listed: &Listed) -> Result<Option<Text>, Missing> {
        match (listed.place, &self.track.blocks) {
            (Place::Bytes { pos, len }, _) => {
                let len = u64::from(len).min(LONGEST);
                let data = source.at_hand(pos, len).await;
                let whole = data.len() as u64 == len;
                let text = Text {
                    start: listed.time,
                    end: listed.end,
                    data,
                };
                if whole { Ok(Some(text)) } else { Err(Missing) }
            }
            (Place::Block { cluster, within }, Some(blocks)) => {
                blocks.pick(source, listed, cluster, within).await
            }
            _ => Ok(None),
        }
    }

    /// Goes through the file for them.
    async fn walk(&mut self, source: &Source, time: f64) -> Said {
        let Some(blocks) = &self.track.blocks else {
            return Said {
                texts: Vec::new(),
                until: f64::INFINITY,
            };
        };
        let begun = |moment: f64| {
            let after = self.marks.partition_point(|mark| mark.time <= moment);
            after.saturating_sub(1)
        };
        let here = begun(time);
        let mut until = None;
        for index in begun(time - BEFORE)..self.marks.len() {
            let mark = self.marks[index];
            if mark.time >= time + AHEAD {
                break;
            }
            let next = self.marks.get(index + 1);
            let walk = self.walks.entry(index).or_insert_with(|| {
                Walk::new(mark, next.map_or(source.size(), |next| next.pos))
            });
            walk.on(source, blocks, self.track.number, time + AHEAD).await;
            // Nothing is missing as far as one goes on where the other ends.
            if index == here || until == Some(mark.time) {
                until = Some(match next {
                    _ if !walk.done => walk.time,
                    Some(next) => next.time,
                    None => f64::INFINITY,
                });
            }
        }
        // Where the stretch begins that is known up to here without a gap.
        let mut first = here;
        while first > 0 && self.walks.get(&(first - 1)).is_some_and(|walk| walk.done) {
            first -= 1;
        }
        let mut texts: Vec<_> = self.walks.range(first..).flat_map(|(_, walk)| &walk.texts).collect();
        if self.track.coding == Coding::Pgs {
            let after = texts.iter().rposition(|set| set.start <= time).unwrap_or(0);
            let begins = texts[..texts.len().min(after + 1)]
                .iter()
                .rposition(|set| stands_alone(&set.data));
            texts.drain(..begins.unwrap_or(after));
            texts.retain(|set| set.start < time + AHEAD);
        } else {
            texts.retain(|text| {
                text.start < time + AHEAD && text.end.unwrap_or(text.start + BEFORE) > time
            });
        }
        Said {
            texts: texts.into_iter().cloned().collect(),
            until: until.unwrap_or(time),
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use std::fs::{self, File};

    use tempfile::tempdir;

    use super::*;

    pub(crate) fn element(id: u32, data: &[u8]) -> Vec<u8> {
        let id: Vec<u8> = id.to_be_bytes().into_iter().skip_while(|b| *b == 0).collect();
        // Its length in four bytes.
        let len = (data.len() as u32 | 1 << 28).to_be_bytes();
        [&id[..], &len, data].concat()
    }

    pub(crate) fn number(id: u32, number: u32) -> Vec<u8> {
        element(id, &number.to_be_bytes())
    }

    /// A block of `track`, so many milliseconds into its cluster.
    pub(crate) fn block(track: u8, ticks: i16, data: &[u8]) -> Vec<u8> {
        [&[0x80 | track][..], &ticks.to_be_bytes(), &[0], data].concat()
    }

    fn text(track: u8, ticks: i16, lasts: u32, data: &[u8]) -> Vec<u8> {
        let parts = [element(0xa1, &block(track, ticks, data)), number(0x9b, lasts)];
        element(0xa0, &parts.concat())
    }

    /// A minute of film: a picture, and two tracks of subtitles, the second of
    /// them packed. With `named`, its cues name every text of the first.
    pub(crate) fn film(named: bool) -> Vec<u8> {
        let track = |track: u32, kind: u32, codec: &str, more: Vec<u8>| {
            let head = [number(0xd7, track), number(0x83, kind), element(0x86, codec.as_bytes())];
            element(0xae, &[head.concat(), more].concat())
        };
        let picture = element(0xe0, &[number(0xb0, 640), number(0xba, 360)].concat());
        let packed = element(0x6d80, &element(0x6240, &element(0x5034, &number(0x4254, 0))));
        let tracks = [
            track(1, 1, "V_VP9", picture),
            track(2, 17, "S_TEXT/UTF8", vec![]),
            track(3, 17, "S_TEXT/UTF8", packed),
        ];
        let info = element(0x1549_a966, &element(0x4489, &60_000f64.to_be_bytes()));
        let head = [info, element(0x1654_ae6b, &tracks.concat())].concat();
        // Where the cues are, from the start of the segment on.
        let list = |cues: usize| {
            let place = [element(0x53ab, &0x1c53_bb6b_u32.to_be_bytes()), number(0x53ac, cues as u32)];
            element(0x114d_9b74, &element(0x4dbb, &place.concat()))
        };
        let first = list(0).len() + head.len();

        let frame = |ticks| {
            let mut frame = block(1, ticks, &[7; 9000]);
            // A keyframe.
            frame[3] = 0x80;
            element(0xa3, &frame)
        };
        let packed = |text: &[u8]| miniz_oxide::deflate::compress_to_vec_zlib(text, 6);
        // The moment of each, and what it has: with the moment of a text of the
        // first track and how long it is shown, for the cues.
        let clusters = [
            (0, vec![
                (None, frame(0)),
                (Some((1000, 1500)), text(2, 1000, 1500, b"one")),
                (None, text(3, 2000, 500, &packed(b"unpacked"))),
            ]),
            (5000, vec![(None, frame(0)), (Some((5100, 50_000)), text(2, 100, 50_000, b"long"))]),
            (10_000, vec![(None, frame(0)), (Some((10_100, 700)), text(2, 100, 700, b"two"))]),
            (20_000, vec![(None, frame(0))]),
            (50_000, vec![
                (None, frame(0)),
                (Some((50_000, 1000)), text(2, 0, 1000, b"three")),
                (None, frame(100)),
                (Some((50_200, 1000)), text(2, 200, 1000, b"four")),
            ]),
        ];
        let (mut body, mut cues) = (Vec::new(), Vec::new());
        for (time, parts) in clusters {
            let cluster = number(0xf1, (first + body.len()) as u32);
            let mut cue = |track: u32, time: u32, more: &[u8]| {
                let place = element(0xb7, &[&number(0xf7, track), &cluster[..], more].concat());
                cues.extend(element(0xbb, &[number(0xb3, time), place].concat()));
            };
            cue(1, time, &[]);
            let mut data = number(0xe7, time);
            for (moment, part) in parts {
                if let Some((moment, lasts)) = moment.filter(|_| named) {
                    let within = number(0xf0, data.len() as u32);
                    cue(2, moment, &[within, number(0xb2, lasts)].concat());
                }
                data.extend(part);
            }
            body.extend(element(0x1f43_b675, &data));
        }
        [
            element(0x1a45_dfa3, &[]),
            // A segment of unknown length.
            vec![0x18, 0x53, 0x80, 0x67, 0x01, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff],
            list(first + body.len()),
            head,
            body,
            element(0x1c53_bb6b, &cues),
        ]
        .concat()
    }

    /// In milliseconds.
    fn told(said: &Said) -> Vec<(u32, Option<u32>, String)> {
        let ms = |time: f64| (time * 1000.0).round() as u32;
        let words = |text: &Text| String::from_utf8_lossy(&text.data).into_owned();
        let texts = said.texts.iter();
        texts.map(|text| (ms(text.start), text.end.map(ms), words(text))).collect()
    }

    fn names(said: &Said) -> Vec<String> {
        told(said).into_iter().map(|(_, _, text)| text).collect()
    }

    #[test]
    fn takes_texts_from_where_the_file_says_they_are() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("film.mkv");
        fs::write(&path, film(true)).unwrap();
        let contents = Contents::of_file(&path).unwrap();
        assert_eq!(contents.index.as_ref().unwrap().points().len(), 5);
        let mut reading = Reading::new(&contents, 2).unwrap();
        assert_eq!(reading.track().listed.len(), 5);

        let said = reading.around_in_file(0.0, &path).unwrap();
        let first = [(1000, 2500, "one"), (5100, 55_100, "long"), (10_100, 10_800, "two")];
        let first = first.map(|(start, end, text)| (start, Some(end), text.to_owned()));
        assert_eq!(told(&said), first);
        assert_eq!(said.until, 30.0);
        // Begun long ago, and still there.
        let mut reading = Reading::new(&contents, 2).unwrap();
        let said = reading.around_in_file(49.0, &path).unwrap();
        assert_eq!(names(&said), ["long", "three", "four"]);
        assert!(said.until.is_infinite());
        assert!(Reading::new(&contents, 1).is_none());
        assert!(Reading::new(&contents, 9).is_none());
    }

    #[test]
    fn goes_through_the_file_for_texts() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("film.mkv");
        fs::write(&path, film(false)).unwrap();
        let contents = Contents::of_file(&path).unwrap();
        let mut reading = Reading::new(&contents, 2).unwrap();
        let said = reading.around_in_file(0.0, &path).unwrap();
        assert_eq!(names(&said), ["one", "long", "two"]);
        assert_eq!(told(&said)[1].1, Some(55_100));
        assert_eq!(said.until, 50.0, "to the next keyframe that was not looked at");
        // What was read on the way is not forgotten.
        let said = reading.around_in_file(49.0, &path).unwrap();
        assert_eq!(names(&said), ["long", "three", "four"]);
        assert!(said.until.is_infinite());
        let mut packed = Reading::new(&contents, 3).unwrap();
        assert_eq!(names(&packed.around_in_file(1.0, &path).unwrap()), ["unpacked"]);
        // Going there at once, only what began of late is found.
        let mut late = Reading::new(&contents, 2).unwrap();
        assert_eq!(names(&late.around_in_file(49.0, &path).unwrap()), ["three", "four"]);
    }

    #[test]
    fn goes_through_a_film_without_an_index() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("film.mkv");
        let mut film = film(false);
        let cues = film.windows(4).rposition(|id| id == 0x1c53_bb6b_u32.to_be_bytes()).unwrap();
        film.truncate(cues);
        fs::write(&path, film).unwrap();
        let contents = Contents::of_file(&path).unwrap();
        assert_eq!(contents.index, None);
        let mut reading = Reading::new(&contents, 2).unwrap();
        let said = reading.around_in_file(49.0, &path).unwrap();
        assert_eq!(names(&said), ["long", "three", "four"]);
        assert!(said.until.is_infinite());
    }

    /// A film that comes in from the network, as far as it is here.
    #[test]
    fn goes_on_as_more_comes_in() {
        for named in [true, false] {
            let dir = tempdir().unwrap();
            let (whole, begun) = (dir.path().join("whole.mkv"), dir.path().join("begun.mkv"));
            let film = film(named);
            fs::write(&whole, &film).unwrap();
            let contents = Contents::of_file(&whole).unwrap();
            let mut reading = Reading::new(&contents, 2).unwrap();
            let size = film.len() as u64;
            let mut before = (0, 0.0);
            for len in (0..=film.len()).step_by(500) {
                fs::write(&begun, &film[..len]).unwrap();
                let source = Source::File(Arc::new(File::open(&begun).unwrap()), size);
                let said = at_once(async { Ok(reading.read(&source, 0.0).await) }).unwrap();
                let now = (said.texts.len(), said.until);
                assert!(now >= before, "{now:?} after {before:?} with {len} bytes");
                // It never says that it knows more than it does.
                let known = [1.0, 5.1, 10.1].iter().filter(|time| **time < now.1 - 1e-6).count();
                assert!(now.0 >= known, "{now:?} with {len} bytes");
                before = now;
            }
            assert_eq!(before.0, 3);
        }
    }

    /// A set of a disc's pictures that has nothing but its name.
    fn set(anew: bool, name: &str) -> Vec<u8> {
        let mut set = vec![0x16, 0, 11, 7, 0x80, 4, 0x38, 0x10, 0, 0, u8::from(anew) << 7, 0, 0, 0];
        set.extend(name.bytes());
        set
    }

    /// Pictures of a disc over two minutes, a cluster every ten seconds. With
    /// `named`, its cues name every one.
    fn disc(named: bool) -> Vec<u8> {
        let track = [number(0xd7, 1), number(0x83, 17), element(0x86, b"S_HDMV/PGS")].concat();
        let picture = [number(0xd7, 2), number(0x83, 1), element(0x86, b"V_VP9")].concat();
        let info = element(0x1549_a966, &element(0x4489, &120_000f64.to_be_bytes()));
        let tracks = [element(0xae, &track), element(0xae, &picture)].concat();
        let head = [info, element(0x1654_ae6b, &tracks)].concat();
        let list = |cues: usize| {
            let place = [element(0x53ab, &0x1c53_bb6b_u32.to_be_bytes()), number(0x53ac, cues as u32)];
            element(0x114d_9b74, &element(0x4dbb, &place.concat()))
        };
        let first = list(0).len() + head.len();
        // One that stays for long, changes and goes; and one that is there for
        // a second.
        let sets = [
            (12_000, set(true, "sign")),
            (55_000, set(false, "fades")),
            (56_000, set(false, "")),
            (81_000, set(true, "word")),
            (82_000, set(false, "")),
        ];
        let (mut body, mut cues) = (Vec::new(), Vec::new());
        for time in (0..120_000).step_by(10_000) {
            let cluster = number(0xf1, (first + body.len()) as u32);
            let mut cue = |track: u32, time: u32, more: &[u8]| {
                let place = element(0xb7, &[&number(0xf7, track), &cluster[..], more].concat());
                cues.extend(element(0xbb, &[number(0xb3, time), place].concat()));
            };
            cue(2, time, &[]);
            let mut data = [number(0xe7, time), element(0xa3, &block(2, 0, &[7; 9000]))].concat();
            for (moment, set) in sets.iter().filter(|(moment, _)| moment / 10_000 == time / 10_000) {
                if named {
                    cue(1, *moment, &number(0xf0, data.len() as u32));
                }
                data.extend(element(0xa3, &block(1, (moment - time) as i16, set)));
            }
            body.extend(element(0x1f43_b675, &data));
        }
        let segment = [list(first + body.len()), head, body, element(0x1c53_bb6b, &cues)].concat();
        [element(0x1a45_dfa3, &[]), element(0x1853_8067, &segment)].concat()
    }

    #[test]
    fn begins_with_the_picture_that_is_there() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("disc.mkv");
        let told = |reading: &mut Reading, time: f64| {
            let said = reading.around_in_file(time, &path).unwrap();
            let names = said.texts.iter().map(|set| String::from_utf8_lossy(&set.data[14..]).into_owned());
            names.collect::<Vec<_>>()
        };
        fs::write(&path, disc(true)).unwrap();
        let contents = Contents::of_file(&path).unwrap();
        let mut reading = Reading::new(&contents, 1).unwrap();
        assert_eq!(reading.track().listed.len(), 5);
        // It came long ago, and is still there.
        assert_eq!(told(&mut reading, 50.0), ["sign", "fades", ""]);
        // This one counts on it.
        assert_eq!(told(&mut reading, 55.5), ["sign", "fades", "", "word", ""]);
        assert_eq!(told(&mut reading, 70.0), ["sign", "fades", "", "word", ""]);
        assert_eq!(told(&mut reading, 81.5), ["word", ""]);
        assert_eq!(told(&mut reading, 0.0), ["sign"]);

        // Without a list, what was met on the way counts, and nothing before a gap.
        fs::write(&path, disc(false)).unwrap();
        let contents = Contents::of_file(&path).unwrap();
        let mut reading = Reading::new(&contents, 1).unwrap();
        assert!(reading.track().listed.is_empty());
        for time in [0.0, 10.0, 30.0, 50.0] {
            assert_eq!(told(&mut reading, time)[0], "sign");
        }
        assert_eq!(told(&mut reading, 81.5), ["word", ""]);
        let mut reading = Reading::new(&contents, 1).unwrap();
        assert_eq!(told(&mut reading, 0.0), ["sign"]);
        assert_eq!(told(&mut reading, 79.0), ["word", ""]);
    }

    #[test]
    fn does_not_trip_over_damage() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("film.mkv");
        let whole = film(true);
        let mut dice = 1u64;
        for turn in 0..300 {
            let mut damaged = whole.clone();
            for _ in 0..12 {
                dice = dice.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
                let at = (dice >> 33) as usize % damaged.len();
                // Most of it is picture: only its first bytes matter.
                let at = if turn % 2 == 0 { at } else { at % 1200 };
                damaged[at] = (dice >> 20) as u8;
            }
            fs::write(&path, &damaged).unwrap();
            let Ok(contents) = Contents::of_file(&path) else {
                continue;
            };
            for track in [2, 3] {
                let Some(mut reading) = Reading::new(&contents, track) else {
                    continue;
                };
                for time in [0.0, 49.0, 5.0] {
                    let _ = reading.around_in_file(time, &path);
                }
            }
        }
    }
}
