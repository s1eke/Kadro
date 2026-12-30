//! Films from the network as files, for the system's player, and films on this
//! device in a wrapping it gets along with.
//!
//! `FilmProvider.java` says why, and hands them out. What is read from them
//! comes from here.

use std::{
    collections::HashMap,
    ffi::c_void,
    fs::File,
    os::fd::FromRawFd,
    slice,
    sync::{Arc, Mutex, OnceLock, Weak},
};

use kadro_stream::{Error, Role, StreamFile, remux::Can};
use nsh::{
    jni::{
        JNIEnv,
        objects::{JByteArray, JClass, JString},
        sys::{jint, jlong},
    },
    with_env,
};
use tokio::{runtime::Runtime, select, sync::SetOnce};

use super::{class, facts, native, parse, resolver, text, version};
use crate::core::{Core, core};

/// The provider's name in the manifest.
const FILMS: &str = "content://app.kadro.player.films";

/// What the addresses end with for who takes pictures: those that have to be of
/// the very moment, and those that need not.
const LOOK: &str = "look";
const NEAR: &str = "near";

struct Film {
    file: Mutex<StreamFile>,
    size: u64,
    runtime: &'static Runtime,
    stopper: Option<Stopper>,
}

/// The address the system's player finds a stream at as a file, and the one
/// for taking pictures out of it next to that.
pub fn addresses(stream: u32) -> Option<(String, String)> {
    static READY: OnceLock<bool> = OnceLock::new();
    let ready = READY.get_or_init(|| {
        let methods = [
            native("open", "(Ljava/lang/String;)J", open as *mut c_void),
            native("size", "(J)J", size as *mut c_void),
            native("read", "(JJI[B)I", read as *mut c_void),
            native("close", "(J)V", close as *mut c_void),
        ];
        let registered = with_env(|env| {
            let provider = class(env, "app.kadro.FilmProvider")?;
            env.register_native_methods(provider, &methods)
        });
        registered.is_ok()
    });
    ready.then(|| (format!("{FILMS}/{stream}"), format!("{FILMS}/{stream}/{LOOK}")))
}

/// The address for pictures that need not be of the very moment, given the one
/// for those that have to. Others stay as they are.
pub fn near(address: &str) -> String {
    match address.strip_suffix(LOOK).filter(|film| film.starts_with(FILMS)) {
        Some(film) => format!("{film}{NEAR}"),
        None => address.to_owned(),
    }
}

/// Has somebody who reads a film from the network give up, from another thread:
/// they get nothing any more.
#[derive(Clone, Debug, Default)]
pub struct Stopper(Arc<SetOnce<()>>);

/// Those of the films that are read, by the numbers in their addresses.
static STOPPERS: OnceLock<Mutex<HashMap<u32, Weak<SetOnce<()>>>>> = OnceLock::new();

impl Stopper {
    pub fn stop(&self) {
        // It may be the second time.
        let _ = self.0.set(());
    }

    /// The address to read a film by for who is to be stopped with this. For what
    /// is at others it does nothing.
    pub fn of(&self, address: &str) -> String {
        if !address.starts_with(FILMS) {
            return address.to_owned();
        }
        let mut all = STOPPERS.get_or_init(Mutex::default).lock().unwrap();
        all.retain(|_, stopper| stopper.strong_count() > 0);
        let number = (0..).find(|number| !all.contains_key(number)).expect("there are few");
        all.insert(number, Arc::downgrade(&self.0));
        format!("{address}/{number}")
    }

    fn by(number: u32) -> Option<Self> {
        let all = STOPPERS.get()?.lock().unwrap();
        all.get(&number)?.upgrade().map(Stopper)
    }
}

/// What the system's player can do. Out of a Matroska it takes samples from Android 10
/// on: those of the sounds it cannot decode. They do not matter to who only `looks`.
fn can(looks: bool) -> Can {
    let version = version();
    let vp9_in_mp4 = version >= 31;
    match looks {
        true => Can { vp9_in_mp4, ..Can::SEE },
        false => Can { samples: version >= 29, decodes: facts::hears, vp9_in_mp4, ..Can::SEE },
    }
}

/// Gives a stream another wrapping, if the system's player does not get along
/// with its own, or with its sounds, or whoever only `looks` at it.
pub async fn wrap(core: &Core, stream: u32, looks: bool) {
    core.streams.remux(stream, can(looks)).await;
}

/// A film on this device in another wrapping, as long as this is there.
pub struct Wrapped {
    pub stream: u32,
    /// The address for the player, and the one for taking pictures out of it, if that is not
    /// the film's own.
    pub film: String,
    pub look: Option<String>,
}

impl Wrapped {
    /// Gives the film at an address another wrapping, if the system's player
    /// does not get along with its own, or with its sounds, or whoever only
    /// `looks` at it.
    pub fn of(address: &str, looks: bool) -> Option<Self> {
        let core = core().ok()?;
        let film = core.streams.remux_file(open_file(address)?, can(looks));
        let stream = core.runtime.block_on(film)?;
        let (film, look) = addresses(stream)?;
        let look = core.streams.descriptor(stream, Role::Lookup).map(|_| look);
        Some(Wrapped { stream, film, look })
    }
}

impl Drop for Wrapped {
    fn drop(&mut self) {
        if let Ok(core) = core() {
            core.streams.close(self.stream);
        }
    }
}

/// A film the system is given keyframes of, one at a time and each as a film of its
/// own, to take pictures out of them: of the whole one it would read far too much
/// for that ([`Streams::keyframe`](kadro_stream::Streams::keyframe)).
pub struct Cut {
    stream: u32,
    role: Role,
    /// It was opened for this alone.
    ours: bool,
    /// In seconds.
    pub duration: f64,
    stopper: Stopper,
}

impl Cut {
    /// For the film at an address, if it is one of those. `stopper` has it give up.
    pub fn of(address: &str, stopper: &Stopper) -> Option<Self> {
        let core = core().ok()?;
        let film = address.strip_prefix(FILMS).map(read_by);
        let (stream, role) = match film {
            Some(film) => film.map(|(stream, role, _)| (stream, role))?,
            None => (core.runtime.block_on(core.streams.cut_file(open_file(address)?))?, Role::Lookup),
        };
        let mut cut = Cut { stream, role, ours: film.is_none(), duration: 0.0, stopper: stopper.clone() };
        cut.duration = core.runtime.block_on(core.streams.cuts(stream))?;
        Some(cut)
    }

    /// The keyframe a player starts from to show `time`, as a film of nothing else.
    pub fn at(&self, time: f64) -> Option<Vec<u8>> {
        let core = core().ok()?;
        let cut = async {
            select! {
                biased;
                _ = self.stopper.0.wait() => Err(Error::Closed),
                cut = core.streams.keyframe(self.stream, time, self.role) => cut,
            }
        };
        core.runtime.block_on(cut).unwrap_or_else(|error| {
            log::debug!("a keyframe was not read: {error}");
            None
        })
    }
}

impl Drop for Cut {
    fn drop(&mut self) {
        if let Ok(core) = core()
            && self.ours
        {
            core.streams.close(self.stream);
        }
    }
}

/// Whether what is at an address can be read. `true` where that is for others to know.
pub fn is_there(address: &str) -> bool {
    !address.starts_with("content:") || address.starts_with(FILMS) || open_file(address).is_some()
}

/// Opens what is at an address on this device for reading. The films from here are
/// none of those.
fn open_file(address: &str) -> Option<File> {
    if !address.starts_with("file:") && !address.starts_with("content:") || address.starts_with(FILMS) {
        return None;
    }
    let opened = with_env(|env| {
        let (resolver, address, mode) = (resolver(env)?, parse(env, address)?, env.new_string("r")?);
        let what = "(Landroid/net/Uri;Ljava/lang/String;)Landroid/os/ParcelFileDescriptor;";
        let args = [(&address).into(), (&mode).into()];
        let file = env.call_method(&resolver, "openFileDescriptor", what, &args)?.l()?;
        env.call_method(&file, "detachFd", "()I", &[])?.i()
    });
    // SAFETY: Java gave it away.
    opened.ok().map(|file| unsafe { File::from_raw_fd(file) })
}

extern "system" fn open(mut env: JNIEnv, _: JClass, path: JString) -> jlong {
    let path = text(&mut env, path.into()).ok().flatten();
    let film = path.and_then(|path| film_at(&path));
    film.map_or(0, |film| Box::into_raw(Box::new(film)) as jlong)
}

/// What the path of a film's address says: its stream, who reads it, and the number
/// of what stops them.
fn read_by(path: &str) -> Option<(u32, Role, Option<u32>)> {
    let mut parts = path.trim_start_matches('/').split('/');
    let stream = parts.next()?.parse().ok()?;
    let role = match parts.next() {
        None => Role::Player,
        Some(NEAR) => Role::Glimpse,
        Some(_) => Role::Lookup,
    };
    Some((stream, role, parts.next().and_then(|number| number.parse().ok())))
}

/// Opens a film by the path of its address.
fn film_at(path: &str) -> Option<Film> {
    let (stream, role, number) = read_by(path)?;
    let core = core().ok()?;
    let file = core.streams.descriptor(stream, role)?;
    Some(Film {
        size: file.size(),
        file: Mutex::new(file),
        runtime: core.runtime,
        stopper: number.and_then(Stopper::by),
    })
}

/// The film Java has a handle to.
///
/// # Safety
/// The handle came from [`open`], and was not given to [`close`] yet.
unsafe fn film<'a>(handle: jlong) -> &'a Film {
    unsafe { &*(handle as *const Film) }
}

extern "system" fn size(_: JNIEnv, _: JClass, handle: jlong) -> jlong {
    // SAFETY: Java closes a film after its last use.
    unsafe { film(handle) }.size as jlong
}

extern "system" fn read(
    env: JNIEnv,
    _: JClass,
    handle: jlong,
    offset: jlong,
    size: jint,
    into: JByteArray,
) -> jint {
    // SAFETY: Java closes a film after its last use.
    let film = unsafe { film(handle) };
    let mut bytes = vec![0u8; size.max(0) as usize];
    let mut file = film.file.lock().unwrap();
    let read = async {
        let read = file.read(offset as u64, &mut bytes);
        match &film.stopper {
            Some(stopper) => select! {
                biased;
                _ = stopper.0.wait() => Err(Error::Closed),
                read = read => read,
            },
            None => read.await,
        }
    };
    let filled = match film.runtime.block_on(read) {
        Ok(filled) => filled,
        Err(error) => {
            log::debug!("a film was not read on: {error}");
            return -1;
        }
    };
    // SAFETY: Java's bytes have a sign, their bits are the same.
    let signed = unsafe { slice::from_raw_parts(bytes.as_ptr().cast::<i8>(), filled) };
    match env.set_byte_array_region(&into, 0, signed) {
        Ok(()) => filled as jint,
        Err(_) => -1,
    }
}

extern "system" fn close(_: JNIEnv, _: JClass, handle: jlong) {
    // SAFETY: the handle came from `open`, and Java lets go of it now.
    drop(unsafe { Box::from_raw(handle as *mut Film) });
}
