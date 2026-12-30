//! Sun's remote procedure calls (RFC 5531), which NFS is made of: numbered
//! calls and their answers, in any order, over one connection.

use std::{
    collections::HashMap,
    net::{Ipv4Addr, Ipv6Addr, SocketAddr},
    sync::{
        Arc, Mutex,
        atomic::{AtomicU32, Ordering},
    },
    time::{Duration, Instant},
};

use bytes::{Buf, BufMut, Bytes, BytesMut};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{
        TcpSocket, TcpStream, lookup_host,
        tcp::{OwnedReadHalf, OwnedWriteHalf},
    },
    sync::{mpsc, oneshot},
    task::AbortHandle,
    time::timeout,
};

use crate::{Error, Result};

/// How long a server may take to pick up.
const CONNECTS_IN: Duration = Duration::from_secs(5);
/// How long it may take to answer: one may have to wake its disks up first.
const ANSWERS_IN: Duration = Duration::from_secs(20);
/// An answer larger than this is none.
const LARGEST: usize = 4 * 1024 * 1024;
/// The ports below 1024. Only programs with special rights get one on some
/// systems, and servers take that for a proof of honesty.
const TRUSTED: std::ops::Range<u16> = 665..1024;

/// A program on the server, and the version of it.
pub type Program = (u32, u32);

/// Who calls: numbers for the user and the group, which servers believe.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Identity {
    pub user: u32,
    pub group: u32,
}

/// A connection for calls. Several may be under way at once, and one that is
/// given up does no harm.
pub struct Caller {
    out: mpsc::UnboundedSender<Vec<u8>>,
    shared: Arc<Mutex<Shared>>,
    next: AtomicU32,
    identity: Identity,
    tasks: [AbortHandle; 2],
}

#[derive(Default)]
struct Shared {
    calls: HashMap<u32, oneshot::Sender<Bytes>>,
    /// Since when the server has had something to answer, and did not.
    asked: Option<Instant>,
    ended: bool,
}

impl Caller {
    pub async fn connect(host: &str, port: u16, identity: Identity) -> Result<Self> {
        let unreachable = |error: std::io::Error| Error::Unreachable(error.to_string());
        // An address of IPv6 is in brackets.
        let host = host.trim_matches(['[', ']']);
        let addresses = lookup_host((host, port)).await.map_err(unreachable)?;
        let mut last = Error::Unreachable(format!("there is no server {host}"));
        for address in addresses {
            match timeout(CONNECTS_IN, connect(address)).await {
                Ok(Ok(line)) => return Ok(Self::over(line, identity)),
                Ok(Err(error)) => last = unreachable(error),
                Err(_) => last = Error::Unreachable("it does not pick up".into()),
            }
        }
        Err(last)
    }

    fn over(line: TcpStream, identity: Identity) -> Self {
        // Calls are small, and each waits for its answer.
        let _ = line.set_nodelay(true);
        let (from, to) = line.into_split();
        let (out, calls) = mpsc::unbounded_channel();
        let shared = Arc::new(Mutex::new(Shared::default()));
        let hears = tokio::spawn(hear(from, shared.clone())).abort_handle();
        let speaks = tokio::spawn(speak(to, calls)).abort_handle();
        let next = AtomicU32::new(u32::from_ne_bytes(crate::random()));
        Caller { out, shared, next, identity, tasks: [hears, speaks] }
    }

    /// Whether the connection is good for another call. After so long `silent`
    /// it may be dead without having ended.
    pub fn is_good(&self, silent: Duration) -> bool {
        let shared = self.shared.lock().unwrap();
        !shared.ended && shared.asked.is_none_or(|asked| asked.elapsed() < silent)
    }

    pub fn has_ended(&self) -> bool {
        self.shared.lock().unwrap().ended
    }

    /// Calls a procedure, and gives what it answers.
    pub async fn call(&self, program: Program, procedure: u32, args: Args) -> Result<Answer> {
        let ended = || Error::Unreachable("the server hung up".into());
        let number = self.next.fetch_add(1, Ordering::Relaxed);
        let (tell, told) = oneshot::channel();
        {
            let mut shared = self.shared.lock().unwrap();
            if shared.ended {
                return Err(ended());
            }
            shared.calls.insert(number, tell);
            shared.asked.get_or_insert_with(Instant::now);
        }
        let call = self.message(number, program, procedure, args);
        self.out.send(call).map_err(|_| ended())?;
        let answer = timeout(ANSWERS_IN, told).await.map_err(|_| Error::Timeout)?;
        opened(Answer(answer.map_err(|_| ended())?))
    }

    fn message(&self, number: u32, (program, version): Program, procedure: u32, args: Args) -> Vec<u8> {
        const CALL: u32 = 0;
        const RPC: u32 = 2;
        const BY_NUMBERS: u32 = 1;
        // A name is asked for, and nobody needs to know that of this machine.
        let who = Args::default().u32(0).bytes(b"kadro").u32(self.identity.user).u32(self.identity.group);
        let head = Args::default().u32(number).u32(CALL).u32(RPC).u32(program).u32(version).u32(procedure);
        let head = head.u32(BY_NUMBERS).bytes(&who.u32(0).0).u32(0).u32(0);
        let len = head.0.len() + args.0.len();
        // In one piece.
        [&(LAST | len as u32).to_be_bytes()[..], &head.0, &args.0].concat()
    }
}

impl Drop for Caller {
    fn drop(&mut self) {
        self.tasks.iter().for_each(AbortHandle::abort);
    }
}

/// Connects from a port servers trust, where the system gives one.
async fn connect(to: SocketAddr) -> std::io::Result<TcpStream> {
    let socket = || if to.is_ipv4() { TcpSocket::new_v4() } else { TcpSocket::new_v6() };
    let first = u16::from_ne_bytes(crate::random()) % TRUSTED.len() as u16;
    for turn in 0..8 {
        let port = TRUSTED.start + (first + turn * 41) % TRUSTED.len() as u16;
        let from: SocketAddr = match to {
            SocketAddr::V4(_) => (Ipv4Addr::UNSPECIFIED, port).into(),
            SocketAddr::V6(_) => (Ipv6Addr::UNSPECIFIED, port).into(),
        };
        let socket = socket()?;
        match socket.bind(from) {
            Ok(()) => {}
            Err(error) if error.kind() == std::io::ErrorKind::PermissionDenied => break,
            // Somebody has it.
            Err(_) => continue,
        }
        match socket.connect(to).await {
            // It was in use a moment ago.
            Err(error)
                if matches!(
                    error.kind(),
                    std::io::ErrorKind::AddrInUse | std::io::ErrorKind::AddrNotAvailable
                ) => {}
            done => return done,
        }
    }
    socket()?.connect(to).await
}

/// Marks the last piece of a message.
const LAST: u32 = 1 << 31;

async fn speak(mut to: OwnedWriteHalf, mut calls: mpsc::UnboundedReceiver<Vec<u8>>) {
    while let Some(call) = calls.recv().await {
        if to.write_all(&call).await.is_err() {
            break;
        }
    }
}

async fn hear(mut from: OwnedReadHalf, shared: Arc<Mutex<Shared>>) {
    while let Ok(Some(answer)) = message(&mut from).await {
        let mut shared = shared.lock().unwrap();
        shared.asked = None;
        let number = answer.get(..4).map(|number| u32::from_be_bytes(number.try_into().unwrap()));
        // Whoever asked may have given up.
        if let Some(caller) = number.and_then(|number| shared.calls.remove(&number)) {
            let _ = caller.send(answer);
        }
    }
    let mut shared = shared.lock().unwrap();
    shared.ended = true;
    // They notice that nobody will tell them any more.
    shared.calls.clear();
}

/// The next message, which may come in several pieces.
async fn message(from: &mut OwnedReadHalf) -> std::io::Result<Option<Bytes>> {
    let mut data = BytesMut::new();
    loop {
        let mark = from.read_u32().await?;
        let mut left = (mark & !LAST) as usize;
        if data.len() + left > LARGEST {
            return Ok(None);
        }
        data.reserve(left);
        while left > 0 {
            let got = from.read_buf(&mut (&mut data).limit(left)).await?;
            if got == 0 {
                return Ok(None);
            }
            left -= got;
        }
        if mark & LAST != 0 {
            return Ok(Some(data.freeze()));
        }
    }
}

/// What follows the head of an answer, if that is one to go by.
fn opened(mut answer: Answer) -> Result<Answer> {
    let (_, kind) = (answer.u32()?, answer.u32()?);
    if kind != 1 {
        return Err(Error::Protocol("a call for an answer".into()));
    }
    if answer.u32()? != 0 {
        return Err(match answer.u32()? {
            // It does not take who calls, or from where.
            1 => Error::Export,
            _ => Error::Dialect,
        });
    }
    let _ = (answer.u32()?, answer.bytes()?);
    match answer.u32()? {
        0 => Ok(answer),
        // There is no such program, version or procedure.
        1..=3 => Err(Error::Dialect),
        why => Err(Error::Protocol(format!("a call failed: {why}"))),
    }
}

/// What a procedure is called with.
#[derive(Default)]
pub struct Args(Vec<u8>);

impl Args {
    pub fn u32(mut self, value: u32) -> Self {
        self.0.put_u32(value);
        self
    }

    pub fn u64(mut self, value: u64) -> Self {
        self.0.put_u64(value);
        self
    }

    /// Bytes of any length, filled up to a multiple of four.
    pub fn bytes(mut self, value: &[u8]) -> Self {
        self.0.put_u32(value.len() as u32);
        self.0.put_slice(value);
        self.0.resize(self.0.len().next_multiple_of(4), 0);
        self
    }
}

/// What it answers, read from the front.
pub struct Answer(Bytes);

impl Answer {
    fn need(&self, len: usize) -> Result<()> {
        let short = || Error::Protocol("an answer was cut short".into());
        (self.0.len() >= len).then_some(()).ok_or_else(short)
    }

    pub fn u32(&mut self) -> Result<u32> {
        self.need(4)?;
        Ok(self.0.get_u32())
    }

    pub fn u64(&mut self) -> Result<u64> {
        self.need(8)?;
        Ok(self.0.get_u64())
    }

    pub fn yes(&mut self) -> Result<bool> {
        Ok(self.u32()? != 0)
    }

    pub fn bytes(&mut self) -> Result<Bytes> {
        let len = self.u32()? as usize;
        self.need(len)?;
        let data = self.0.split_to(len);
        self.skip(len.wrapping_neg() % 4)?;
        Ok(data)
    }

    pub fn skip(&mut self, len: usize) -> Result<()> {
        self.need(len)?;
        self.0.advance(len);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use tokio::net::TcpListener;

    use super::*;

    const ME: Identity = Identity { user: 1000, group: 100 };

    /// Answers every call with its procedure, those of a pair in the wrong order,
    /// and in pieces.
    async fn server() -> u16 {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        tokio::spawn(async move {
            let (line, _) = listener.accept().await.unwrap();
            let (mut from, mut to) = line.into_split();
            loop {
                let mut pair = Vec::new();
                for _ in 0..2 {
                    let Ok(Some(call)) = message(&mut from).await else { return };
                    pair.push(call);
                }
                for mut call in pair.into_iter().rev() {
                    let number = call.get_u32();
                    let procedure = u32::from_be_bytes(call[16..20].try_into().unwrap());
                    let head = Args::default().u32(number).u32(1).u32(0).u32(0).u32(0);
                    let answer = match procedure {
                        9 => head.u32(3).0,
                        _ => head.u32(0).u32(procedure).bytes(&vec![7; procedure as usize]).0,
                    };
                    let (one, other) = answer.split_at(7);
                    to.write_all(&(one.len() as u32).to_be_bytes()).await.unwrap();
                    to.write_all(one).await.unwrap();
                    to.write_all(&(LAST | other.len() as u32).to_be_bytes()).await.unwrap();
                    to.write_all(other).await.unwrap();
                }
            }
        });
        port
    }

    #[tokio::test]
    async fn tells_answers_apart() {
        let caller = Caller::connect("127.0.0.1", server().await, ME).await.unwrap();
        let ask = async |procedure| {
            let mut answer = caller.call((1, 2), procedure, Args::default()).await?;
            Ok::<_, Error>((answer.u32()?, answer.bytes()?.len()))
        };
        assert_eq!(tokio::join!(ask(5), ask(6)), (Ok((5, 5)), Ok((6, 6))));
        // One nobody waits for any more is in nobody's way.
        let given_up = timeout(Duration::from_millis(50), ask(7)).await;
        assert!(given_up.is_err());
        assert!(caller.is_good(Duration::from_secs(1)) && !caller.is_good(Duration::from_millis(10)));
        assert_eq!(ask(8).await, Ok((8, 8)));
        assert!(caller.is_good(Duration::ZERO));
        assert_eq!(tokio::join!(ask(9), ask(1)), (Err(Error::Dialect), Ok((1, 1))));
    }

    #[tokio::test]
    async fn notices_that_the_server_hung_up() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        tokio::spawn(async move {
            let (line, _) = listener.accept().await.unwrap();
            tokio::time::sleep(Duration::from_millis(50)).await;
            drop(line);
        });
        let caller = Caller::connect("127.0.0.1", port, ME).await.unwrap();
        for _ in 0..2 {
            let gone = caller.call((1, 2), 3, Args::default()).await;
            assert!(matches!(gone, Err(Error::Unreachable(_))));
            assert!(caller.has_ended());
        }
    }

    #[test]
    fn packs_and_unpacks() {
        let args = Args::default().u32(5).bytes(b"films").u64(1 << 40).bytes(b"");
        assert_eq!(args.0.len(), 4 + 4 + 8 + 8 + 4);
        let mut answer = Answer(args.0.into());
        assert_eq!(answer.u32(), Ok(5));
        assert_eq!(answer.bytes().unwrap(), "films");
        assert_eq!(answer.u64(), Ok(1 << 40));
        assert_eq!(answer.bytes().unwrap(), "");
        assert!(answer.u32().is_err());
        assert!(Answer(Bytes::from_static(&[0, 0, 0, 9, 1, 2])).bytes().is_err());
        assert!(Answer(Bytes::from_static(&[255; 8])).bytes().is_err());
    }
}
