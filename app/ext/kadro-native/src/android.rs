//! What Kadro asks of Android itself: the videos on the device, and files the
//! user chooses or opens with Kadro.
//!
//! A video is known by its path where Kadro may read that, so that one opened
//! from another app is the same as the one in its folder. Others are known by
//! their `content:` address.

pub mod facts;
pub mod films;
pub mod shown;
pub mod sounds;
pub mod stills;

use std::{
    ffi::c_void,
    fs::File,
    io::{self, Read},
    path::{Path, PathBuf},
    pin::Pin,
    sync::LazyLock,
};

use nsh::{
    activity::{self, ActivityError, ActivityResult},
    jni::{
        JNIEnv, NativeMethod,
        errors::{Error, Result as Jni},
        objects::{JClass, JObject, JObjectArray, JString, JValue},
    },
    permissions::{self, Permission},
    with_env,
};
use nsh_core::prelude::*;
use percent_encoding::percent_decode_str;
use tokio::sync::watch;
use url::Url;

use crate::{
    browser::{Asking, DeviceVideos, FolderUse, UsualFolder, entry_of_file, known},
    core::core,
    documents,
    library::changed,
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
    let asked = with_env(|env| env.get_static_field("android/os/Build$VERSION", "SDK_INT", "I")?.i());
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

/// What Java finds behind a method of one of these classes that it calls `native`.
fn native(name: &str, what: &str, function: *mut c_void) -> NativeMethod {
    NativeMethod { name: name.into(), sig: what.into(), fn_ptr: function }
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
            Some((condition, value)) => (env.new_string(condition)?.into(), strings(env, &[value])?.into()),
            None => (JObject::null(), JObject::null()),
        };
        let order = match order {
            Some(order) => env.new_string(order)?.into(),
            None => JObject::null(),
        };
        let resolver = resolver(env)?;
        let what = "(Landroid/net/Uri;[Ljava/lang/String;Ljava/lang/String;\
                    [Ljava/lang/String;Ljava/lang/String;)Landroid/database/Cursor;";
        let given =
            [(&address).into(), (&wanted).into(), (&condition).into(), (&values).into(), (&order).into()];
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
    if version() < 30 {
        return None;
    }
    let asked = with_env(|env| {
        let class = "android/os/Environment";
        env.call_static_method(class, "isExternalStorageManager", "()Z", &[])?.z()
    });
    Some(asked.unwrap_or(false))
}

/// Leads the user to where they allow that. Tells whether they did.
pub async fn ask_all_files() -> Result<bool, Failure> {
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
    Ok(DeviceVideos { entries, partly: sight == Sight::Some })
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
    let folders =
        there.filter_map(|(usage, path)| Some(UsualFolder { usage, place: Place::file(path.to_str()?) }));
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

/// Puts a value of the type `what` into an `Intent`.
fn put(env: &mut JNIEnv, intent: &JObject, name: &str, what: &str, value: JValue) -> Jni<()> {
    let name = env.new_string(name)?;
    let what = format!("(Ljava/lang/String;{what})Landroid/content/Intent;");
    env.call_method(intent, "putExtra", what, &[(&name).into(), value])?;
    Ok(())
}

/// What asks for files wherever the system finds them: cards, drives, and what
/// other apps offer.
fn chooser<'a>(env: &mut JNIEnv<'a>) -> Jni<JObject<'a>> {
    let intent = intent(env, "android.intent.action.OPEN_DOCUMENT")?;
    let what = "(Ljava/lang/String;)Landroid/content/Intent;";
    for (call, value) in [("addCategory", "android.intent.category.OPENABLE"), ("setType", "*/*")] {
        let value = env.new_string(value)?;
        env.call_method(&intent, call, what, &[(&value).into()])?;
    }
    // Android 10 leaves out the device's own storage unless it is asked for.
    put(env, &intent, "android.provider.extra.SHOW_ADVANCED", "Z", true.into())?;
    env.call_method(&intent, "addFlags", "(I)Landroid/content/Intent;", &[(READ | FOR_GOOD).into()])?;
    Ok(intent)
}

/// The addresses of what the user chose. None when they went back.
async fn chosen(started: Started) -> Result<Vec<String>, Failure> {
    let answer = started.await.map_err(|error| Failure::new("unavailable", error))?;
    match answer.data.filter(|_| answer.code == activity::RESULT_OK) {
        Some(chosen) => Ok(with_env(|env| addresses(env, &chosen))?),
        None => Ok(Vec::new()),
    }
}

/// Lets the user choose videos.
pub async fn choose() -> Result<Vec<Entry>, Failure> {
    let started = with_env(|env| {
        let (intent, types) = (chooser(env)?, strings(env, TYPES)?);
        put(env, &intent, "android.intent.extra.MIME_TYPES", "[Ljava/lang/String;", (&types).into())?;
        put(env, &intent, "android.intent.extra.ALLOW_MULTIPLE", "Z", true.into())?;
        Ok(begin(env, &intent))
    })?;
    let addresses = chosen(started).await?;
    let entries = blocking(move || {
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

/// Lets the user choose one file, from the folder of the video at `beside` on.
/// Tells its name, and what is in it unless that is more than `most` bytes.
/// `None` when they went back.
pub async fn choose_beside(
    beside: Option<&Path>,
    most: usize,
) -> Result<Option<(String, Option<Vec<u8>>)>, Failure> {
    let beside = beside.zip(storage()).and_then(|(path, storage)| documents::address_of(path, &storage));
    let started = with_env(|env| {
        let intent = chooser(env)?;
        if let Some(beside) = beside {
            let beside = parse(env, &beside)?;
            let (name, what) = ("android.provider.extra.INITIAL_URI", "Landroid/os/Parcelable;");
            put(env, &intent, name, what, (&beside).into())?;
        }
        Ok(begin(env, &intent))
    })?;
    let Some(address) = chosen(started).await?.pop() else {
        return Ok(None);
    };
    let read = blocking(move || {
        let name = value(&address, "_display_name", None).or_else(|| name_in(&address));
        let unreadable = || Failure::new("unreadable", "nobody lets Kadro read it");
        let (name, file) = name.zip(films::open_file(&address)).ok_or_else(unreadable)?;
        let mut data = Vec::new();
        file.take(most as u64 + 1).read_to_end(&mut data)?;
        Ok(Some((name, (data.len() <= most).then_some(data))))
    });
    joined(read.await)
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

/// How often `OpenActivity.java` had something for Kadro.
static GIVEN: LazyLock<watch::Sender<u32>> = LazyLock::new(|| watch::Sender::new(0));

extern "system" fn given(_: JNIEnv, _: JClass) {
    GIVEN.send_modify(|times| *times += 1);
}

/// From now on tells the interface, which has just started, when other apps open
/// something with Kadro or share it. It is to look at once too: that may be why it
/// started.
pub fn listen() {
    let mut told = GIVEN.subscribe();
    // Without it, films given while Kadro is in front stay with Java: NSH's log says why.
    let _ = with_env(|env| {
        let activity = class(env, "app.kadro.OpenActivity")?;
        env.register_native_methods(activity, &[native("given", "()V", given as *mut c_void)])
    });
    let telling = async move {
        loop {
            changed(|changes| changes.given += 1);
            if told.changed().await.is_err() {
                return;
            }
        }
    };
    Owner::detached().run(|| drop(spawn(telling)));
}

/// Whether [`handed_over`] has something to tell.
pub fn is_handed_over() -> bool {
    let asked = with_env(|env| {
        let activity = class(env, "app.kadro.OpenActivity")?;
        env.call_static_method(activity, "isGiven", "()Z", &[])?.z()
    });
    asked.unwrap_or(false)
}

/// What other apps opened with Kadro, or shared to it, since the last call: what of
/// it are videos. `None` if there was nothing.
pub fn handed_over() -> Result<Option<Vec<Entry>>, Failure> {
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
    if addresses.is_empty() {
        return Ok(None);
    }
    known(&*core()?, addresses.into_iter().filter_map(entry_of).collect()).map(Some)
}

/// A video at an address another app gave.
fn entry_of(address: String) -> Option<Entry> {
    if !address.starts_with("content:") {
        let name = name_in(&address).unwrap_or_else(|| address.clone());
        return Some(entry_at(address, name, None));
    }
    if let Some(file) = path_of(&address).and_then(|path| kadro_files::read(&path)) {
        return Some(entry_of_file(file));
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
        (documents::OWNER, _) => documents::path_of(&id, &storage()?)?,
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
    // On Android 10 no path opens a video. One the system lists is played all the same.
    let readable = File::open(&path).is_ok() || address_of(&path).is_some();
    readable.then_some(path)
}

// Pictures

/// Saves a picture among the user's, where their gallery shows it.
pub async fn save_picture(name: String, picture: Vec<u8>) -> Result<String, Failure> {
    let saved = blocking(move || {
        let saved = with_env(|env| insert_picture(env, &name, &picture));
        saved.map_err(|error| Failure::new("capture", error))
    });
    joined(saved.await)
}

fn insert_picture(env: &mut JNIEnv, name: &str, picture: &[u8]) -> Jni<String> {
    let values = env.new_object("android/content/ContentValues", "()V", &[])?;
    for (column, value) in
        [("_display_name", name), ("mime_type", "image/jpeg"), ("relative_path", "Pictures/Kadro")]
    {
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
