//! Films from the network as files, for the system's player.
//!
//! `FilmProvider.java` says why, and hands them out. What is read from them
//! comes from here.

use std::{
    ffi::c_void,
    slice,
    sync::{Mutex, OnceLock},
};

use kadro_stream::{Descriptor, Role};
use nsh::{
    jni::{
        JNIEnv, NativeMethod,
        objects::{JByteArray, JClass},
        sys::{jboolean, jint, jlong},
    },
    with_env,
};
use tokio::runtime::Runtime;

use super::class;
use crate::core::core;

/// The provider's name in the manifest.
const FILMS: &str = "content://app.kadro.player.films";

struct Film {
    file: Mutex<Descriptor>,
    size: u64,
    runtime: &'static Runtime,
}

/// The address the system's player finds a stream at as a file, and the one
/// for taking pictures out of it next to that.
pub fn addresses(stream: u32) -> Option<(String, String)> {
    static READY: OnceLock<bool> = OnceLock::new();
    let ready = READY.get_or_init(|| {
        let method = |name: &str, what: &str, function: *mut c_void| NativeMethod {
            name: name.into(),
            sig: what.into(),
            fn_ptr: function,
        };
        let methods = [
            method("open", "(IZ)J", open as *mut c_void),
            method("size", "(J)J", size as *mut c_void),
            method("read", "(JJI[B)I", read as *mut c_void),
            method("close", "(J)V", close as *mut c_void),
        ];
        let registered = with_env(|env| {
            let provider = class(env, "app.kadro.FilmProvider")?;
            env.register_native_methods(provider, &methods)
        });
        registered.is_ok()
    });
    ready.then(|| (format!("{FILMS}/{stream}"), format!("{FILMS}/{stream}/look")))
}

extern "system" fn open(_: JNIEnv, _: JClass, stream: jint, look: jboolean) -> jlong {
    let role = if look == 0 { Role::Player } else { Role::Lookup };
    let Ok(core) = core() else {
        return 0;
    };
    let Some(file) = core.streams.descriptor(stream as u32, role) else {
        return 0;
    };
    let film = Film {
        size: file.size(),
        file: Mutex::new(file),
        runtime: core.runtime,
    };
    Box::into_raw(Box::new(film)) as jlong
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
    let filled = match film.runtime.block_on(file.read(offset as u64, &mut bytes)) {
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
