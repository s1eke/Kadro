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
use crate::facts::{Film, Work};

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

/// What the player that shows `src` says. On the interface's thread.
fn ask(src: &str) -> Option<Work> {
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
