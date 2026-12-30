//! The sounds of a film, and the choice between them: `Sounds.java` asks the
//! system.

use std::sync::OnceLock;

use kadro_stream::index::tracks;
use nsh::{jni::JNIEnv, with_env};
use nsh_core::prelude::*;

use super::{Jni, class, context, facts::front, list};
use crate::{
    facts::name_of,
    player::{arrived, awaits},
    sounds::Told,
};

/// Where what a film said of its sounds is kept.
pub type OnceSounds = OnceLock<Vec<Told>>;

/// What the system says of the sounds of the film at an address.
fn read(address: &str) -> Option<Vec<Told>> {
    let told = with_env(|env| {
        let sounds = class(env, "app.kadro.Sounds")?;
        let address = env.new_string(address)?;
        let what = "(Landroid/content/Context;Ljava/lang/String;)[Ljava/lang/String;";
        let context = context();
        let args = [(&context).into(), (&address).into()];
        let told = env.call_static_method(sounds, "of", what, &args)?.l()?;
        list(env, told)
    });
    let texts = told.ok()??;
    let (sounds, _) = texts.as_chunks();
    let number = |text: &Option<String>| text.as_ref().and_then(|text| text.parse().ok());
    let sound = |[mime, channels, samples, language, decoder]: &[Option<String>; 5]| Told {
        codec: mime.as_deref().map(name_of).unwrap_or_default(),
        channels: number(channels),
        sample_rate: number(samples),
        language: language.as_deref().and_then(tracks::language),
        title: None,
        playable: decoder.is_some(),
        on: false,
    };
    Some(sounds.iter().map(sound).collect())
}

/// The sounds of the film at `address`, which are read once, and the one that
/// the player that shows `src` plays, which has the number `id`.
pub async fn of(id: u32, address: Option<String>, src: String, kept: &OnceSounds) -> Vec<Told> {
    let mut sounds = match (kept.get(), address) {
        (Some(sounds), _) => sounds.clone(),
        (None, None) => return Vec::new(),
        (None, Some(address)) => {
            let read = blocking(move || read(&address)).await.ok().flatten();
            kept.get_or_init(|| read.unwrap_or_default()).clone()
        }
    };
    arrived(id).await;
    if let Some(sound) = playing(id, src).await.and_then(|number| sounds.get_mut(number)) {
        sound.on = true;
    }
    sounds
}

/// The one of them that the player that shows `src` plays, when they were
/// read: of a film with a single sound they are not.
pub async fn heard(id: u32, src: String, kept: &OnceSounds) -> Option<Told> {
    let sounds = kept.get().filter(|sounds| !sounds.is_empty())?;
    sounds.get(playing(id, src).await?).cloned()
}

/// The number of the sound that the player that shows `src` plays. It is not known while
/// that is on its way to a place that is not here.
pub async fn playing(id: u32, src: String) -> Option<usize> {
    if awaits(id) {
        return None;
    }
    run_on_main_thread(move || ask(&src)).await.ok().flatten()
}

/// The same, on the interface's thread.
fn ask(src: &str) -> Option<usize> {
    let number = with_env(|env| {
        let (sounds, front, src) = (class(env, "app.kadro.Sounds")?, front(env)?, env.new_string(src)?);
        let what = "(Landroid/app/Activity;Ljava/lang/String;)I";
        env.call_static_method(sounds, "playing", what, &[(&front).into(), (&src).into()])?.i()
    });
    usize::try_from(number.ok()?).ok()
}

/// Has the player that shows `src` play its sound with this number. Whether it
/// does.
pub async fn choose(src: String, number: usize) -> bool {
    let choose = move |env: &mut JNIEnv| -> Jni<bool> {
        let (sounds, front, src) = (class(env, "app.kadro.Sounds")?, front(env)?, env.new_string(src)?);
        let what = "(Landroid/app/Activity;Ljava/lang/String;I)Z";
        let args = [(&front).into(), (&src).into(), (number as i32).into()];
        env.call_static_method(sounds, "choose", what, &args)?.z()
    };
    let chosen = run_on_main_thread(move || with_env(choose).unwrap_or_default());
    chosen.await.unwrap_or_default()
}
