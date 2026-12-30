//! A line to a server, that can go bad.

use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU16, AtomicU64, Ordering},
    },
    time::Duration,
};

use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{
        TcpListener, TcpStream,
        tcp::{OwnedReadHalf, OwnedWriteHalf},
    },
    sync::{mpsc, watch},
    time::{Instant, sleep_until},
};

/// What goes over the line in one go.
const CHUNK: usize = 16 * 1024;
/// The clocks of some systems wake up as much too late. The line makes up for it.
const LATE: Duration = Duration::from_millis(20);

pub struct Relay {
    pub port: u16,
    line: Arc<Line>,
}

struct Line {
    /// The port of the server.
    to: AtomicU16,
    /// Added on either way.
    delay: Duration,
    /// Bytes a second from the server, for all connections together. 0 is as
    /// fast as it goes.
    speed: AtomicU64,
    /// When there is room for more.
    free: Mutex<Instant>,
    /// Told to hang up, and to say nothing any more.
    hang_up: watch::Sender<()>,
    fall_silent: watch::Sender<()>,
    /// Nobody gets through.
    down: AtomicBool,
    made: AtomicU64,
}

impl Relay {
    pub async fn to(port: u16, delay: Duration) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let own = listener.local_addr().unwrap().port();
        let line = Arc::new(Line {
            to: AtomicU16::new(port),
            delay,
            speed: AtomicU64::new(0),
            free: Mutex::new(Instant::now()),
            hang_up: watch::Sender::new(()),
            fall_silent: watch::Sender::new(()),
            down: AtomicBool::new(false),
            made: AtomicU64::new(0),
        });
        let accepting = line.clone();
        tokio::spawn(async move {
            while let Ok((client, _)) = listener.accept().await {
                if !accepting.down.load(Ordering::Relaxed) {
                    tokio::spawn(accepting.clone().carry(client));
                }
            }
        });
        Relay { port: own, line }
    }

    /// Bytes a second.
    pub fn limit(&self, speed: u64) {
        self.line.speed.store(speed, Ordering::Relaxed);
    }

    /// Ends all connections there are.
    pub fn hang_up(&self) {
        self.line.hang_up.send_replace(());
    }

    /// Has nothing come any more on the connections there are, as after a change
    /// of networks.
    pub fn fall_silent(&self) {
        self.line.fall_silent.send_replace(());
    }

    pub fn go_down(&self, down: bool) {
        self.line.down.store(down, Ordering::Relaxed);
        if down {
            self.hang_up();
        }
    }

    /// Leads to another server from now on.
    pub fn lead_to(&self, port: u16) {
        self.line.to.store(port, Ordering::Relaxed);
        self.hang_up();
    }

    /// How many connections there were.
    pub fn made(&self) -> u64 {
        self.line.made.load(Ordering::Relaxed)
    }
}

impl Line {
    async fn carry(self: Arc<Self>, client: TcpStream) {
        let to = ("127.0.0.1", self.to.load(Ordering::Relaxed));
        let Ok(server) = TcpStream::connect(to).await else { return };
        self.made.fetch_add(1, Ordering::Relaxed);
        client.set_nodelay(true).unwrap();
        server.set_nodelay(true).unwrap();
        let (mut hang_up, mut fall_silent) = (self.hang_up.subscribe(), self.fall_silent.subscribe());
        let (from_client, to_client) = client.into_split();
        let (from_server, to_server) = server.into_split();
        let both = async {
            tokio::select! {
                _ = self.one_way(from_client, to_server, false) => {}
                _ = self.one_way(from_server, to_client, true) => {}
            }
        };
        tokio::select! {
            _ = both => {}
            _ = hang_up.changed() => {}
            _ = fall_silent.changed() => {
                // Both ends stay as they are.
                hang_up.changed().await.ok();
            }
        }
    }

    async fn one_way(&self, mut from: OwnedReadHalf, mut to: OwnedWriteHalf, down: bool) {
        // Little waits in the line, as in a router's queue.
        let (into, mut out) = mpsc::channel::<(Instant, Vec<u8>)>(16);
        let takes = async {
            loop {
                let mut data = vec![0; CHUNK];
                match from.read(&mut data).await {
                    Ok(len) if len > 0 => data.truncate(len),
                    _ => return,
                }
                let speed = self.speed.load(Ordering::Relaxed);
                if down && speed > 0 {
                    let takes = Duration::from_secs_f64(data.len() as f64 / speed as f64);
                    let until = {
                        let mut free = self.free.lock().unwrap();
                        *free = (*free).max(Instant::now() - LATE) + takes;
                        *free
                    };
                    sleep_until(until).await;
                }
                if into.send((Instant::now() + self.delay, data)).await.is_err() {
                    return;
                }
            }
        };
        let gives = async {
            while let Some((at, data)) = out.recv().await {
                sleep_until(at).await;
                if to.write_all(&data).await.is_err() {
                    return;
                }
            }
        };
        tokio::select! {
            _ = takes => {}
            _ = gives => {}
        }
    }
}
