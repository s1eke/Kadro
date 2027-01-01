//! The pictures over the seek bar. They are taken one after the other, and
//! where the user points now comes first.

use std::{
    pin::pin,
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};

use tokio::{sync::OwnedMutexGuard, time::timeout};

use crate::stills::Stills;

/// How long a picture may take once the user points elsewhere. On a fast line it
/// is done by then, and shows where they came by.
const LEFT_BEHIND: Duration = Duration::from_millis(700);

/// Has somebody give up the picture they take, from another thread.
type Stop = Box<dyn Fn() + Send>;

/// What pictures are taken out of.
pub trait Source: Send + 'static {
    fn stopper(&self) -> Stop;
}

impl Source for Stills {
    fn stopper(&self) -> Stop {
        let stopper = Stills::stopper(self);
        Box::new(move || stopper.stop())
    }
}

/// Those of one video.
pub struct Glimpses<S = Stills> {
    /// The number of the last one asked for.
    last: AtomicU64,
    /// Open from the first picture on.
    source: Arc<tokio::sync::Mutex<Option<S>>>,
    /// Since when one is being taken, and what stops that, until it does.
    under_way: Mutex<Option<(Instant, Stop)>>,
}

impl<S> Default for Glimpses<S> {
    fn default() -> Self {
        Glimpses { last: AtomicU64::new(0), source: Arc::default(), under_way: Mutex::default() }
    }
}

impl<S: Source> Glimpses<S> {
    /// Asks for a picture, and waits until it can be taken. There is no turn if
    /// another one is asked for meanwhile.
    pub fn ask(self: &Arc<Self>) -> impl Future<Output = Option<Turn<S>>> + Send + use<S> {
        let glimpses = self.clone();
        let number = glimpses.last.fetch_add(1, Ordering::Relaxed) + 1;
        async move {
            let mut turn = pin!(glimpses.source.clone().lock_owned());
            let source = match timeout(glimpses.left(), turn.as_mut()).await {
                Ok(source) => source,
                Err(_) => {
                    if glimpses.is_last(number) {
                        glimpses.stop();
                    }
                    turn.await
                }
            };
            glimpses.is_last(number).then(|| Turn { glimpses: glimpses.clone(), number, source })
        }
    }

    fn is_last(&self, number: u64) -> bool {
        self.last.load(Ordering::Relaxed) == number
    }

    /// How long the one under way may still take.
    fn left(&self) -> Duration {
        let under_way = self.under_way.lock().unwrap();
        let since = under_way.as_ref().map(|(since, _)| since.elapsed());
        LEFT_BEHIND.saturating_sub(since.unwrap_or_default())
    }

    fn stop(&self) {
        if let Some((_, stop)) = self.under_way.lock().unwrap().take() {
            stop();
        }
    }

    /// Closes the video, until the next picture. Not on a thread with tasks.
    pub fn close(&self) {
        // Nobody waits for those asked for any more.
        self.last.fetch_add(1, Ordering::Relaxed);
        self.stop();
        self.source.blocking_lock().take();
    }
}

/// It is somebody's turn to take a picture.
pub struct Turn<S = Stills> {
    glimpses: Arc<Glimpses<S>>,
    number: u64,
    source: OwnedMutexGuard<Option<S>>,
}

impl<S: Source> Turn<S> {
    /// Takes it, and opens the video if it is not open. Gives nothing if another
    /// one is asked for before it gets that far.
    pub fn take<P, E>(
        mut self,
        open: impl FnOnce() -> Result<S, E>,
        take: impl FnOnce(&S) -> Result<P, E>,
    ) -> Result<Option<P>, E> {
        let source = match self.source.take() {
            Some(source) => source,
            None => open()?,
        };
        let under_way = || self.glimpses.under_way.lock().unwrap();
        *under_way() = Some((Instant::now(), source.stopper()));
        let taken = match self.glimpses.is_last(self.number) {
            true => take(&source).map(Some),
            false => Ok(None),
        };
        let stopped = under_way().take().is_none();
        // One that failed may do so for good, and one that was stopped does,
        // even if that came too late: the next one opens it anew.
        *self.source = (taken.is_ok() && !stopped).then_some(source);
        taken
    }
}

#[cfg(test)]
mod tests {
    use std::{
        sync::atomic::{AtomicBool, AtomicUsize},
        thread::sleep,
    };

    use tokio::{
        runtime::Runtime,
        task::{JoinHandle, spawn_blocking},
    };

    use super::*;

    const SHORT: Duration = Duration::from_millis(10);
    const FOREVER: Duration = Duration::from_secs(60);

    /// A video whose pictures take as long as the test says.
    #[derive(Default)]
    struct Fake(Arc<AtomicBool>);

    impl Source for Fake {
        fn stopper(&self) -> Stop {
            let stopped = self.0.clone();
            Box::new(move || stopped.store(true, Ordering::Relaxed))
        }
    }

    impl Fake {
        /// Notices only every now and then that it was stopped.
        fn picture(&self, takes: Duration) -> Result<(), &'static str> {
            let begun = Instant::now();
            while begun.elapsed() < takes {
                if self.0.load(Ordering::Relaxed) {
                    return Err("stopped");
                }
                sleep(takes.min(Duration::from_millis(50)));
            }
            Ok(())
        }
    }

    /// Somebody who points here and there.
    struct User {
        runtime: Runtime,
        glimpses: Arc<Glimpses<Fake>>,
        /// How long it takes to open the video, and how often that was done.
        opening: Duration,
        opened: Arc<AtomicUsize>,
    }

    impl User {
        fn new() -> Self {
            User {
                runtime: Runtime::new().unwrap(),
                glimpses: Arc::default(),
                opening: Duration::ZERO,
                opened: Arc::default(),
            }
        }

        /// Asks for a picture that takes so long, and looks at it for a moment.
        fn points(&self, takes: Duration) -> JoinHandle<Result<Option<()>, &'static str>> {
            let (turn, opening, opened) = (self.glimpses.ask(), self.opening, self.opened.clone());
            let taken = self.runtime.spawn(async move {
                let Some(turn) = turn.await else {
                    return Ok(None);
                };
                let taken = spawn_blocking(move || {
                    let open = || {
                        sleep(opening);
                        opened.fetch_add(1, Ordering::Relaxed);
                        Ok(Fake::default())
                    };
                    turn.take(open, |video| video.picture(takes))
                });
                taken.await.unwrap()
            });
            sleep(Duration::from_millis(30));
            taken
        }

        /// Waits until a picture is being taken.
        fn sees_one_under_way(&self) {
            let begun = Instant::now();
            while self.glimpses.under_way.lock().unwrap().is_none() {
                assert!(begun.elapsed() < Duration::from_secs(10), "none is");
                sleep(Duration::from_millis(1));
            }
        }

        fn gets(
            &self,
            taken: JoinHandle<Result<Option<()>, &'static str>>,
        ) -> Result<Option<()>, &'static str> {
            self.runtime.block_on(taken).unwrap()
        }
    }

    #[test]
    fn passes_over_what_lies_between() {
        let user = User::new();
        let first = user.points(LEFT_BEHIND / 2);
        user.sees_one_under_way();
        let between = [user.points(SHORT), user.points(SHORT)];
        let last = user.points(SHORT);
        assert_eq!(user.gets(first), Ok(Some(())));
        assert_eq!(between.map(|taken| user.gets(taken)), [Ok(None), Ok(None)]);
        assert_eq!(user.gets(last), Ok(Some(())));
        assert_eq!(user.opened.load(Ordering::Relaxed), 1);
    }

    #[test]
    fn gives_up_what_takes_long_once_the_user_points_elsewhere() {
        let user = User::new();
        let begun = Instant::now();
        let first = user.points(FOREVER);
        user.sees_one_under_way();
        let between = user.points(FOREVER);
        let last = user.points(SHORT);
        assert_eq!(user.gets(first), Err("stopped"));
        assert_eq!(user.gets(between), Ok(None));
        assert_eq!(user.gets(last), Ok(Some(())));
        let took = begun.elapsed();
        assert!(took >= LEFT_BEHIND && took < LEFT_BEHIND * 2, "{took:?}");
        assert_eq!(user.opened.load(Ordering::Relaxed), 2);
    }

    #[test]
    fn passes_over_the_first_if_the_video_takes_long_to_open() {
        let opening = LEFT_BEHIND + Duration::from_millis(200);
        let user = User { opening, ..User::new() };
        let begun = Instant::now();
        let first = user.points(FOREVER);
        let last = user.points(SHORT);
        assert_eq!(user.gets(first), Ok(None));
        assert_eq!(user.gets(last), Ok(Some(())));
        let took = begun.elapsed();
        assert!(took < opening + Duration::from_millis(200), "{took:?}");
        assert_eq!(user.opened.load(Ordering::Relaxed), 1);
    }

    #[test]
    fn opens_the_video_anew_when_the_stop_came_too_late() {
        let user = User::new();
        user.glimpses.stop();
        let turn = user.runtime.block_on(user.glimpses.ask()).unwrap();
        let (glimpses, video) = (user.glimpses.clone(), Fake::default());
        let taken = turn.take(
            || Ok(video),
            move |_| {
                glimpses.stop();
                Ok::<_, &str>(())
            },
        );
        assert_eq!(taken, Ok(Some(())));
        let next = user.points(SHORT);
        assert_eq!(user.gets(next), Ok(Some(())));
        assert_eq!(user.opened.load(Ordering::Relaxed), 1);
    }

    #[test]
    fn waits_for_the_one_the_user_stays_with() {
        let user = User::new();
        let only = user.points(LEFT_BEHIND + Duration::from_millis(300));
        assert_eq!(user.gets(only), Ok(Some(())));
    }

    #[test]
    fn closes_without_a_wait() {
        let user = User::new();
        let first = user.points(FOREVER);
        user.sees_one_under_way();
        let second = user.points(FOREVER);
        let begun = Instant::now();
        user.glimpses.close();
        assert!(begun.elapsed() < Duration::from_millis(200), "{:?}", begun.elapsed());
        assert_eq!(user.gets(first), Err("stopped"));
        assert_eq!(user.gets(second), Ok(None));
        // The next one opens it again.
        let next = user.points(SHORT);
        assert_eq!(user.gets(next), Ok(Some(())));
        assert_eq!(user.opened.load(Ordering::Relaxed), 2);
    }

    #[test]
    fn closes_as_soon_as_the_video_is_open() {
        let opening = Duration::from_millis(200);
        let user = User { opening, ..User::new() };
        let first = user.points(FOREVER);
        let begun = Instant::now();
        user.glimpses.close();
        assert!(begun.elapsed() < opening * 2, "{:?}", begun.elapsed());
        assert_eq!(user.gets(first), Ok(None));
    }
}
