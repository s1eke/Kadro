//! A [`File`] as one of Media Foundation's.
//!
//! The loopback interface would do for that. But all that Media Foundation has from an address
//! of the network it keeps once more, in a file of its own.

use std::{
    slice,
    sync::{
        Arc, Condvar, Mutex, MutexGuard, PoisonError,
        mpsc::{Sender, channel},
    },
    thread,
};

use windows::{
    Win32::{
        Foundation::{E_ACCESSDENIED, E_FAIL, E_INVALIDARG, S_OK},
        Media::MediaFoundation::{
            IMFAsyncCallback, IMFAsyncResult, IMFAttributes, IMFByteStream, IMFByteStream_Impl,
            MF_E_NET_READ, MF_E_SHUTDOWN, MFBYTESTREAM_IS_READABLE, MFBYTESTREAM_IS_SEEKABLE,
            MFBYTESTREAM_SEEK_ORIGIN, MFCreateAsyncResult, MFCreateAttributes, MFInvokeCallback, msoBegin,
        },
    },
    core::{BOOL, Error, GUID, IUnknown, Interface, Ref, Result as Answer, implement},
};

use super::File;

/// Who asked for something that takes a moment.
pub struct Who {
    callback: Option<IMFAsyncCallback>,
    state: Option<IUnknown>,
}

// SAFETY: what Media Foundation hands out may be used from any thread.
unsafe impl Send for Who {}

impl Who {
    pub fn new(callback: Ref<IMFAsyncCallback>, state: Ref<IUnknown>) -> Self {
        Who { callback: callback.cloned(), state: state.cloned() }
    }

    /// Tells them what came of it.
    pub fn tell(self, made: Answer<IUnknown>) {
        let status = made.as_ref().err().map_or(S_OK, Error::code);
        let (callback, state) = (self.callback.as_ref(), self.state.as_ref());
        // SAFETY: plain calls on objects that are there.
        let told = unsafe {
            MFCreateAsyncResult(made.as_ref().ok(), callback, state).and_then(|result| {
                result.SetStatus(status)?;
                MFInvokeCallback(&result)
            })
        };
        if let Err(error) = told {
            log::debug!("nobody was told: {error}");
        }
    }
}

/// What they were told.
pub fn told(result: Ref<IMFAsyncResult>) -> Answer<IUnknown> {
    let result = result.ok()?;
    // SAFETY: plain calls on an object that is there.
    unsafe {
        result.GetStatus()?;
        result.GetObject()
    }
}

/// A file that is read no further than it is told to.
pub struct Gate {
    file: Arc<dyn File>,
    way: Mutex<Way>,
    turned: Condvar,
}

#[derive(Clone, Copy, PartialEq)]
enum Way {
    Open,
    Shut,
    /// For good. Nobody is to wait here any more.
    Left,
}

impl Gate {
    pub fn new(file: Arc<dyn File>) -> Self {
        Gate { file, way: Mutex::new(Way::Open), turned: Condvar::new() }
    }

    /// Has who reads wait, or go on.
    pub fn shut(&self, shut: bool) {
        self.turn(if shut { Way::Shut } else { Way::Open });
    }

    /// Whether nobody is to read it any more.
    pub fn is_left(&self) -> bool {
        *lock(&self.way) == Way::Left
    }

    fn turn(&self, to: Way) {
        let mut way = lock(&self.way);
        if *way != Way::Left && *way != to {
            *way = to;
            self.turned.notify_all();
        }
    }
}

impl File for Gate {
    fn size(&self) -> Option<u64> {
        self.file.size()
    }

    fn read(&self, pos: u64, into: &mut [u8]) -> Option<usize> {
        let way = lock(&self.way);
        drop(self.turned.wait_while(way, |way| *way == Way::Shut));
        self.file.read(pos, into)
    }

    fn stop(&self) {
        self.turn(Way::Left);
        self.file.stop();
    }
}

/// How many bytes were read, in what is told of that.
const READ: GUID = GUID::from_u128(0x1f2c2f0e_6d0b_4b0a_9d53_5d7a0f6d2c11);

/// A number, as an object.
fn count(read: usize) -> Answer<IUnknown> {
    let mut told = None;
    // SAFETY: plain calls on an object of its own.
    unsafe {
        MFCreateAttributes(&mut told, 1)?;
        let told = told.ok_or(Error::from(E_FAIL))?;
        told.SetUINT32(&READ, read as u32)?;
        told.cast()
    }
}

/// The file.
#[implement(IMFByteStream)]
struct Bytes {
    size: u64,
    pos: Mutex<u64>,
    /// To the thread that reads. There is none once it was closed.
    asks: Mutex<Option<Sender<Ask>>>,
}

/// Something to be read.
struct Ask {
    from: u64,
    into: *mut u8,
    len: usize,
    done: Done,
}

// SAFETY: the buffer is there until the one who asked was told, and nobody else uses it.
unsafe impl Send for Ask {}

/// How that is told.
enum Done {
    Later(Who),
    Now(Sender<Option<usize>>),
}

/// Opens it. It waits until the size is known.
pub fn open(file: Arc<dyn File>) -> Answer<IMFByteStream> {
    let size = file.size().ok_or(MF_E_NET_READ)?;
    let (asks, asked) = channel();
    let reads = move || {
        for Ask { from, into, len, done } in asked {
            // SAFETY: see `Ask`.
            let read = file.read(from, unsafe { slice::from_raw_parts_mut(into, len) });
            match done {
                Done::Now(done) => drop(done.send(read)),
                Done::Later(who) => who.tell(read.map_or(Err(MF_E_NET_READ.into()), count)),
            }
        }
    };
    let begun = thread::Builder::new().name("kadro-film".into()).spawn(reads);
    begun.map_err(|_| Error::from(E_FAIL))?;
    Ok(Bytes { size, pos: Mutex::new(0), asks: Mutex::new(Some(asks)) }.into())
}

pub fn lock<T>(what: &Mutex<T>) -> MutexGuard<'_, T> {
    what.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Bytes {
    /// Has up to `len` bytes read from where it is, and goes on behind them.
    fn ask(&self, into: *mut u8, len: u32, done: Done) -> Answer<()> {
        let asks = lock(&self.asks);
        let asks = asks.as_ref().ok_or(MF_E_SHUTDOWN)?;
        let mut pos = lock(&self.pos);
        let len = self.size.saturating_sub(*pos).min(len.into());
        let ask = Ask { from: *pos, into, len: len as usize, done };
        *pos += len;
        asks.send(ask).map_err(|_| MF_E_SHUTDOWN.into())
    }
}

/// The interface's own words are at
/// <https://learn.microsoft.com/windows/win32/api/mfobjects/nn-mfobjects-imfbytestream>.
impl IMFByteStream_Impl for Bytes_Impl {
    fn GetCapabilities(&self) -> Answer<u32> {
        Ok(MFBYTESTREAM_IS_READABLE | MFBYTESTREAM_IS_SEEKABLE)
    }

    fn GetLength(&self) -> Answer<u64> {
        Ok(self.size)
    }

    fn SetLength(&self, _: u64) -> Answer<()> {
        Err(E_ACCESSDENIED.into())
    }

    fn GetCurrentPosition(&self) -> Answer<u64> {
        Ok(*lock(&self.pos))
    }

    fn SetCurrentPosition(&self, pos: u64) -> Answer<()> {
        *lock(&self.pos) = pos;
        Ok(())
    }

    fn IsEndOfStream(&self) -> Answer<BOOL> {
        Ok((*lock(&self.pos) >= self.size).into())
    }

    fn Read(&self, into: *mut u8, len: u32, read: *mut u32) -> Answer<()> {
        let (done, came) = channel();
        self.ask(into, len, Done::Now(done))?;
        let came = came.recv().ok().flatten().ok_or(MF_E_NET_READ)?;
        // SAFETY: the caller's, as is the buffer.
        unsafe { read.write(came as u32) };
        Ok(())
    }

    fn BeginRead(
        &self,
        into: *mut u8,
        len: u32,
        callback: Ref<IMFAsyncCallback>,
        state: Ref<IUnknown>,
    ) -> Answer<()> {
        self.ask(into, len, Done::Later(Who::new(callback, state)))
    }

    fn EndRead(&self, result: Ref<IMFAsyncResult>) -> Answer<u32> {
        // SAFETY: a plain call.
        unsafe { told(result)?.cast::<IMFAttributes>()?.GetUINT32(&READ) }
    }

    fn Write(&self, _: *const u8, _: u32) -> Answer<u32> {
        Err(E_ACCESSDENIED.into())
    }

    fn BeginWrite(&self, _: *const u8, _: u32, _: Ref<IMFAsyncCallback>, _: Ref<IUnknown>) -> Answer<()> {
        Err(E_ACCESSDENIED.into())
    }

    fn EndWrite(&self, _: Ref<IMFAsyncResult>) -> Answer<u32> {
        Err(E_ACCESSDENIED.into())
    }

    fn Seek(&self, from: MFBYTESTREAM_SEEK_ORIGIN, by: i64, _: u32) -> Answer<u64> {
        let mut pos = lock(&self.pos);
        let from = if from == msoBegin { 0 } else { *pos };
        *pos = from.checked_add_signed(by).ok_or(E_INVALIDARG)?;
        Ok(*pos)
    }

    fn Flush(&self) -> Answer<()> {
        Ok(())
    }

    fn Close(&self) -> Answer<()> {
        lock(&self.asks).take();
        Ok(())
    }
}
