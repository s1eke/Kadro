//! What a film is and what decodes it: `Facts.java` asks the system.

use nsh::{
    jni::{
        JNIEnv,
        objects::{JObject, JObjectArray},
    },
    with_env,
};
use nsh_core::prelude::*;

use super::{Jni, class, context, text};
use crate::facts::{Facts, Told};

/// What the film at an address says of itself. It reads the film's beginning
/// and its index.
pub type Film = [Option<String>; 11];

fn film(address: &str) -> Option<Film> {
    let told = with_env(|env| {
        let facts = class(env, "app.kadro.Facts")?;
        let address = env.new_string(address)?;
        let what = "(Landroid/content/Context;Ljava/lang/String;)[Ljava/lang/String;";
        let context = context();
        let args = [(&context).into(), (&address).into()];
        let told = env.call_static_method(facts, "film", what, &args)?.l()?;
        texts(env, told)
    });
    told.ok()?
}

/// What the player that shows `src` says. On the interface's thread.
fn player(src: &str) -> Option<[Option<String>; 4]> {
    let told = with_env(|env| {
        let activity = class(env, "com.longbridge.nsh.Permissions")?;
        let what = "()Landroid/app/Activity;";
        let front = env.call_static_method(activity, "front", what, &[])?.l()?;
        let facts = class(env, "app.kadro.Facts")?;
        let src = env.new_string(src)?;
        let what = "(Landroid/app/Activity;Ljava/lang/String;)[Ljava/lang/String;";
        let args = [(&front).into(), (&src).into()];
        let told = env.call_static_method(facts, "player", what, &args)?.l()?;
        texts(env, told)
    });
    told.ok()?
}

/// `N` texts of Java's. `None` for `null`.
fn texts<const N: usize>(
    env: &mut JNIEnv,
    array: JObject,
) -> Jni<Option<[Option<String>; N]>> {
    if array.is_null() {
        return Ok(None);
    }
    let array = JObjectArray::from(array);
    let mut texts = [const { None }; N];
    for (at, slot) in texts.iter_mut().enumerate() {
        let value = env.get_object_array_element(&array, at as i32)?;
        *slot = text(env, value)?;
    }
    Ok(Some(texts))
}

/// The facts about what a `Video` plays from `src`. The film itself is at
/// `address`, and read once: `film` keeps what it said.
pub async fn of(address: Option<String>, src: String, kept: &OnceFilm) -> Facts {
    let film = match (kept.get(), address) {
        (Some(film), _) => film.clone(),
        (None, None) => None,
        (None, Some(address)) => {
            let film = blocking(move || film(&address)).await.ok().flatten();
            kept.get_or_init(|| film).clone()
        }
    };
    let playing = run_on_main_thread(move || player(&src)).await.ok().flatten();
    let [mime, profile, width, height, frame_rate, transfer, sound, channels, samples, taken, hard] =
        film.unwrap_or_default();
    let [decoder, hardware, shown, lost] = playing.unwrap_or_default();
    // What it would take, until the player says what it took.
    let (decoder, hardware) = match decoder {
        Some(decoder) => (Some(decoder), hardware),
        None => (taken, hard),
    };
    Facts::from(Told {
        picture: [mime, profile, width, height, frame_rate, transfer],
        sound: [sound, channels, samples],
        player: [decoder, hardware, shown, lost],
    })
}

/// Where what a film said is kept.
pub type OnceFilm = std::sync::OnceLock<Option<Film>>;
