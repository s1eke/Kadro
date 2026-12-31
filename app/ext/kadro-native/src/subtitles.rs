//! Subtitle files next to a video, and what they say.

use std::{
    fs,
    hash::{DefaultHasher, Hash, Hasher},
    io,
    path::{Path, PathBuf},
};

use kadro_files::is_video;
use kadro_stream::{HttpFile, parse_address};
use kadro_subtitle::{Hints, is_forced, is_subtitle, language_of, matching};
use nsh_core::prelude::*;
use percent_encoding::percent_decode_str;
use url::Url;

use crate::{
    browser::parent,
    core::{core, is_share, spot},
    disk::write_to_stay,
    inside::{self, Around},
    system::joined,
    values::{Failure, Place, PlaceKind},
};

/// No subtitle file is larger. A `.sub` may be one of pictures, which are.
const LARGEST: usize = 24 * 1024 * 1024;

/// Folders next to a video that hold its subtitles.
const FOLDERS: &[&str] = &["sub", "subs", "subtitle", "subtitles", "字幕"];

/// A subtitle file the user can choose.
#[derive(Clone, Debug, PartialEq, JsObject)]
pub struct SubtitleFile {
    /// For `Subtitles.read`, and to remember the choice by.
    pub id: String,
    pub name: String,
    /// What its name says beyond the video's: `chs`, `director's cut`.
    pub label: String,
    /// A BCP 47 tag, when the name tells.
    #[prop(nullable)]
    pub language: Option<String>,
    /// It belongs to the video, and is for the user to read. The best comes
    /// first.
    pub matching: bool,
    /// It is no file of its own, but one of the tracks of the video. `label`
    /// is its title then, and `name` its format.
    pub inside: bool,
    /// It has only signs, and what is said in a foreign language.
    pub forced: bool,
    /// Kadro can show it.
    pub readable: bool,
}

impl Default for SubtitleFile {
    fn default() -> Self {
        SubtitleFile {
            id: String::new(),
            name: String::new(),
            label: String::new(),
            language: None,
            matching: false,
            inside: false,
            forced: false,
            readable: true,
        }
    }
}

/// A file the user chose.
#[derive(Clone, Debug, PartialEq, JsObject)]
pub struct ChosenFile {
    pub name: String,
    /// `null` when it is larger than any subtitle file.
    #[prop(nullable)]
    pub data: Option<Vec<u8>>,
}

/// One language or version of the subtitles in a file.
#[derive(Clone, Debug, PartialEq, JsObject)]
pub struct SubtitleTrack {
    #[prop(nullable)]
    pub language: Option<String>,
    /// In the order they appear.
    pub cues: Vec<Cue>,
}

/// Something on the screen for a while.
#[derive(Clone, Debug, PartialEq, JsObject)]
pub struct Cue {
    /// In seconds.
    pub start: f64,
    pub end: f64,
    pub spans: Vec<CueSpan>,
    /// Where it is anchored, as on a number pad: 2 is the middle of the
    /// bottom.
    pub align: u32,
    /// The place of the anchor as shares of the picture's width and height,
    /// for a cue that is not simply above the bottom.
    #[prop(nullable)]
    pub x: Option<f64>,
    #[prop(nullable)]
    pub y: Option<f64>,
    /// What it shows in place of text. They look as they look: size, colour
    /// and place are the disc's.
    pub pictures: Vec<CuePicture>,
}

/// A picture of a text, as Blu-ray discs have them. It lies on a canvas that
/// the film is in the middle of, as large as it can be there: place and size
/// are shares of that.
#[derive(Clone, Debug, PartialEq, JsObject)]
pub struct CuePicture {
    /// Of a file. The same picture has the same one as long as the video is
    /// open.
    pub path: String,
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
    /// The canvas's width against its height.
    pub canvas: f64,
}

/// A stretch of text that looks the same. Lines are divided by `\n`.
#[derive(Clone, Debug, PartialEq, JsObject)]
pub struct CueSpan {
    pub text: String,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    /// `#rrggbb`, when it is not the usual one.
    #[prop(nullable)]
    pub color: Option<String>,
    /// The size against the usual one.
    pub scale: f64,
}

impl From<kadro_subtitle::Track> for SubtitleTrack {
    fn from(track: kadro_subtitle::Track) -> Self {
        SubtitleTrack { language: track.language, cues: track.cues.into_iter().map(Cue::from).collect() }
    }
}

impl From<kadro_subtitle::Cue> for Cue {
    fn from(cue: kadro_subtitle::Cue) -> Self {
        let spans = cue.spans.into_iter().map(|span| CueSpan {
            text: span.text,
            bold: span.look.bold,
            italic: span.look.italic,
            underline: span.look.underline,
            color: span.look.color.map(|color| format!("#{color:06x}")),
            scale: span.look.scale.into(),
        });
        Cue {
            start: cue.start,
            end: cue.end,
            spans: spans.collect(),
            align: cue.align.into(),
            x: cue.place.map(|place| place.0.into()),
            y: cue.place.map(|place| place.1.into()),
            pictures: Vec::new(),
        }
    }
}

/// Subtitles beside a video, in any encoding and of any common format, and
/// those inside it.
#[module]
pub struct Subtitles;

#[module]
impl Subtitles {
    /// The subtitle files next to a video, those that belong to it first,
    /// the user's language (`locale`) before others.
    pub async fn find(place: Place, locale: String) -> Result<Vec<SubtitleFile>, JsError> {
        Ok(find(place, locale).await?)
    }

    /// Reads a subtitle file. `frameRate` is the video's, if it is known:
    /// some formats count frames. Rejects with `pictures` for subtitles that
    /// are no text, and with `empty` when there are none.
    pub async fn read(
        place: Place,
        id: String,
        frame_rate: Option<f64>,
        locale: String,
    ) -> Result<Vec<SubtitleTrack>, JsError> {
        Ok(read(place, id, frame_rate, locale).await?)
    }

    /// The subtitles inside a video that is open (`Opened.id`), the user's
    /// language before others. It waits until the video told which it has.
    pub async fn inside(video: u32, locale: String) -> Vec<SubtitleFile> {
        inside::list(video, &locale).await
    }

    /// What subtitles inside a video have on the screen some time before and
    /// after `time`, as far as that is here. Ask again when playback comes
    /// near `until`. Rejects with `pictures` for those that nobody here reads.
    pub async fn around(video: u32, id: String, time: f64) -> Result<Around, JsError> {
        Ok(inside::around(video, &id, time).await?)
    }

    /// A file on this device as one to choose, by its id: `file:` and its
    /// path, or one that `keep` gave. `null` when it is no subtitle file.
    pub fn by_id(id: String) -> Option<SubtitleFile> {
        let (kind, path) = id.split_once(':')?;
        let name = Path::new(path).file_name()?.to_str()?;
        let good = matches!(kind, "file" | KEPT) && is_subtitle(name);
        good.then(|| SubtitleFile {
            label: String::new(),
            language: language_of(name).map(str::to_owned),
            name: name.to_owned(),
            matching: true,
            id: id.clone(),
            ..SubtitleFile::default()
        })
    }

    /// Lets the user choose a file with the system's own chooser, which opens
    /// in the folder of the video if that is on this device (Android). `null`
    /// when they went back.
    pub async fn choose_beside(video: Option<Place>) -> Result<Option<ChosenFile>, JsError> {
        #[cfg(target_os = "android")]
        {
            let video = video.filter(|place| place.kind == PlaceKind::File);
            let beside = video.as_ref().map(|place| Path::new(&place.path));
            let chosen = crate::android::choose_beside(beside, LARGEST).await?;
            Ok(chosen.map(|(name, data)| ChosenFile { name, data }))
        }
        #[cfg(not(target_os = "android"))]
        {
            let _ = video;
            Err(Failure::new("unavailable", "NSH has a dialog for this system").into())
        }
    }

    /// Keeps a file the user picked on a phone, which lets no app go back to
    /// it. `null` when it is no subtitle file.
    pub async fn keep(name: String, data: Vec<u8>) -> Result<Option<SubtitleFile>, JsError> {
        let kept = blocking(move || {
            let name = name_in(&name);
            if !is_subtitle(&name) {
                return Ok(None);
            }
            let path = keep_in(&kept("")?, &name, &data)?;
            Ok(Self::by_id(format!("{KEPT}:{path}")))
        });
        Ok(joined(kept.await)?)
    }
}

/// Before the id of a file on the server that the video is on.
const SERVER: &str = "server";

/// Before the id of a file that `Subtitles.keep` keeps. The folder that holds
/// them may move when the app is updated (iOS), so the id does not name it.
const KEPT: &str = "kept";

/// Where a file that Kadro keeps is.
fn kept(name: &str) -> Result<PathBuf, Failure> {
    let core = core()?;
    let data = core.data().ok_or_else(|| Failure::new("storage", "nowhere to keep it"))?;
    let path = data.join("subtitles").join(name);
    // The id comes from a database, but it names a file all the same.
    let inside = !Path::new(name).components().any(|part| part == std::path::Component::ParentDir);
    inside.then_some(path).ok_or_else(|| Failure::new("notFound", "no such subtitles"))
}

/// Keeps a file in `folder`, and gives its path there. The same one again is not
/// kept twice, and others may have its name.
fn keep_in(folder: &Path, name: &str, data: &[u8]) -> io::Result<String> {
    let mut hasher = DefaultHasher::new();
    data.hash(&mut hasher);
    let path = format!("{:016x}/{name}", hasher.finish());
    write_to_stay(&folder.join(&path), data)?;
    Ok(path)
}

/// A file in the folder of the video, or in one of `FOLDERS` there.
struct Near {
    id: String,
    name: String,
}

async fn find(place: Place, locale: String) -> Result<Vec<SubtitleFile>, Failure> {
    let (video, near) = if place.kind == PlaceKind::File {
        let video = name_in(&place.path);
        (video, joined(blocking(move || near_file(&place)).await)?)
    } else if let Some(folder) = parent(&place) {
        let video = percent_decode_str(&name_in(&place.path)).decode_utf8_lossy().into_owned();
        (video, near_remote(&folder).await?)
    } else {
        let address = parse_address(&place.path)?;
        let video = file_name(&address);
        (video, near_web(address, &locale).await?)
    };
    let videos = near.iter().filter(|file| is_video(&file.name)).count();
    let mut files: Vec<Near> = near.into_iter().filter(|file| is_subtitle(&file.name)).collect();
    files.sort_by(|a, b| kadro_files::compare(&a.name, &b.name));
    let names: Vec<&str> = files.iter().map(|file| file.name.as_str()).collect();
    let matched = matching(&video, &names, &locale);
    let mut found: Vec<SubtitleFile> = matched
        .into_iter()
        .map(|found| SubtitleFile {
            id: files[found.index].id.clone(),
            name: files[found.index].name.clone(),
            forced: is_forced(&found.label),
            label: found.label,
            language: found.language.map(str::to_owned),
            matching: true,
            ..SubtitleFile::default()
        })
        .collect();
    let others = files.into_iter().filter(|file| found.iter().all(|found| found.id != file.id));
    let others: Vec<SubtitleFile> = others
        .map(|file| SubtitleFile {
            id: file.id,
            label: String::new(),
            language: language_of(&file.name).map(str::to_owned),
            name: file.name,
            // With one film in the folder, all of them are for it.
            matching: videos == 1,
            ..SubtitleFile::default()
        })
        .collect();
    found.extend(others);
    Ok(found)
}

fn name_in(path: &str) -> String {
    let name = Path::new(path).file_name().and_then(|name| name.to_str());
    name.unwrap_or(path).to_owned()
}

fn holds_subtitles(folder: &str) -> bool {
    FOLDERS.contains(&folder.to_lowercase().as_str())
}

fn near_file(place: &Place) -> Result<Vec<Near>, Failure> {
    let Some(folder) = parent(place) else {
        return Ok(Vec::new());
    };
    let mut near = Vec::new();
    for entry in kadro_files::browse(Path::new(&folder.path))? {
        if !entry.folder {
            near.push(entry);
        } else if holds_subtitles(&entry.name) {
            let inside = kadro_files::browse(Path::new(&entry.path)).unwrap_or_default();
            near.extend(inside.into_iter().filter(|entry| is_subtitle(&entry.name)));
        }
    }
    let near = near.into_iter().map(|entry| Near { id: format!("file:{}", entry.path), name: entry.name });
    Ok(near.collect())
}

async fn near_remote(folder: &Place) -> Result<Vec<Near>, Failure> {
    let core = core()?;
    let Some(folder) = spot(folder).await? else {
        return Ok(Vec::new());
    };
    let (drive, path) = (folder.drive.clone(), folder.path.clone());
    let listed = core.runtime.spawn(async move {
        let mut near = Vec::new();
        for entry in drive.list(&path).await? {
            if !entry.folder {
                near.push(entry);
            } else if holds_subtitles(&entry.name) {
                let inside = drive.list(&entry.path).await.unwrap_or_default();
                near.extend(inside.into_iter().filter(|entry| is_subtitle(&entry.name)));
            }
        }
        Ok::<_, kadro_stream::Error>(near)
    });
    let listed = listed.await.map_err(|error| Failure::new("closed", error))??;
    let near = listed.into_iter().map(|entry| {
        let place = folder.place(&entry.path);
        let kind = if place.kind == PlaceKind::Server { SERVER } else { "url" };
        Near { id: format!("{kind}:{}", place.path), name: entry.name }
    });
    Ok(near.collect())
}

/// The name of the file at an address.
fn file_name(address: &Url) -> String {
    let name = name_in(address.path());
    percent_decode_str(&name).decode_utf8_lossy().into_owned()
}

/// A web server lists nothing. What people put next to a video is named like
/// it, so it is asked for files with such names.
async fn near_web(address: Url, locale: &str) -> Result<Vec<Near>, Failure> {
    let guesses = guesses(&address, locale);
    if guesses.is_empty() {
        return Ok(Vec::new());
    }
    let core = core()?;
    let access = {
        let core = core.clone();
        joined(blocking(move || core.access_to(&address)).await)?
    };
    let mut asked = Vec::new();
    for guess in guesses {
        let file = HttpFile::new(core.http.clone(), guess.clone(), access.clone())?;
        asked.push(core.runtime.spawn(async move {
            let there = file.beginning(64).await.is_ok_and(|text| !is_page(&text));
            there.then_some(guess)
        }));
    }
    let mut near = Vec::new();
    for asked in asked {
        near.extend(
            asked
                .await
                .ok()
                .flatten()
                .map(|address| Near { name: file_name(&address), id: format!("url:{address}") }),
        );
    }
    Ok(near)
}

/// The addresses where subtitles for the video at `address` would be.
fn guesses(address: &Url, locale: &str) -> Vec<Url> {
    let Some((stem, _)) = address.path().rsplit_once('.') else {
        return Vec::new();
    };
    if !matches!(address.scheme(), "http" | "https") {
        return Vec::new();
    }
    let language = locale.split(['-', '_']).next().unwrap_or_default();
    let own = ["srt", "ass"].map(|kind| format!("{stem}.{language}.{kind}"));
    let plain = ["srt", "ass", "vtt"].map(|kind| format!("{stem}.{kind}"));
    let paths = own.into_iter().filter(|_| !language.is_empty()).chain(plain);
    let guesses = paths.map(|path| {
        let mut guess = address.clone();
        guess.set_path(&path);
        guess
    });
    guesses.collect()
}

/// Whether a file that begins like this is none, but what a server says
/// instead of that: a page, or an answer for programs.
fn is_page(text: &[u8]) -> bool {
    let first = text.iter().find(|byte| !byte.is_ascii_whitespace());
    matches!(first, None | Some(b'<' | b'{'))
}

/// Reads a file on a server with folders.
async fn read_remote(place: &Place) -> Result<Vec<u8>, Failure> {
    let file = spot(place).await?.ok_or_else(|| Failure::new("address", "it is on no server"))?;
    let reading = core()?.runtime.spawn(async move { file.drive.read(&file.path, LARGEST).await });
    Ok(reading.await.map_err(|error| Failure::new("closed", error))??)
}

async fn read(
    place: Place,
    id: String,
    frame_rate: Option<f64>,
    locale: String,
) -> Result<Vec<SubtitleTrack>, Failure> {
    let core = core()?;
    let unknown = || Failure::new("notFound", "no such subtitles");
    let (kind, path) = id.split_once(':').ok_or_else(unknown)?;
    let path = path.to_owned();
    let data = match (kind, place.source) {
        ("file" | KEPT, _) => {
            let path = if kind == KEPT { kept(&path)? } else { path.into() };
            let read = blocking(move || {
                if fs::metadata(&path)?.len() > LARGEST as u64 {
                    return Err(Failure::new("pictures", "the file is too large"));
                }
                Ok(fs::read(&path)?)
            });
            joined(read.await)?
        }
        (SERVER, Some(source)) => read_remote(&Place::server(source, path)).await?,
        ("url", _) if is_share(&path) => read_remote(&Place::address(path)).await?,
        ("url", _) => {
            let url = parse_address(&path)?;
            let access = {
                let (core, url) = (core.clone(), url.clone());
                joined(blocking(move || core.access_to(&url)).await)?
            };
            let file = HttpFile::new(core.http.clone(), url, access)?;
            let reading = core.runtime.spawn(async move { file.read(LARGEST).await });
            reading.await.map_err(|error| Failure::new("closed", error))??
        }
        _ => return Err(unknown()),
    };
    let parsed = blocking(move || {
        let hints = Hints { frame_rate, locale: Some(&locale) };
        let tracks = kadro_subtitle::read(&data, hints).map_err(|error| {
            let code = match error {
                kadro_subtitle::Error::Pictures => "pictures",
                kadro_subtitle::Error::Empty => "empty",
            };
            Failure::new(code, error)
        })?;
        Ok(tracks.into_iter().map(SubtitleTrack::from).collect())
    });
    joined(parsed.await)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn guesses_what_is_next_to_an_address() {
        let guesses = |address| super::guesses(&Url::parse(address).unwrap(), "zh-CN");
        let there = guesses("https://host/a/%E7%AC%AC1%E9%9B%86.mkv?key=1");
        assert_eq!(there[0].as_str(), "https://host/a/%E7%AC%AC1%E9%9B%86.zh.srt?key=1");
        let names: Vec<_> = there.iter().map(file_name).collect();
        assert_eq!(names, ["第1集.zh.srt", "第1集.zh.ass", "第1集.srt", "第1集.ass", "第1集.vtt"]);
        assert!(guesses("https://host/live").is_empty());
        assert!(guesses("rtsp://host/a.mkv").is_empty());
    }

    #[test]
    fn a_file_that_is_kept_is_whole() {
        let folder = std::env::temp_dir().join(format!("kadro-kept-{}", std::process::id()));
        let text = b"1\n00:00:01,000 --> 00:00:02,000\nHello\n";
        let path = folder.join(keep_in(&folder, "a.zh.srt", text).unwrap());
        assert_eq!(fs::read(&path).unwrap(), text);
        // One that a power cut emptied is not filled bit by bit: a whole one takes its place.
        fs::write(&path, "").unwrap();
        let emptied = folder.join("emptied");
        fs::hard_link(&path, &emptied).unwrap();
        assert_eq!(folder.join(keep_in(&folder, "a.zh.srt", text).unwrap()), path);
        assert_eq!(fs::read(&path).unwrap(), text);
        assert_eq!(fs::read(&emptied).unwrap(), b"");
        assert_eq!(fs::read_dir(path.parent().unwrap()).unwrap().count(), 1);
        // The user is told when it cannot be kept: nothing can be in what is no folder.
        assert!(keep_in(&path, "b.srt", text).is_err());
        fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn tells_a_page_from_subtitles() {
        for page in [&b"\r\n<!DOCTYPE html>"[..], b"<html>", b"{\"error\":404}", b"", b" \n"] {
            assert!(is_page(page));
        }
        for text in [&b"1\n00:00:01,000"[..], b"\xef\xbb\xbf[Script Info]", b"\xff\xfe1\0", b"WEBVTT"] {
            assert!(!is_page(text));
        }
    }
}
