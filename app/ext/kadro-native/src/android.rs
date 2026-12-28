//! What Kadro asks of Android itself: the videos on the device, files the user
//! chooses or opens with Kadro, and pictures out of videos.
//!
//! A video is known by its path where Kadro may read that, so that one opened
//! from another app is the same as the one in its folder. Others are known by
//! their `content:` address.

pub mod facts;
pub mod films;
pub mod shown;
pub mod sounds;

use std::{
    fmt,
    fs::{self, File},
    io,
    path::{Path, PathBuf},
    pin::Pin,
};

use nsh::{
    activity::{self, ActivityError, ActivityResult},
    jni::{
        JNIEnv,
        errors::{Error, Result as Jni},
        objects::{GlobalRef, JByteArray, JClass, JObject, JObjectArray, JString},
    },
    permissions::{self, Permission},
    with_env,
};
use nsh_core::prelude::*;
use percent_encoding::percent_decode_str;
use url::Url;

use self::films::{Stopper, Wrapped};
use crate::{
    browser::{Asking, DeviceVideos, FolderUse, UsualFolder, entry_of_file, known},
    core::core,
    stills,
    system::{Levels, joined},
    values::{Entry, Failure, Place},
};

/// The system's own list of videos.
const VIDEOS: &str = "content://media/external/video/media";
const PICTURES: &str = "content://media/external/images/media";

/// `Intent.FLAG_GRANT_READ_URI_PERMISSION`.
const READ: i32 = 0x01;
/// `Intent.FLAG_GRANT_PERSISTABLE_URI_PERMISSION`.
const FOR_GOOD: i32 = 0x40;

const ALL_VIDEOS: &str = "android.permission.READ_MEDIA_VIDEO";
const CHOSEN_VIDEOS: &str = "android.permission.READ_MEDIA_VISUAL_USER_SELECTED";
const READ_STORAGE: &str = "android.permission.READ_EXTERNAL_STORAGE";
const WRITE_STORAGE: &str = "android.permission.WRITE_EXTERNAL_STORAGE";

/// What a chooser offers. Providers that do not know a type call it
/// `application/octet-stream`, `.mkv` more often than not.
const TYPES: &[&str] = &[
    "video/*",
    "application/x-matroska",
    "application/mxf",
    "application/vnd.rn-realmedia",
    "application/vnd.rn-realmedia-vbr",
    "application/octet-stream",
];

impl From<Error> for Failure {
    /// Java threw: NSH wrote it to the log.
    fn from(error: Error) -> Self {
        Failure::new("system", error)
    }
}

// Calling Java

/// The app, which is a `Context`.
fn context() -> JObject<'static> {
    // SAFETY: a global reference that NSH keeps for the life of the process.
    unsafe { JObject::from_raw(ndk_context::android_context().context().cast()) }
}

/// The API level: 34 is Android 14.
fn version() -> i32 {
    let asked = with_env(|env| {
        env.get_static_field("android/os/Build$VERSION", "SDK_INT", "I")?.i()
    });
    asked.unwrap_or_default()
}

fn resolver<'a>(env: &mut JNIEnv<'a>) -> Jni<JObject<'a>> {
    let what = "()Landroid/content/ContentResolver;";
    env.call_method(context(), "getContentResolver", what, &[])?.l()
}

/// A class of the app's. A thread of Rust's finds the system's only.
fn class<'a>(env: &mut JNIEnv<'a>, name: &str) -> Jni<JClass<'a>> {
    let what = "()Ljava/lang/ClassLoader;";
    let loader = env.call_method(context(), "getClassLoader", what, &[])?.l()?;
    let name = env.new_string(name)?;
    let what = "(Ljava/lang/String;)Ljava/lang/Class;";
    Ok(env.call_method(&loader, "loadClass", what, &[(&name).into()])?.l()?.into())
}

/// An address as a `Uri`.
fn parse<'a>(env: &mut JNIEnv<'a>, address: &str) -> Jni<JObject<'a>> {
    let address = env.new_string(address)?;
    let what = "(Ljava/lang/String;)Landroid/net/Uri;";
    env.call_static_method("android/net/Uri", "parse", what, &[(&address).into()])?.l()
}

fn strings<'a>(env: &mut JNIEnv<'a>, texts: &[&str]) -> Jni<JObjectArray<'a>> {
    let array = env.new_object_array(texts.len() as i32, "java/lang/String", JObject::null())?;
    for (i, text) in texts.iter().enumerate() {
        let text = env.new_string(text)?;
        env.set_object_array_element(&array, i as i32, &text)?;
        env.delete_local_ref(text)?;
    }
    Ok(array)
}

/// What a `String` says. `None` for `null`.
fn text(env: &mut JNIEnv, value: JObject) -> Jni<Option<String>> {
    if value.is_null() {
        return Ok(None);
    }
    let value = JString::from(value);
    Ok(Some(env.get_string(&value)?.into()))
}

/// Java's `String[]`. `None` for `null`.
fn list(env: &mut JNIEnv, array: JObject) -> Jni<Option<Vec<Option<String>>>> {
    if array.is_null() {
        return Ok(None);
    }
    let array = JObjectArray::from(array);
    let count = env.get_array_length(&array)?;
    let mut texts = Vec::with_capacity(count as usize);
    for at in 0..count {
        let value = env.get_object_array_element(&array, at)?;
        texts.push(text(env, value)?);
    }
    Ok(Some(texts))
}

/// What `toString` says. `None` for `null`.
fn string_of(env: &mut JNIEnv, value: &JObject) -> Jni<Option<String>> {
    if value.is_null() {
        return Ok(None);
    }
    let said = env.call_method(value, "toString", "()Ljava/lang/String;", &[])?.l()?;
    text(env, said)
}

type Row = Vec<Option<String>>;

/// Reads `columns` of the rows at an address, those where `filter`'s
/// condition holds for its value. A column that is not there is `None`.
fn query(
    address: &str,
    columns: &[&str],
    filter: Option<(&str, &str)>,
    order: Option<&str>,
) -> Jni<Vec<Row>> {
    with_env(|env| {
        let address = parse(env, address)?;
        let wanted = strings(env, columns)?;
        let (condition, values) = match filter {
            Some((condition, value)) => {
                (env.new_string(condition)?.into(), strings(env, &[value])?.into())
            }
            None => (JObject::null(), JObject::null()),
        };
        let order = match order {
            Some(order) => env.new_string(order)?.into(),
            None => JObject::null(),
        };
        let resolver = resolver(env)?;
        let what = "(Landroid/net/Uri;[Ljava/lang/String;Ljava/lang/String;\
                    [Ljava/lang/String;Ljava/lang/String;)Landroid/database/Cursor;";
        let given = [
            (&address).into(),
            (&wanted).into(),
            (&condition).into(),
            (&values).into(),
            (&order).into(),
        ];
        let cursor = env.call_method(&resolver, "query", what, &given)?.l()?;
        if cursor.is_null() {
            return Ok(Vec::new());
        }
        let read = rows(env, &cursor, columns);
        // Nothing can be called while an exception is on its way.
        if read.is_err() && env.exception_check()? {
            env.exception_describe()?;
            env.exception_clear()?;
        }
        env.call_method(&cursor, "close", "()V", &[])?;
        read
    })
}

fn rows(env: &mut JNIEnv, cursor: &JObject, columns: &[&str]) -> Jni<Vec<Row>> {
    let mut places = Vec::with_capacity(columns.len());
    for column in columns {
        let column = env.new_string(column)?;
        let what = "(Ljava/lang/String;)I";
        places.push(env.call_method(cursor, "getColumnIndex", what, &[(&column).into()])?.i()?);
    }
    let mut rows = Vec::new();
    while env.call_method(cursor, "moveToNext", "()Z", &[])?.z()? {
        let row = env.with_local_frame(16, |env| {
            let values = places.iter().map(|&place| {
                if place < 0 {
                    return Ok(None);
                }
                let what = "(I)Ljava/lang/String;";
                let value = env.call_method(cursor, "getString", what, &[place.into()])?.l()?;
                text(env, value)
            });
            values.collect::<Jni<Row>>()
        })?;
        rows.push(row);
    }
    Ok(rows)
}

/// The first column of the first row at an address.
fn value(address: &str, column: &str, filter: Option<(&str, &str)>) -> Option<String> {
    query(address, &[column], filter, None).ok()?.into_iter().next()?.into_iter().next()?
}

// What the user allows

/// Whether Kadro may read every file. `None` on Android 10, which has no such
/// permission.
pub fn all_files() -> Option<bool> {
    match version() {
        ..29 => Some(permissions::state(READ_STORAGE) == Ok(Permission::Granted)),
        29 => None,
        30.. => {
            let asked = with_env(|env| {
                let class = "android/os/Environment";
                env.call_static_method(class, "isExternalStorageManager", "()Z", &[])?.z()
            });
            Some(asked.unwrap_or(false))
        }
    }
}

/// Leads the user to where they allow that. Tells whether they did.
pub async fn ask_all_files() -> Result<bool, Failure> {
    if version() < 30 {
        let answer = permissions::request(&[READ_STORAGE]).await;
        return Ok(answer.is_ok_and(|answer| answer == [Permission::Granted]));
    }
    let started = with_env(|env| {
        let name = env.call_method(context(), "getPackageName", "()Ljava/lang/String;", &[])?.l()?;
        let name = text(env, name)?.unwrap_or_default();
        let app = parse(env, &format!("package:{name}"))?;
        let page = "android.settings.MANAGE_APP_ALL_FILES_ACCESS_PERMISSION";
        let intent = intent(env, page)?;
        let what = "(Landroid/net/Uri;)Landroid/content/Intent;";
        env.call_method(&intent, "setData", what, &[(&app).into()])?;
        Ok(begin(env, &intent))
    })?;
    // It comes back without an answer, whatever the user did there.
    started.await.map_err(|error| Failure::new("unavailable", error))?;
    Ok(all_files() == Some(true))
}

/// How much of the device's videos the user lets Kadro see.
#[derive(PartialEq)]
enum Sight {
    Nothing,
    /// Those they chose, from Android 14 on.
    Some,
    All,
}

async fn sight(asking: Asking) -> Result<Sight, Failure> {
    if all_files() == Some(true) {
        return Ok(Sight::All);
    }
    let names: &[&str] = match version() {
        ..33 => &[READ_STORAGE],
        33 => &[ALL_VIDEOS],
        34.. => &[ALL_VIDEOS, CHOSEN_VIDEOS],
    };
    let seen = |states: Vec<Permission>| match states[..] {
        [Permission::Granted, ..] => Sight::All,
        [_, Permission::Granted] => Sight::Some,
        _ => Sight::Nothing,
    };
    let unknown = |error| Failure::new("denied", error);
    let now = seen(permissions::states(names).map_err(unknown)?);
    let ask = match asking {
        Asking::Never => false,
        Asking::Needed => now == Sight::Nothing,
        Asking::Again => now != Sight::All,
    };
    if !ask {
        return Ok(now);
    }
    Ok(seen(permissions::request(names).await.map_err(unknown)?))
}

// How loud, and how light

/// `AudioManager.STREAM_MUSIC`.
const MEDIA: i32 = 3;

fn audio<'a>(env: &mut JNIEnv<'a>) -> Jni<JObject<'a>> {
    let name = env.new_string("audio")?;
    let what = "(Ljava/lang/String;)Ljava/lang/Object;";
    env.call_method(context(), "getSystemService", what, &[(&name).into()])?.l()
}

/// The volume counts in steps, 15 on most phones.
fn steps(env: &mut JNIEnv, audio: &JObject) -> Jni<f64> {
    let most = env.call_method(audio, "getStreamMaxVolume", "(I)I", &[MEDIA.into()])?.i()?;
    Ok(f64::from(most.max(1)))
}

pub fn levels() -> Levels {
    let volume = with_env(|env| {
        let audio = audio(env)?;
        let now = env.call_method(&audio, "getStreamVolume", "(I)I", &[MEDIA.into()])?.i()?;
        Ok(f64::from(now) / steps(env, &audio)?)
    });
    let light = with_env(|env| {
        let (resolver, name) = (resolver(env)?, env.new_string("screen_brightness")?);
        let what = "(Landroid/content/ContentResolver;Ljava/lang/String;I)I";
        let args = [(&resolver).into(), (&name).into(), 128.into()];
        env.call_static_method("android/provider/Settings$System", "getInt", what, &args)?.i()
    });
    Levels {
        volume: volume.ok(),
        // The system counts what the lamp gives off; eyes see its square root.
        light: light.ok().map(|light| (f64::from(light) / 255.0).clamp(0.0, 1.0).sqrt()),
    }
}

pub fn set_volume(volume: f64) {
    let set = with_env(|env| {
        let audio = audio(env)?;
        let step = (volume.clamp(0.0, 1.0) * steps(env, &audio)?).round() as i32;
        let args = [MEDIA.into(), step.into(), 0.into()];
        env.call_method(&audio, "setStreamVolume", "(III)V", &args)?;
        Ok(())
    });
    if set.is_err() {
        log::warn!("the volume stays as it is");
    }
}

/// Sets how light the window makes the screen. Runs on the interface's thread.
pub fn set_light(light: Option<f64>) {
    // `BRIGHTNESS_OVERRIDE_NONE`; and at 0 some screens go dark altogether.
    let light = light.map_or(-1.0, |light| (light * light).clamp(0.005, 1.0)) as f32;
    let set = with_env(|env| {
        let what = "()Landroid/app/Activity;";
        let activity = class(env, "com.longbridge.nsh.Permissions")?;
        let activity = env.call_static_method(activity, "front", what, &[])?.l()?;
        if activity.is_null() {
            return Ok(());
        }
        let window = env.call_method(&activity, "getWindow", "()Landroid/view/Window;", &[])?.l()?;
        let what = "()Landroid/view/WindowManager$LayoutParams;";
        let look = env.call_method(&window, "getAttributes", what, &[])?.l()?;
        env.set_field(&look, "screenBrightness", "F", light.into())?;
        let what = "(Landroid/view/WindowManager$LayoutParams;)V";
        env.call_method(&window, "setAttributes", what, &[(&look).into()])?;
        Ok(())
    });
    if set.is_err() {
        log::warn!("the screen stays as light as it is");
    }
}

// The videos on the device

/// Every video the system knows of, in the order of their names.
pub async fn videos(asking: Asking) -> Result<DeviceVideos, Failure> {
    let sight = sight(asking).await?;
    if sight == Sight::Nothing {
        return Err(Failure::new("denied", "the user does not let Kadro see the videos"));
    }
    let entries = joined(blocking(|| known(&*core()?, all_videos()?)).await)?;
    Ok(DeviceVideos {
        entries,
        partly: sight == Sight::Some,
    })
}

/// Asks the user for their videos if the one at `path` cannot be read without.
pub async fn ask_to_read(path: &Path) -> Result<(), Failure> {
    let refused = async || {
        let path = path.to_owned();
        let refused = blocking(move || {
            let kind = File::open(&path).err().map(|error| error.kind());
            kind == Some(io::ErrorKind::PermissionDenied) && address_of(&path).is_none()
        });
        refused.await.unwrap_or(false)
    };
    // Those who chose some of their videos may add this one.
    if refused().await && sight(Asking::Again).await? != Sight::All && refused().await {
        return Err(Failure::new("denied", "the user does not let Kadro read it"));
    }
    Ok(())
}

fn all_videos() -> Jni<Vec<Entry>> {
    let columns = ["_data", "_id", "_display_name", "_size", "date_modified", "duration"];
    let rows = query(VIDEOS, &columns, None, None)?;
    let entries = rows.into_iter().filter_map(|row| {
        let [path, id, name, size, modified, duration] = row.try_into().ok()?;
        let number = |text: Option<String>| text?.parse::<f64>().ok();
        let place = match path {
            Some(path) => Place::file(path),
            None => Place::address(format!("{VIDEOS}/{}", id?)),
        };
        Some(Entry {
            name: name.or_else(|| name_in(&place.path))?,
            place,
            folder: false,
            size: number(size),
            modified: number(modified).map(|seconds| seconds * 1000.0),
            duration: number(duration).map(|ms| ms / 1000.0).filter(|length| *length > 0.0),
            media: None,
        })
    });
    let mut entries: Vec<Entry> = entries.collect();
    entries.sort_by(|a, b| kadro_files::compare(&a.name, &b.name));
    Ok(entries)
}

/// The address of a video that may not be read by its path: on Android 10
/// that is every one.
pub fn address_of(path: &Path) -> Option<String> {
    let id = value(VIDEOS, "_id", Some(("_data = ?", path.to_str()?)))?;
    Some(format!("{VIDEOS}/{id}"))
}

/// The folders of the device, for an app that may read every file.
pub fn folders() -> Vec<UsualFolder> {
    if all_files() != Some(true) {
        return Vec::new();
    }
    let Some(storage) = storage() else {
        return Vec::new();
    };
    let own = [
        (FolderUse::Videos, storage.join("Movies")),
        (FolderUse::Downloads, storage.join("Download")),
        (FolderUse::Storage, storage),
    ];
    let cards = cards().unwrap_or_default().into_iter().map(|card| (FolderUse::Card, card));
    let there = own.into_iter().chain(cards).filter(|(_, path)| path.is_dir());
    let folders = there.filter_map(|(usage, path)| {
        Some(UsualFolder {
            usage,
            place: Place::file(path.to_str()?),
        })
    });
    folders.collect()
}

/// Where the user's own files are: `/storage/emulated/0`.
fn storage() -> Option<PathBuf> {
    let asked = with_env(|env| {
        let (class, what) = ("android/os/Environment", "()Ljava/io/File;");
        let folder = env.call_static_method(class, "getExternalStorageDirectory", what, &[])?.l()?;
        string_of(env, &folder)
    });
    Some(asked.ok()??.into())
}

/// What a folder lies in that nobody calls a folder: the device's storage,
/// or where the cards are.
pub fn top_of(folder: &Path) -> Option<PathBuf> {
    let tops = storage().into_iter().chain([PathBuf::from("/storage")]);
    tops.into_iter().find(|top| folder.starts_with(top))
}

/// The cards and drives that are in the device.
fn cards() -> Jni<Vec<PathBuf>> {
    with_env(|env| {
        let what = "(Ljava/lang/String;)[Ljava/io/File;";
        let nothing = JObject::null();
        let folders = env.call_method(context(), "getExternalFilesDirs", what, &[(&nothing).into()])?;
        let folders = JObjectArray::from(folders.l()?);
        let mut cards = Vec::new();
        // The first is the device's own storage.
        for i in 1..env.get_array_length(&folders)? {
            let folder = env.get_object_array_element(&folders, i)?;
            // Of a card that is just being taken out there is none.
            let Some(folder) = string_of(env, &folder)? else {
                continue;
            };
            if let Some((card, _)) = folder.split_once("/Android/") {
                cards.push(card.into());
            }
        }
        Ok(cards)
    })
}

// Files from other apps

type Started = Pin<Box<dyn Future<Output = Result<ActivityResult, ActivityError>> + Send>>;

fn intent<'a>(env: &mut JNIEnv<'a>, action: &str) -> Jni<JObject<'a>> {
    let action = env.new_string(action)?;
    env.new_object("android/content/Intent", "(Ljava/lang/String;)V", &[(&action).into()])
}

fn begin(env: &mut JNIEnv, intent: &JObject) -> Started {
    Box::pin(activity::start_for_result(env, intent))
}

/// Lets the user choose videos wherever the system finds files: cards, drives,
/// and what other apps offer.
pub async fn choose() -> Result<Vec<Entry>, Failure> {
    let started = with_env(|env| {
        let intent = intent(env, "android.intent.action.OPEN_DOCUMENT")?;
        let to_intent = |arguments: &str| format!("({arguments})Landroid/content/Intent;");
        let one = to_intent("Ljava/lang/String;");
        for (call, value) in [
            ("addCategory", "android.intent.category.OPENABLE"),
            ("setType", "*/*"),
        ] {
            let value = env.new_string(value)?;
            env.call_method(&intent, call, &one, &[(&value).into()])?;
        }
        let (name, types) = (env.new_string("android.intent.extra.MIME_TYPES")?, strings(env, TYPES)?);
        let what = to_intent("Ljava/lang/String;[Ljava/lang/String;");
        env.call_method(&intent, "putExtra", what, &[(&name).into(), (&types).into()])?;
        let name = env.new_string("android.intent.extra.ALLOW_MULTIPLE")?;
        let what = to_intent("Ljava/lang/String;Z");
        env.call_method(&intent, "putExtra", what, &[(&name).into(), true.into()])?;
        env.call_method(&intent, "addFlags", to_intent("I"), &[(READ | FOR_GOOD).into()])?;
        Ok(begin(env, &intent))
    })?;
    let answer = started.await.map_err(|error| Failure::new("unavailable", error))?;
    let Some(chosen) = answer.data.filter(|_| answer.code == activity::RESULT_OK) else {
        return Ok(Vec::new());
    };
    let entries = blocking(move || {
        let addresses = with_env(|env| addresses(env, &chosen))?;
        for address in &addresses {
            // A provider may not allow it: then it plays this once.
            let _ = with_env(|env| {
                let (address, resolver) = (parse(env, address)?, resolver(env)?);
                let what = "(Landroid/net/Uri;I)V";
                let given = [(&address).into(), READ.into()];
                env.call_method(&resolver, "takePersistableUriPermission", what, &given)?;
                Ok(())
            });
        }
        known(&*core()?, addresses.into_iter().filter_map(entry_of).collect())
    });
    joined(entries.await)
}

/// The addresses an `Intent` carries.
fn addresses(env: &mut JNIEnv, intent: &JObject) -> Jni<Vec<String>> {
    let mut found = Vec::new();
    let clip = env.call_method(intent, "getClipData", "()Landroid/content/ClipData;", &[])?.l()?;
    if !clip.is_null() {
        for i in 0..env.call_method(&clip, "getItemCount", "()I", &[])?.i()? {
            found.extend(env.with_local_frame(8, |env| {
                let what = "(I)Landroid/content/ClipData$Item;";
                let item = env.call_method(&clip, "getItemAt", what, &[i.into()])?.l()?;
                let address = env.call_method(&item, "getUri", "()Landroid/net/Uri;", &[])?.l()?;
                string_of(env, &address)
            })?);
        }
    }
    if found.is_empty() {
        let address = env.call_method(intent, "getData", "()Landroid/net/Uri;", &[])?.l()?;
        found.extend(string_of(env, &address)?);
    }
    Ok(found)
}

/// What other apps opened with Kadro, or shared to it, since the last call
/// (`OpenActivity.java`).
pub fn handed_over() -> Result<Vec<Entry>, Failure> {
    let addresses = with_env(|env| {
        let activity = class(env, "app.kadro.OpenActivity")?;
        let taken = env.call_static_method(activity, "take", "()[Ljava/lang/String;", &[])?;
        let taken = JObjectArray::from(taken.l()?);
        let mut addresses = Vec::new();
        for i in 0..env.get_array_length(&taken)? {
            let address = env.get_object_array_element(&taken, i)?;
            addresses.extend(text(env, address)?);
        }
        Ok(addresses)
    })?;
    known(&*core()?, addresses.into_iter().filter_map(entry_of).collect())
}

/// A video at an address another app gave.
fn entry_of(address: String) -> Option<Entry> {
    if !address.starts_with("content:") {
        let name = name_in(&address).unwrap_or_else(|| address.clone());
        return Some(entry_at(address, name, None));
    }
    if let Some(path) = path_of(&address) {
        return Some(entry_of_file(kadro_files::read(&path)?));
    }
    let row = query(&address, &["_display_name", "_size"], None, None).ok()?;
    let mut row = row.into_iter().next().unwrap_or_default().into_iter().flatten();
    let name = row.next().or_else(|| name_in(&address))?;
    let size = row.next().and_then(|size| size.parse().ok());
    Some(entry_at(address, name, size))
}

fn entry_at(address: String, name: String, size: Option<f64>) -> Entry {
    Entry {
        name,
        place: Place::address(address),
        folder: false,
        size,
        modified: None,
        duration: None,
        media: None,
    }
}

/// The last part of a path or an address.
fn name_in(address: &str) -> Option<String> {
    let path = address.split(['?', '#']).next()?;
    let last = path.trim_end_matches('/').rsplit('/').next()?;
    Some(percent_decode_str(last).decode_utf8_lossy().into_owned())
}

/// The path of the file behind a `content:` address, if Kadro may read it.
fn path_of(address: &str) -> Option<PathBuf> {
    let url = Url::parse(address).ok()?;
    let id = name_in(address)?;
    let path: PathBuf = match (url.host_str()?, id.split_once(':')) {
        // `primary:Movies/Film.mkv`, or a card's name in place of `primary`.
        ("com.android.externalstorage.documents", Some(("primary", path))) => storage()?.join(path),
        ("com.android.externalstorage.documents", Some((card, path))) => {
            Path::new("/storage").join(card).join(path)
        }
        ("com.android.providers.media.documents", Some((_, id))) => {
            value(&format!("{VIDEOS}/{id}"), "_data", None)?.into()
        }
        ("com.android.providers.downloads.documents", Some(("raw", path))) => path.into(),
        ("com.android.providers.downloads.documents", Some((_, id))) => {
            value(&format!("{VIDEOS}/{id}"), "_data", None)?.into()
        }
        ("media", _) => value(address, "_data", None)?.into(),
        _ => return None,
    };
    File::open(&path).is_ok().then_some(path)
}

// Pictures

/// Saves a picture among the user's, where their gallery shows it.
pub async fn save_picture(name: String, picture: Vec<u8>) -> Result<String, Failure> {
    let old = version() < 29;
    if old {
        let answer = permissions::request(&[WRITE_STORAGE]).await;
        if !answer.is_ok_and(|answer| answer == [Permission::Granted]) {
            return Err(Failure::new("capture", "no permission to write"));
        }
    }
    let saved = blocking(move || match old {
        true => write_picture(&name, &picture),
        false => {
            let saved = with_env(|env| insert_picture(env, &name, &picture));
            saved.map_err(|error| Failure::new("capture", error))
        }
    });
    joined(saved.await)
}

/// Before Android 10 pictures are files like others.
fn write_picture(name: &str, picture: &[u8]) -> Result<String, Failure> {
    let storage = storage().ok_or_else(|| Failure::new("capture", "no storage"))?;
    let folder = storage.join("Pictures/Kadro");
    fs::create_dir_all(&folder)?;
    let path = folder.join(name);
    fs::write(&path, picture)?;
    let path = path.to_string_lossy().into_owned();
    // The gallery looks for new ones only when it is told to.
    with_env(|env| {
        let (app, paths, nothing) = (context(), strings(env, &[&path])?, JObject::null());
        let what = "(Landroid/content/Context;[Ljava/lang/String;[Ljava/lang/String;\
                    Landroid/media/MediaScannerConnection$OnScanCompletedListener;)V";
        let given = [
            (&app).into(),
            (&paths).into(),
            (&nothing).into(),
            (&nothing).into(),
        ];
        env.call_static_method("android/media/MediaScannerConnection", "scanFile", what, &given)?;
        Ok(())
    })?;
    Ok(path)
}

fn insert_picture(env: &mut JNIEnv, name: &str, picture: &[u8]) -> Jni<String> {
    let values = env.new_object("android/content/ContentValues", "()V", &[])?;
    for (column, value) in [
        ("_display_name", name),
        ("mime_type", "image/jpeg"),
        ("relative_path", "Pictures/Kadro"),
    ] {
        let (column, value) = (env.new_string(column)?, env.new_string(value)?);
        let what = "(Ljava/lang/String;Ljava/lang/String;)V";
        env.call_method(&values, "put", what, &[(&column).into(), (&value).into()])?;
    }
    let (resolver, pictures) = (resolver(env)?, parse(env, PICTURES)?);
    let what = "(Landroid/net/Uri;Landroid/content/ContentValues;)Landroid/net/Uri;";
    let given = [(&pictures).into(), (&values).into()];
    let made = env.call_method(&resolver, "insert", what, &given)?.l()?;
    let what = "(Landroid/net/Uri;)Ljava/io/OutputStream;";
    let stream = env.call_method(&resolver, "openOutputStream", what, &[(&made).into()])?.l()?;
    let picture = env.byte_array_from_slice(picture)?;
    env.call_method(&stream, "write", "([B)V", &[(&picture).into()])?;
    env.call_method(&stream, "close", "()V", &[])?;
    Ok(string_of(env, &made)?.unwrap_or_default())
}

/// Why there is no picture.
#[derive(Debug)]
pub enum NoStill {
    /// The system cannot open or decode the video.
    Refused(Error),
    /// There is none at that place, or in the whole file.
    Nothing,
}

impl fmt::Display for NoStill {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            NoStill::Refused(error) => write!(f, "{error}"),
            NoStill::Nothing => write!(f, "there is no picture in it"),
        }
    }
}

/// A video opened to take pictures out of it. Its methods wait for the
/// decoder.
pub struct Stills {
    /// A `MediaMetadataRetriever`.
    retriever: GlobalRef,
    width: Option<u32>,
    /// In seconds.
    duration: Option<f64>,
    /// What it reads, if not the video itself.
    _wrapped: Option<Wrapped>,
    stopper: Stopper,
}

impl Stills {
    /// Opens the video at `address`. Its pictures are `width` wide, or as
    /// large as the video when `None`.
    pub fn open(address: &str, width: Option<u32>) -> Result<Self, NoStill> {
        let wrapped = Wrapped::of(address);
        let stopper = Stopper::default();
        let address = &stopper.of(wrapped.as_ref().map_or(address, |film| &film.look));
        let opened = with_env(|env| {
            let class = "android/media/MediaMetadataRetriever";
            let retriever = env.new_object(class, "()V", &[])?;
            // Frees the decoder whatever happens from here on.
            let mut stills = Stills {
                retriever: env.new_global_ref(&retriever)?,
                width,
                duration: None,
                _wrapped: wrapped,
                stopper,
            };
            if address.starts_with("http") {
                let address = env.new_string(address)?;
                let headers = env.new_object("java/util/HashMap", "()V", &[])?;
                let what = "(Ljava/lang/String;Ljava/util/Map;)V";
                let given = [(&address).into(), (&headers).into()];
                env.call_method(&retriever, "setDataSource", what, &given)?;
            } else {
                let (app, address) = (context(), parse(env, address)?);
                let what = "(Landroid/content/Context;Landroid/net/Uri;)V";
                let given = [(&app).into(), (&address).into()];
                env.call_method(&retriever, "setDataSource", what, &given)?;
            }
            // `METADATA_KEY_DURATION`, in milliseconds.
            let what = "(I)Ljava/lang/String;";
            let length = env.call_method(&retriever, "extractMetadata", what, &[9.into()])?.l()?;
            let length = text(env, length)?.and_then(|ms| ms.parse::<f64>().ok());
            stills.duration = length.map(|ms| ms / 1000.0).filter(|length| *length > 0.0);
            Ok(stills)
        });
        opened.map_err(NoStill::Refused)
    }

    /// What has it give up the picture it takes, from another thread.
    pub fn stopper(&self) -> Stopper {
        self.stopper.clone()
    }

    /// The picture at `time`, as a JPEG: that of the keyframe before it, or
    /// the very one when `exact`, which takes longer.
    pub fn at(&self, time: f64, exact: bool) -> Result<Vec<u8>, NoStill> {
        // `OPTION_CLOSEST`, `OPTION_PREVIOUS_SYNC`.
        let how = if exact { 3 } else { 0 };
        let at = (time.max(0.0) * 1e6) as i64;
        let quality = if self.width.is_some() { 82 } else { 95 };
        let taken = with_env(|env| {
            let picture = match self.width.filter(|_| version() >= 27) {
                Some(width) => {
                    // It fits the picture into this, and keeps its shape.
                    let width = width as i32;
                    let given = [at.into(), how.into(), width.into(), (4 * width).into()];
                    let what = "(JIII)Landroid/graphics/Bitmap;";
                    env.call_method(&self.retriever, "getScaledFrameAtTime", what, &given)?.l()?
                }
                None => {
                    let what = "(JI)Landroid/graphics/Bitmap;";
                    let given = [at.into(), how.into()];
                    env.call_method(&self.retriever, "getFrameAtTime", what, &given)?.l()?
                }
            };
            match picture.is_null() {
                true => Ok(None),
                false => jpeg_of(env, &picture, quality).map(Some),
            }
        });
        taken.map_err(NoStill::Refused)?.ok_or(NoStill::Nothing)
    }

    /// A picture that says something about the video: not the black or the
    /// logos most begin with.
    pub fn telling(&self) -> Result<Vec<u8>, NoStill> {
        let Some(duration) = self.duration else {
            return self.at(0.0, false);
        };
        let mut best = Vec::new();
        for part in [0.12, 0.3, 0.55] {
            match self.at(duration * part, false) {
                Ok(picture) if !stills::is_empty(&picture) => return Ok(picture),
                Ok(picture) if picture.len() > best.len() => best = picture,
                Ok(_) => {}
                Err(error) if best.is_empty() => return Err(error),
                Err(_) => break,
            }
        }
        Ok(best)
    }
}

/// Makes a JPEG of a `Bitmap`, which is of no use after that.
fn jpeg_of(env: &mut JNIEnv, picture: &JObject, quality: i32) -> Jni<Vec<u8>> {
    let (class, what) = (
        "android/graphics/Bitmap$CompressFormat",
        "Landroid/graphics/Bitmap$CompressFormat;",
    );
    let format = env.get_static_field(class, "JPEG", what)?.l()?;
    let stream = env.new_object("java/io/ByteArrayOutputStream", "()V", &[])?;
    let what = "(Landroid/graphics/Bitmap$CompressFormat;ILjava/io/OutputStream;)Z";
    let given = [(&format).into(), quality.into(), (&stream).into()];
    env.call_method(picture, "compress", what, &given)?;
    // Its pixels are not Java's to count: freed now, not some day.
    env.call_method(picture, "recycle", "()V", &[])?;
    let jpeg = env.call_method(&stream, "toByteArray", "()[B", &[])?.l()?;
    env.convert_byte_array(JByteArray::from(jpeg))
}

impl Drop for Stills {
    fn drop(&mut self) {
        let _ = with_env(|env| {
            env.call_method(&self.retriever, "release", "()V", &[])?;
            Ok(())
        });
    }
}
