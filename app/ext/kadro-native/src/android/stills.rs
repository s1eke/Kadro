//! Pictures out of films, taken by the system's `MediaMetadataRetriever`.

use std::fmt;

use nsh::{
    jni::{
        JNIEnv,
        errors::Error,
        objects::{GlobalRef, JByteArray, JObject},
    },
    with_env,
};

use super::{
    Jni, class, context,
    films::{Cut, Stopper, Wrapped},
    parse, text,
};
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
    film: Film,
    width: Option<u32>,
    stopper: Stopper,
}

enum Film {
    /// The system finds its way in it.
    Whole {
        retriever: Retriever,
        /// What that reads, if not the video itself.
        _wrapped: Option<Wrapped>,
    },
    /// The system is given one keyframe after the other.
    Cut(Cut),
}

impl Stills {
    /// Opens the video at `address`. Its pictures are as large as the video, but
    /// at most `width` wide.
    pub fn open(address: &str, width: Option<u32>) -> Result<Self, NoStill> {
        let stopper = Stopper::default();
        let film = match Cut::of(address, &stopper) {
            Some(cut) => Film::Cut(cut),
            None => {
                let wrapped = Wrapped::of(address, true);
                let look = wrapped.as_ref().and_then(|film| film.look.as_deref());
                let address = stopper.of(look.unwrap_or(address));
                Film::Whole {
                    retriever: Retriever::open(&address).map_err(NoStill::Refused)?,
                    _wrapped: wrapped,
                }
            }
        };
        Ok(Stills { film, width, stopper })
    }

    /// What has it give up the picture it takes, from another thread.
    pub fn stopper(&self) -> Stopper {
        self.stopper.clone()
    }

    /// The picture at `time`, as a JPEG: that of the keyframe before it, or
    /// the very one when `exact`, which takes longer. A Matroska only gives the
    /// first.
    pub fn at(&self, time: f64, exact: bool) -> Result<Vec<u8>, NoStill> {
        let picture = match &self.film {
            Film::Whole { retriever, .. } => retriever.at(time, exact, self.width),
            Film::Cut(cut) => {
                let film = cut.at(time).ok_or(NoStill::Nothing)?;
                Retriever::of(&film).and_then(|retriever| retriever.at(0.0, false, self.width))
            }
        };
        picture.map_err(NoStill::Refused)?.ok_or(NoStill::Nothing)
    }

    /// A picture that says something about the video: not the black or the
    /// logos most begin with, which `is_empty` knows.
    pub fn telling(&self, is_empty: impl Fn(&[u8]) -> bool) -> Result<Vec<u8>, NoStill> {
        let duration = match &self.film {
            Film::Whole { retriever, .. } => retriever.duration(),
            Film::Cut(cut) => Some(cut.duration),
        };
        let Some(duration) = duration else {
            return self.at(0.0, false);
        };
        let mut best = Vec::new();
        for part in [0.12, 0.3, 0.55] {
            match self.at(duration * part, false) {
                Ok(picture) if !is_empty(&picture) => return Ok(picture),
                Ok(picture) if picture.len() > best.len() => best = picture,
                Ok(_) => {}
                Err(error) if best.is_empty() => return Err(error),
                Err(_) => break,
            }
        }
        Ok(best)
    }
}

/// A `MediaMetadataRetriever` with a film.
struct Retriever(GlobalRef);

impl Retriever {
    /// For the film at an address.
    fn open(address: &str) -> Jni<Self> {
        Self::new(|env, retriever| {
            if address.starts_with("http") {
                let address = env.new_string(address)?;
                let headers = env.new_object("java/util/HashMap", "()V", &[])?;
                let what = "(Ljava/lang/String;Ljava/util/Map;)V";
                let given = [(&address).into(), (&headers).into()];
                env.call_method(retriever, "setDataSource", what, &given)?;
            } else {
                let (app, address) = (context(), parse(env, address)?);
                let what = "(Landroid/content/Context;Landroid/net/Uri;)V";
                let given = [(&app).into(), (&address).into()];
                env.call_method(retriever, "setDataSource", what, &given)?;
            }
            Ok(())
        })
    }

    /// For a film that is here as a whole.
    fn of(film: &[u8]) -> Jni<Self> {
        Self::new(|env, retriever| {
            let film = env.byte_array_from_slice(film)?;
            let source = class(env, "app.kadro.Bytes")?;
            let source = env.new_object(source, "([B)V", &[(&film).into()])?;
            let what = "(Landroid/media/MediaDataSource;)V";
            env.call_method(retriever, "setDataSource", what, &[(&source).into()])?;
            Ok(())
        })
    }

    fn new(open: impl FnOnce(&mut JNIEnv, &JObject) -> Jni<()>) -> Jni<Self> {
        let made = with_env(|env| {
            let made = env.new_object("android/media/MediaMetadataRetriever", "()V", &[])?;
            env.new_global_ref(&made)
        })?;
        // Frees the decoder whatever happens from here on. Out here, since what Java throws is
        // taken where `with_env` ends: a call before that ends the app.
        let retriever = Retriever(made);
        with_env(|env| open(env, &retriever.0))?;
        Ok(retriever)
    }

    /// In seconds.
    fn duration(&self) -> Option<f64> {
        // `METADATA_KEY_DURATION`, in milliseconds.
        Some(self.told(9)? / 1000.0).filter(|length| *length > 0.0)
    }

    /// Of the film as it is shown, in pixels.
    fn width(&self) -> Option<u32> {
        // `METADATA_KEY_VIDEO_ROTATION`, `…_HEIGHT`, `…_WIDTH`: what a phone took that
        // was held upright lies on its side in the file.
        let lies = self.told(24).is_some_and(|degrees| degrees % 180.0 == 90.0);
        Some(self.told(if lies { 19 } else { 18 })? as u32).filter(|width| *width > 0)
    }

    /// A number that the film says of itself.
    fn told(&self, what: i32) -> Option<f64> {
        let told = with_env(|env| {
            let how = "(I)Ljava/lang/String;";
            let told = env.call_method(&self.0, "extractMetadata", how, &[what.into()])?.l()?;
            text(env, told)
        });
        told.ok()??.parse().ok()
    }

    /// See [`Stills::at`].
    fn at(&self, time: f64, exact: bool, width: Option<u32>) -> Jni<Option<Vec<u8>>> {
        // `OPTION_CLOSEST`, `OPTION_PREVIOUS_SYNC`.
        let how = if exact { 3 } else { 0 };
        let at = (time.max(0.0) * 1e6) as i64;
        let quality = if width.is_some() { 82 } else { 95 };
        // It would make a small one larger.
        let width = width.map(|most| self.width().map_or(most, |width| width.min(most)));
        with_env(|env| {
            let picture = match width {
                Some(width) => {
                    // It fits the picture into this, and keeps its shape.
                    let width = width as i32;
                    let given = [at.into(), how.into(), width.into(), (4 * width).into()];
                    let what = "(JIII)Landroid/graphics/Bitmap;";
                    env.call_method(&self.0, "getScaledFrameAtTime", what, &given)?.l()?
                }
                None => {
                    let what = "(JI)Landroid/graphics/Bitmap;";
                    let given = [at.into(), how.into()];
                    env.call_method(&self.0, "getFrameAtTime", what, &given)?.l()?
                }
            };
            match picture.is_null() {
                true => Ok(None),
                false => jpeg_of(env, &picture, quality).map(Some),
            }
        })
    }
}

impl Drop for Retriever {
    fn drop(&mut self) {
        let _ = with_env(|env| {
            env.call_method(&self.0, "release", "()V", &[])?;
            Ok(())
        });
    }
}

/// Makes a JPEG of a `Bitmap`, which is of no use after that.
pub fn jpeg_of(env: &mut JNIEnv, picture: &JObject, quality: i32) -> Jni<Vec<u8>> {
    let (class, what) =
        ("android/graphics/Bitmap$CompressFormat", "Landroid/graphics/Bitmap$CompressFormat;");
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
