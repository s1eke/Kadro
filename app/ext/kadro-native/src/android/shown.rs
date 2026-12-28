//! What a film shows right now: `Shown.java` takes it from the screen.
//!
//! That is the very picture the user sees, and costs next to nothing. The
//! system's way to take pictures out of a file reads a good part of that first,
//! and gives the one of the keyframe before where it is a Matroska.

use nsh::{jni::objects::GlobalRef, with_env};

use super::{class, facts::front, stills::jpeg_of, strings};

/// A picture that is being taken.
pub struct Shown {
    /// A `Future<Bitmap>`.
    picture: GlobalRef,
    quality: i32,
}

/// How long the interface may take for it, in milliseconds.
const SOON: i64 = 1000;

impl Shown {
    /// Has the picture taken that is shown by the player of one of these
    /// addresses. The player may end right after that. It is `width` wide, or as
    /// large as the video when `None`.
    pub fn of(sources: &[String], width: Option<u32>) -> Option<Self> {
        let asked = with_env(|env| {
            let (front, shown) = (front(env)?, class(env, "app.kadro.Shown")?);
            let sources = strings(env, &sources.iter().map(String::as_str).collect::<Vec<_>>())?;
            let what = "(Landroid/app/Activity;[Ljava/lang/String;I)Ljava/util/concurrent/Future;";
            let width = width.unwrap_or(0) as i32;
            let given = [(&front).into(), (&sources).into(), width.into()];
            let picture = env.call_static_method(shown, "picture", what, &given)?.l()?;
            env.new_global_ref(picture)
        });
        let quality = if width.is_some() { 82 } else { 95 };
        asked.ok().map(|picture| Shown { picture, quality })
    }

    /// Waits for the picture, and gives it as a JPEG. `None` where nothing is
    /// shown.
    pub fn jpeg(self) -> Option<Vec<u8>> {
        let taken = with_env(|env| {
            let (class, what) = ("java/util/concurrent/TimeUnit", "Ljava/util/concurrent/TimeUnit;");
            let unit = env.get_static_field(class, "MILLISECONDS", what)?.l()?;
            let what = "(JLjava/util/concurrent/TimeUnit;)Ljava/lang/Object;";
            let picture = env.call_method(&self.picture, "get", what, &[SOON.into(), (&unit).into()])?.l()?;
            match picture.is_null() {
                true => Ok(None),
                false => jpeg_of(env, &picture, self.quality).map(Some),
            }
        });
        taken.ok()?
    }
}
