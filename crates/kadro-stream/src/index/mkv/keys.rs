//! Cutting single keyframes out of a Matroska.
//!
//! Before Android's way to take pictures out of a film gives the first one, it
//! goes through a Matroska up to its twentieth keyframe, in search of a telling
//! one (`MatroskaExtractor::findThumbnails`). With keyframes ten seconds apart
//! that is a hundred megabytes, for a picture of two hundred kilobytes. Of a
//! film that has only one picture it reads that.

use std::{collections::HashMap, ops::Range};

use super::{BLOCK, BLOCK_GROUP, CLUSTER, Head, SIMPLE_BLOCK, TIMESTAMP, blocks::split, number};
use crate::{
    Result,
    index::{Point, Source},
    remux::matroska,
};

/// Fetched while it is looked up how large a picture is: half of one, as a rule.
const AHEAD: u64 = 256 * 1024;
/// How many elements to look at for a picture. The keyframe a cue leads to is
/// among the first of its cluster.
const MOST: usize = 400;
/// The longest head of an element, and of a block.
const HEAD: u64 = 12;

/// What the keyframes of a film have in common.
#[derive(Clone, Debug, Default, PartialEq)]
pub(in crate::index) struct Keys {
    /// What the film says of the track with the pictures.
    pub entry: Vec<u8>,
    /// The number of that.
    pub track: u64,
    /// Seconds in a tick.
    pub tick: f64,
    /// How far into its cluster the first keyframe of that is, where a cue says so:
    /// by the place of the cluster in the file.
    pub within: HashMap<u64, u64>,
}

impl Keys {
    /// The keyframe at a point of the index, as a film of nothing else. `None` if
    /// there is none after all.
    pub async fn cut(&self, source: &Source, point: Point) -> Result<Option<Vec<u8>>> {
        let _ahead = source.ahead(point.pos..point.pos.saturating_add(AHEAD));
        let Some(range) = self.find(source, point).await? else {
            return Ok(None);
        };
        let mut block = source.bytes(range.start, range.end - range.start).await?;
        let Some((_, _, picture)) = split(&block) else {
            return Ok(None);
        };
        // Its moment, and that it is a keyframe: one in a group does not say so.
        let head = block.len() - picture.len();
        block[head - 3..head].copy_from_slice(&[0, 0, 0x80]);
        Ok(Some(matroska::still(&self.entry, &block)))
    }

    /// Where the block with the keyframe is.
    async fn find(&self, source: &Source, point: Point) -> Result<Option<Range<u64>>> {
        let cluster = element(source, point.pos).await?.filter(|head| head.id == CLUSTER);
        let Some(cluster) = cluster else {
            return Ok(None);
        };
        let begins = point.pos + cluster.header;
        if let Some(within) = self.within.get(&point.pos)
            && let pos = begins.saturating_add(*within)
            && let Some(head) = element(source, pos).await?
            && let Some((block, _)) = self.picture(source, pos, &head).await?
        {
            return Ok(Some(block));
        }
        // Time is counted in whole ticks, and a cue may be off by one.
        let wanted = (point.time / self.tick).round() as i64 - 1;
        let ends = cluster.len.map_or(source.size(), |len| begins.saturating_add(len));
        let (mut pos, mut time) = (begins, 0);
        for _ in 0..MOST {
            let Some(head) = element(source, pos).await?.filter(|_| pos < ends) else {
                break;
            };
            if head.id == TIMESTAMP {
                let len = head.len.unwrap_or(0).min(8);
                time = number(&source.bytes(pos + head.header, len).await?) as i64;
            } else if let Some((block, after)) = self.picture(source, pos, &head).await?
                && time + i64::from(after) >= wanted
            {
                return Ok(Some(block));
            }
            let Some(len) = head.len else { break };
            pos = pos.saturating_add(head.header).saturating_add(len);
        }
        Ok(None)
    }

    /// The block at `pos`, on its own or in a group, if it has the picture of a
    /// keyframe: where what it holds is, and its moment in the cluster.
    async fn picture(&self, source: &Source, pos: u64, head: &Head) -> Result<Option<(Range<u64>, i16)>> {
        let mut data = pos + head.header;
        let mut len = head.len;
        match head.id {
            SIMPLE_BLOCK => {}
            BLOCK_GROUP => loop {
                let Some(part) = element(source, data).await? else {
                    return Ok(None);
                };
                data += part.header;
                len = part.len;
                match (part.id, part.len) {
                    (BLOCK, _) => break,
                    // The block comes first, or after little.
                    (_, Some(len)) if data + len < pos + head.header + head.len.unwrap_or(0) => data += len,
                    _ => return Ok(None),
                }
            },
            _ => return Ok(None),
        }
        let Some(len) = len else {
            return Ok(None);
        };
        let begins = source.bytes(data, len.min(HEAD)).await?;
        let picture = split(&begins).filter(|(track, _, rest)| {
            // Of a group the cue has to be believed.
            let key = begins[begins.len() - rest.len() - 1] & 0x80 != 0;
            *track == self.track && (key || head.id == BLOCK_GROUP)
        });
        Ok(picture.map(|(_, after, _)| (data..data.saturating_add(len), after)))
    }
}

async fn element(source: &Source, pos: u64) -> Result<Option<Head>> {
    Ok(Head::read(&source.bytes(pos, HEAD).await?))
}

#[cfg(test)]
mod tests {
    use tempfile::tempdir;

    use super::*;
    use crate::{
        Contents,
        index::{
            at_once,
            mkv::{SEGMENT, find},
            texts::tests::{block, element, number},
        },
    };

    const PICTURES: u32 = 2;

    struct Cluster {
        time: u32,
        parts: Vec<Vec<u8>>,
        /// The moment of the keyframe in it, and which of the parts the cue names
        /// for that, if any.
        cue: (u32, Option<usize>),
    }

    impl Cluster {
        fn write(&self) -> Vec<u8> {
            element(CLUSTER, &[number(TIMESTAMP, self.time), self.parts.concat()].concat())
        }
    }

    /// A film with a sound and pictures.
    fn film(clusters: &[Cluster]) -> Vec<u8> {
        let track = |track: u32, kind: u32, codec: &str, more: Vec<u8>| {
            let head = [number(0xd7, track), number(0x83, kind), element(0x86, codec.as_bytes())];
            element(0xae, &[head.concat(), more].concat())
        };
        let picture = element(0xe0, &[number(0xb0, 640), number(0xba, 360)].concat());
        let sound = element(0xe1, &number(0x9f, 2));
        let tracks = [track(1, 2, "A_OPUS", sound), track(PICTURES, 1, "V_VP9", picture)].concat();
        let info = element(0x1549_a966, &element(0x4489, &60_000f64.to_be_bytes()));
        let head = [info, element(0x1654_ae6b, &tracks)].concat();
        let cues = |mut pos: usize| {
            let points = clusters.iter().map(|cluster| {
                let (time, named) = cluster.cue;
                let within = named.map(|at| {
                    let before = number(TIMESTAMP, 0).len() + cluster.parts[..at].concat().len();
                    number(0xf0, before as u32)
                });
                let at = [number(0xf7, PICTURES), number(0xf1, pos as u32), within.unwrap_or_default()];
                pos += cluster.write().len();
                element(0xbb, &[number(0xb3, time), element(0xb7, &at.concat())].concat())
            });
            element(0x1c53_bb6b, &points.collect::<Vec<_>>().concat())
        };
        let first = head.len() + cues(0).len();
        let mut body = [head, cues(first)].concat();
        body.extend(clusters.iter().flat_map(Cluster::write));
        [element(0x1a45_dfa3, &[]), element(SEGMENT, &body)].concat()
    }

    fn sound(after: i16) -> Vec<u8> {
        element(SIMPLE_BLOCK, &block(1, after, &[1; 90]))
    }

    fn picture(after: i16, data: &[u8]) -> Vec<u8> {
        element(SIMPLE_BLOCK, &block(PICTURES as u8, after, data))
    }

    fn keyframe(after: i16, data: &[u8]) -> Vec<u8> {
        let mut block = block(PICTURES as u8, after, data);
        block[3] = 0x80;
        element(SIMPLE_BLOCK, &block)
    }

    /// Cuts the keyframes for these moments out of a film. Gives the picture of each,
    /// and the formats of the tracks it comes with.
    fn cut(film: &[u8], times: &[f64]) -> Vec<Option<(Vec<u8>, Vec<String>)>> {
        let dir = tempdir().unwrap();
        let open = |name: &str, film: &[u8]| {
            let path = dir.path().join(name);
            std::fs::write(&path, film).unwrap();
            (Contents::of_file(&path).unwrap(), Source::file(&path).unwrap())
        };
        let (contents, source) = open("film.mkv", film);
        let cut = |time: &f64| {
            let still = at_once(contents.keyframe(&source, *time)).unwrap()?;
            let inside = |data, id| find(data, id).unwrap();
            let cluster = inside(inside(&still, SEGMENT), CLUSTER);
            assert_eq!(super::number(inside(cluster, TIMESTAMP)), 0);
            let block = inside(cluster, SIMPLE_BLOCK);
            assert_eq!(block[1..4], [0, 0, 0x80], "at the beginning, and a keyframe");
            let (track, _, picture) = split(block).unwrap();
            assert_eq!(track, u64::from(PICTURES));
            let formats = open("still.mkv", &still).0.tracks.into_iter().map(|track| track.format);
            Some((picture.to_vec(), formats.collect()))
        };
        times.iter().map(cut).collect()
    }

    #[test]
    fn cuts_the_keyframe_before_a_moment() {
        let group = [number(0xee, 1), element(BLOCK, &block(2, 100, &[5; 700])), number(0x9b, 40)];
        let film = film(&[
            Cluster {
                time: 0,
                parts: vec![sound(0), keyframe(0, &[3; 3000]), sound(20), picture(40, &[9; 50])],
                cue: (0, None),
            },
            // The others begin with the end of what was before the keyframe.
            Cluster {
                time: 4960,
                parts: vec![keyframe(0, &[9; 60]), sound(5), keyframe(40, &[4; 40_000])],
                cue: (5000, Some(2)),
            },
            Cluster {
                time: 9900,
                parts: vec![picture(0, &[9; 60]), element(BLOCK_GROUP, &group.concat()), sound(3)],
                cue: (10_000, None),
            },
        ]);
        let stills = cut(&film, &[0.0, 4.99, 5.0, 9.99, 10.0, 60.0]);
        let (first, second, third) = (vec![3; 3000], vec![4; 40_000], vec![5; 700]);
        for (still, wanted) in stills.into_iter().zip([&first, &first, &second, &second, &third, &third]) {
            let (picture, formats) = still.unwrap();
            assert_eq!(&picture, wanted);
            assert_eq!(formats, ["VP9"], "the sound is left out");
        }
    }

    #[test]
    fn finds_it_where_the_cue_names_something_else() {
        for named in [None, Some(0), Some(1)] {
            let parts = vec![sound(0), picture(10, &[9; 60]), keyframe(50, &[5; 700])];
            let film = film(&[Cluster { time: 0, parts, cue: (11, named) }]);
            assert_eq!(cut(&film, &[0.0])[0].as_ref().unwrap().0, [5; 700]);
        }
    }

    #[test]
    fn finds_nothing_where_nothing_is() {
        let film = film(&[
            Cluster { time: 0, parts: vec![sound(0), picture(20, &[9; 60])], cue: (0, None) },
            Cluster { time: 5000, parts: vec![], cue: (5000, None) },
        ]);
        assert_eq!(cut(&film, &[0.0, 7.0]), [None, None]);
        // One that ends early.
        let parts = vec![sound(0), keyframe(0, &[5; 70])];
        let whole = self::film(&[Cluster { time: 0, parts, cue: (0, Some(1)) }]);
        for len in 0..whole.len() {
            cut(&whole[..len], &[0.0]);
        }
    }
}
