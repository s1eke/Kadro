//! What a film is and what decodes it: `Facts.java` asks the system.

use nsh::{
    jni::{JNIEnv, objects::JObject},
    with_env,
};
use nsh_core::prelude::*;

use super::{Jni, class, context, list};
use crate::facts::{Film, Work, name_of};

/// What the film at an address says of itself. It reads the film's beginning
/// and its index.
fn read(address: &str) -> Option<Film> {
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

/// Whether this device decodes sound of a format, by the name people call it.
pub fn hears(format: &str) -> bool {
    const TYPES: [&str; 7] = [
        "audio/mp4a-latm",
        "audio/mpeg",
        "audio/mpeg-L2",
        "audio/ac3",
        "audio/eac3",
        "audio/vnd.dts",
        "audio/vnd.dts.hd",
    ];
    let Some(kind) = TYPES.into_iter().find(|kind| name_of(kind) == format) else {
        return false;
    };
    let decoder = with_env(|env| {
        let (facts, kind) = (class(env, "app.kadro.Facts")?, env.new_string(kind)?);
        let what = "(Ljava/lang/String;)Ljava/lang/String;";
        env.call_static_method(facts, "decoder", what, &[(&kind).into()])?
            .l()
            .map(|decoder| !decoder.is_null())
    });
    decoder.unwrap_or(false)
}

/// The activity in front, or `null`.
pub fn front<'a>(env: &mut JNIEnv<'a>) -> Jni<JObject<'a>> {
    let activity = class(env, "com.longbridge.nsh.Permissions")?;
    env.call_static_method(activity, "front", "()Landroid/app/Activity;", &[])?.l()
}

/// What the player that shows `src` says. On the interface's thread.
fn ask(src: &str) -> Option<Work> {
    let told = with_env(|env| {
        let front = front(env)?;
        let facts = class(env, "app.kadro.Facts")?;
        let src = env.new_string(src)?;
        let what = "(Landroid/app/Activity;Ljava/lang/String;)[Ljava/lang/String;";
        let args = [(&front).into(), (&src).into()];
        let told = env.call_static_method(facts, "work", what, &args)?.l()?;
        texts(env, told)
    });
    told.ok()?
}

/// `N` texts of Java's. `None` for `null`.
fn texts<const N: usize>(env: &mut JNIEnv, array: JObject) -> Jni<Option<[Option<String>; N]>> {
    Ok(list(env, array)?.and_then(|texts| texts.try_into().ok()))
}

/// Where what a film said is kept.
pub type OnceFilm = std::sync::OnceLock<Option<Film>>;

/// What the system says of the film at `address`. It is read once: `kept`
/// keeps what it said.
pub async fn film(address: Option<String>, kept: &OnceFilm) -> Option<Film> {
    if let Some(film) = kept.get() {
        return film.clone();
    }
    let address = address?;
    let film = blocking(move || read(&address)).await.ok().flatten();
    kept.get_or_init(|| film).clone()
}

/// What the player that shows `src` says of its work, if it is one.
pub async fn work(src: String) -> Option<Work> {
    run_on_main_thread(move || ask(&src)).await.ok().flatten()
}
