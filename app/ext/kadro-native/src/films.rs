//! Films that Windows' player gets from Kadro itself: all from the network, and those on this
//! device that it does not get along with. [`kadro_mf`] says why.

use std::{fs, sync::Arc};

use kadro_mf::{File, Given, Gone, Packet, Packets, SCHEME, Wait};
use kadro_stream::{Error, Role, Steady, StreamFile, remux::packets};
use tokio::{
    select,
    sync::{Mutex, OnceCell, SetOnce},
    task::block_in_place,
};

use crate::core::{Core, core};

/// What stands before the name of a film for who takes pictures out of it: those that have to
/// be of the very moment, and those that need not.
const LOOK: &str = "look";
const NEAR: &str = "near";

/// So many seconds of a film the player has to have in hand to show anything, until that is
/// known of the one that plays.
const NEEDS: f64 = 1.4;

/// The address of a stream for the player, and the one for taking pictures out of it. The end
/// of its `name` tells Windows what it may be.
pub fn addresses(stream: u32, name: Option<&str>) -> (String, String) {
    let kind = name.and_then(|name| Some(name.rsplit_once('.')?.1));
    let kind = kind.filter(|kind| kind.len() <= 5 && kind.bytes().all(|byte| byte.is_ascii_alphanumeric()));
    let name = kind.map_or("film".to_owned(), |kind| format!("film.{kind}"));
    (format!("{SCHEME}{stream}/{name}"), format!("{SCHEME}{stream}/{LOOK}/{name}"))
}

/// The address for pictures that need not be of the very moment, given the one for those that
/// have to. Others stay as they are.
pub fn near(address: &str) -> String {
    match address.starts_with(SCHEME) {
        true => address.replacen(LOOK, NEAR, 1),
        false => address.to_owned(),
    }
}

/// What the address of a film says: its stream, who reads it, and its name.
fn read_by(address: &str) -> Option<(u32, Role, &str)> {
    let (stream, rest) = address.strip_prefix(SCHEME)?.split_once('/')?;
    let (role, name) = match rest.split_once('/') {
        None => (Role::Player, rest),
        Some((NEAR, name)) => (Role::Glimpse, name),
        Some((_, name)) => (Role::Lookup, name),
    };
    Some((stream.parse().ok()?, role, name))
}

/// The film at an address, for who wants it from a moment on. See [`kadro_mf::give`].
pub fn given(address: &str, time: f64) -> Option<Given> {
    let (stream, role, name) = read_by(address)?;
    let core = core().ok()?;
    Some(match core.streams.about(stream) {
        Some(about) => {
            Given::Packets(Arc::new(Unpacked { core, stream, role, time, about, packets: Late::default() }))
        }
        None => Given::Whole(Arc::new(Whole { core, stream, role, file: Late::default() }), name.to_owned()),
    })
}

/// Something of a stream that is opened when somebody wants it for the first time. Once it
/// `stops`, nobody gets anything any more.
struct Late<T> {
    what: OnceCell<Mutex<T>>,
    stops: SetOnce<()>,
}

impl<T> Default for Late<T> {
    fn default() -> Self {
        Late { what: OnceCell::new(), stops: SetOnce::new() }
    }
}

impl<T> Late<T> {
    async fn get(&self, open: impl Future<Output = Result<T, Error>>) -> Result<&Mutex<T>, Error> {
        self.what.get_or_try_init(|| async { open.await.map(Mutex::new) }).await
    }

    /// Waits for something of it, on a thread of Windows'.
    fn wait<U>(&self, core: &Core, role: Role, what: impl Future<Output = Result<U, Error>>) -> Option<U> {
        let what = async {
            let done = select! {
                biased;
                _ = self.stops.wait() => Err(Error::Closed),
                what = what => what,
            };
            // Kadro is through with the film. The player hears that in a moment, and would take
            // this for damage.
            if role == Role::Player && self.what.initialized() && matches!(done, Err(Error::Closed)) {
                self.stops.wait().await;
            }
            done
        };
        let done = core.runtime.block_on(what);
        done.inspect_err(|error| log::debug!("a film was not read on: {error}")).ok()
    }

    fn stop(&self) {
        // It may be the second time.
        let _ = self.stops.set(());
    }
}

/// A film for a source of Windows' own.
struct Whole {
    core: Arc<Core>,
    stream: u32,
    role: Role,
    file: Late<StreamFile>,
}

impl Whole {
    async fn file(&self) -> Result<&Mutex<StreamFile>, Error> {
        let open = async { self.core.streams.descriptor(self.stream, self.role).ok_or(Error::Closed) };
        self.file.get(open).await
    }
}

impl File for Whole {
    fn size(&self) -> Option<u64> {
        self.file.wait(&self.core, self.role, async { Ok(self.file().await?.lock().await.size()) })
    }

    fn read(&self, pos: u64, into: &mut [u8]) -> Option<usize> {
        self.file.wait(&self.core, self.role, async { self.file().await?.lock().await.read(pos, into).await })
    }

    fn stop(&self) {
        self.file.stop();
    }
}

/// A film that Kadro takes apart.
struct Unpacked {
    core: Arc<Core>,
    stream: u32,
    role: Role,
    time: f64,
    about: Vec<u8>,
    packets: Late<packets::Packets>,
}

impl Packets for Unpacked {
    fn about(&self) -> Vec<u8> {
        self.about.clone()
    }

    fn next(&self, tracks: &[u32]) -> Result<Option<Packet>, Gone> {
        let tracks: Vec<_> = tracks.iter().map(|track| u64::from(*track)).collect();
        let next = async {
            let open = self.core.streams.packets(self.stream, self.time, self.role);
            self.packets.get(open).await?.lock().await.next(&tracks).await
        };
        let next = self.packets.wait(&self.core, self.role, next).ok_or(Gone)?;
        Ok(next.map(|packet| Packet {
            // Only those that Windows was told of are asked for, by numbers it can take.
            track: packet.track as u32,
            time: packet.time,
            lasts: packet.lasts,
            key: packet.key,
            units: packet.units,
            setup: packet.setup,
            data: packet.data,
        }))
    }

    fn stop(&self) {
        self.packets.stop();
    }
}

/// The player at an address.
struct Plays(String);

impl Steady for Plays {
    fn left(&self) -> Option<f64> {
        kadro_mf::left(&self.0)
    }

    fn needs(&self) -> f64 {
        kadro_mf::needs(&self.0).unwrap_or(NEEDS)
    }
}

/// Has the player at the address of a stream wait whenever there is not enough to go on, as
/// long as that is open. It cannot tell that by itself.
pub fn attend(core: &Arc<Core>, stream: u32, address: String) {
    let Some(session) = core.streams.session(stream) else {
        return;
    };
    session.asks(Arc::new(Plays(address.clone())));
    let mut held = session.held();
    core.runtime.spawn({
        let core = core.clone();
        async move {
            loop {
                let now = *held.borrow_and_update();
                let is_dry = || core.streams.session(stream).is_some_and(|session| session.is_dry());
                let wait = now.then(|| if is_dry() { Wait::Here } else { Wait::There });
                // Windows may read on because of that.
                block_in_place(|| kadro_mf::hold(&address, wait));
                if held.changed().await.is_err() {
                    break;
                }
            }
            block_in_place(|| kadro_mf::hold(&address, None));
        }
    });
}

/// A film on this device that Kadro takes apart, as long as this is there.
pub struct Wrapped {
    stream: u32,
    /// The address for the player, and the one for taking pictures out of it.
    pub film: String,
    pub look: Option<String>,
}

impl Wrapped {
    /// For the film at a path, if Windows' player does not get along with that.
    pub fn of(path: &str) -> Option<Self> {
        let core = core().ok()?;
        let stream = core.runtime.block_on(core.streams.unpack_file(fs::File::open(path).ok()?))?;
        let (film, look) = addresses(stream, Some(path));
        Some(Wrapped { stream, film, look: Some(look) })
    }
}

impl Drop for Wrapped {
    fn drop(&mut self) {
        if let Ok(core) = core() {
            core.streams.close(self.stream);
        }
    }
}

#[cfg(test)]
mod tests {
    use kadro_viewer::{
        compare,
        engine::{self, Playback},
        watch,
    };

    use super::*;
    use crate::core::start;

    #[test]
    fn addresses_tell_who_reads_a_film() {
        let (film, look) = addresses(12, Some("第 1 集.v2.MKV"));
        assert_eq!((film.as_str(), look.as_str()), ("kadro://12/film.MKV", "kadro://12/look/film.MKV"));
        assert_eq!(read_by(&film), Some((12, Role::Player, "film.MKV")));
        assert_eq!(read_by(&look), Some((12, Role::Lookup, "film.MKV")));
        assert_eq!(read_by(&near(&look)), Some((12, Role::Glimpse, "film.MKV")));
        assert_eq!(near(r"C:\look\film.mkv"), r"C:\look\film.mkv");
        // A name may say nothing, or what is no kind of file.
        for name in [None, Some("watch"), Some("a.b c"), Some("Dr. Strange")] {
            assert_eq!(addresses(3, name).0, "kadro://3/film");
        }
        assert_eq!(read_by("http://127.0.0.1/12/film.mkv"), None);
    }

    /// How a remote film plays over a bad connection. See `kadro_viewer`.
    #[test]
    #[ignore = "takes minutes and a film"]
    fn smooth() {
        engine::begin();
        kadro_mf::watch().unwrap();
        kadro_mf::decode_sounds().unwrap();
        kadro_mf::decode_at_any_speed().unwrap();
        kadro_mf::give(given);
        let core = start(None, None).unwrap();
        compare(&core.streams, |url, watched| {
            let Some(stream) = watched.stream() else {
                return watch(&Playback::open(url), watched);
            };
            core.runtime.block_on(core.streams.unpack(stream));
            let (address, _) = addresses(stream, Some(url));
            attend(&core, stream, address.clone());
            watch(&Playback::open(&address), watched)
        });
    }
}
