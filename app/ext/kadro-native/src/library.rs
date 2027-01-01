//! The videos Kadro knows: history and playlists.

use std::fs;

use kadro_library::{Choices, Details, resume_at};
use kadro_stream::index::length_of;
use nsh_core::prelude::*;

use crate::{
    core::{Core, core},
    light,
    system::joined,
    values::{Changes, Failure, Media, Place, PlaceKind},
};

/// A playlist.
#[derive(Clone, Debug, PartialEq, JsObject)]
pub struct Playlist {
    pub id: i64,
    pub name: String,
    pub count: u32,
    /// In seconds, of all its videos. `null` when Kadro does not know how long
    /// one of them is.
    #[prop(nullable)]
    pub duration: Option<f64>,
    /// The first three of its videos, for their pictures.
    pub first: Vec<Media>,
}

/// A video in a playlist. The same one may be there twice.
#[derive(Clone, Debug, PartialEq, JsObject)]
pub struct PlaylistItem {
    pub id: i64,
    pub media: Media,
}

/// How the user plays a video.
#[derive(Clone, Debug, PartialEq, JsObject)]
#[prop(exact)]
pub struct MediaChoices {
    /// The speed. `null`: the usual one.
    #[prop(nullable)]
    pub rate: Option<f64>,
    /// An id of `Subtitles.find`, or `""` for none. `null`: Kadro chooses.
    #[prop(nullable)]
    pub subtitle: Option<String>,
    /// Seconds the subtitles come later.
    pub subtitle_delay: f64,
    /// The number of its sound in `Player.sounds`. `null`: the usual one.
    #[prop(nullable)]
    pub sound: Option<u32>,
}

/// A video to put on a playlist or to remember.
#[derive(Clone, Debug, PartialEq, JsObject)]
pub struct Known {
    pub place: Place,
    /// What to call it, when it has a better name than its path.
    pub title: Option<String>,
}

/// The videos Kadro knows: the history and the playlists.
#[module]
pub struct Library;

/// Runs `f` with the library, off the interface's thread.
async fn with<T: Send + 'static>(
    f: impl FnOnce(&Core) -> Result<T, Failure> + Send + 'static,
) -> Result<T, JsError> {
    Ok(joined(blocking(move || f(&*core()?)).await)?)
}

fn media(found: Vec<kadro_library::Media>) -> Vec<Media> {
    found.into_iter().map(Media::from).collect()
}

/// Remembers a video, and gives its id.
pub fn known(core: &Core, video: Known) -> Result<kadro_library::Media, Failure> {
    let details = Details { title: video.title };
    Ok(core.library.media_at(&video.place.try_into()?, &details)?)
}

/// Tells the lists of the interface to read again.
pub fn changed(change: impl FnOnce(&mut Changes)) {
    global::<Changes>().update(change);
}

#[module]
impl Library {
    /// What changed, for lists to read again: read it where they are loaded. To be
    /// asked once, when the interface starts.
    pub fn changes(_cx: &mut ModuleCx) -> Signal<Changes> {
        #[cfg(target_os = "android")]
        crate::android::listen();
        global::<Changes>()
    }

    /// What was played, the last first. `search` is looked for in titles.
    pub async fn history(search: String, limit: u32) -> Result<Vec<Media>, JsError> {
        with(move |core| Ok(media(core.library.history(&search, limit)?))).await
    }

    /// What was begun and not finished, the last first.
    pub async fn unfinished(limit: u32) -> Result<Vec<Media>, JsError> {
        with(move |core| Ok(media(core.library.unfinished(limit)?))).await
    }

    /// Whether a video left there would be among them.
    pub fn is_unfinished(position: f64, duration: f64) -> bool {
        resume_at(position, Some(duration)).is_some()
    }

    /// Remembers where a video is. While it plays, now and then.
    pub async fn save_position(id: i64, position: f64, duration: f64) -> Result<(), JsError> {
        with(move |core| Ok(core.library.save_position(id, position, duration)?)).await
    }

    /// Remembers how large the picture of a video is.
    pub async fn save_picture_size(id: i64, width: u32, height: u32) -> Result<(), JsError> {
        with(move |core| Ok(core.library.save_picture_size(id, width, height)?)).await
    }

    /// Remembers how the user plays a video.
    pub async fn save_choices(id: i64, choices: MediaChoices) -> Result<(), JsError> {
        let choices = Choices {
            rate: choices.rate,
            subtitle: choices.subtitle,
            subtitle_delay: choices.subtitle_delay,
            sound: choices.sound,
        };
        with(move |core| Ok(core.library.save_choices(id, &choices)?)).await
    }

    /// Takes a video out of the history.
    pub async fn forget(id: i64) -> Result<(), JsError> {
        with(move |core| {
            let still = core.library.forget(id)?;
            core.pictures.delete(still);
            Ok(())
        })
        .await?;
        changed(|changes| changes.history += 1);
        Ok(())
    }

    /// Empties the history.
    pub async fn forget_all() -> Result<(), JsError> {
        with(|core| {
            let stills = core.library.forget_all()?;
            core.pictures.delete(stills);
            Ok(())
        })
        .await?;
        changed(|changes| changes.history += 1);
        Ok(())
    }

    /// The light of the picture at `path`, for the page around it: the colours of its
    /// left, middle and right third, as `#rrggbb`. `null` where it cannot be read.
    pub async fn light(path: String) -> Option<Vec<String>> {
        blocking(move || light::of(&fs::read(path).ok()?)).await.ok()?
    }

    /// All playlists, the last changed first.
    pub async fn playlists() -> Result<Vec<Playlist>, JsError> {
        with(|core| {
            let lists = core.library.playlists()?.into_iter().map(|list| {
                let items = core.library.playlist_items(list.id)?;
                let first = items.into_iter().take(3);
                Ok(Playlist {
                    id: list.id,
                    name: list.name,
                    count: list.count,
                    duration: list.duration,
                    first: first.map(|item| item.media.into()).collect(),
                })
            });
            lists.collect()
        })
        .await
    }

    /// Makes a playlist, and gives its id.
    pub async fn create_playlist(name: String) -> Result<i64, JsError> {
        let id = with(move |core| Ok(core.library.create_playlist(&name)?)).await?;
        changed(|changes| changes.playlists += 1);
        Ok(id)
    }

    /// Gives a playlist another name.
    pub async fn rename_playlist(id: i64, name: String) -> Result<(), JsError> {
        with(move |core| Ok(core.library.rename_playlist(id, &name)?)).await?;
        changed(|changes| changes.playlists += 1);
        Ok(())
    }

    /// Deletes a playlist. Its videos stay where they are.
    pub async fn delete_playlist(id: i64) -> Result<(), JsError> {
        with(move |core| Ok(core.library.delete_playlist(id)?)).await?;
        changed(|changes| changes.playlists += 1);
        Ok(())
    }

    /// The videos in a playlist, in its order.
    pub async fn playlist_items(id: i64) -> Result<Vec<PlaylistItem>, JsError> {
        with(move |core| {
            let items = core.library.playlist_items(id)?.into_iter();
            let items = items.map(|item| PlaylistItem { id: item.id, media: item.media.into() });
            Ok(items.collect())
        })
        .await
    }

    /// Puts videos at the end of a playlist.
    pub async fn add_to_playlist(id: i64, videos: Vec<Known>) -> Result<(), JsError> {
        with(move |core| {
            let media = videos.into_iter().map(|video| {
                let file = (video.place.kind == PlaceKind::File).then(|| video.place.path.clone());
                let media = known(core, video)?;
                if media.duration.is_none()
                    && let Some(length) = file.and_then(|file| length_of(fs::File::open(file).ok()?))
                {
                    core.library.save_duration(media.id, length)?;
                }
                Ok(media.id)
            });
            let media = media.collect::<Result<Vec<_>, Failure>>()?;
            Ok(core.library.add_to_playlist(id, &media)?)
        })
        .await?;
        changed(|changes| changes.playlists += 1);
        Ok(())
    }

    /// Takes an item off its playlist.
    pub async fn remove_from_playlist(item: i64) -> Result<(), JsError> {
        with(move |core| Ok(core.library.remove_from_playlist(item)?)).await?;
        changed(|changes| changes.playlists += 1);
        Ok(())
    }

    /// Moves an item to be the `index`-th of its playlist.
    pub async fn move_in_playlist(item: i64, index: u32) -> Result<(), JsError> {
        with(move |core| Ok(core.library.move_in_playlist(item, index as usize)?)).await?;
        changed(|changes| changes.playlists += 1);
        Ok(())
    }
}
