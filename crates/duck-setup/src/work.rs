//! What takes long runs in a thread of its own, so that the window always answers.

use crate::disc::{About, Discs, Place, Trouble};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::{Builder, JoinHandle};
use std::time::{Duration, Instant};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Progress {
    pub done: u64,
    pub all: u64,
    pub file: String,
}

/// A disc that can be copied.
pub struct Good<F> {
    pub place: Place,
    pub about: About,
    pub found: Arc<F>,
}

pub enum News<F> {
    Drives(Vec<Place>),
    Looked { place: Place, result: Result<Good<F>, Trouble> },
    Copied(Result<(), Trouble>),
    /// `None`: the player stopped it.
    Listed(Result<Option<String>, Trouble>),
}

/// What only one thread at a time may do.
struct Job {
    number: u32,
    thread: JoinHandle<()>,
    stop: Arc<AtomicBool>,
}

pub struct Worker<D: Discs> {
    discs: Arc<D>,
    tell: Sender<(u32, News<D::Found>)>,
    hear: Receiver<(u32, News<D::Found>)>,
    /// Looking at a disc, copying it or making a list of it.
    job: Option<Job>,
    /// Another one for the drives: a sleepy drive holds up nothing else.
    search: Option<Job>,
    /// Somebody waits for what the search finds.
    is_awaited: bool,
    jobs: u32,
    progress: Arc<Mutex<Progress>>,
}

impl<D: Discs> Worker<D> {
    pub fn new(discs: D) -> Self {
        let (tell, hear) = channel();
        Self { discs: Arc::new(discs), tell, hear, job: None, search: None, is_awaited: false, jobs: 0, progress: Arc::default() }
    }

    /// For another thread that wants to read something.
    pub fn discs(&self) -> Arc<D> {
        self.discs.clone()
    }

    pub fn progress(&self) -> Progress {
        self.progress.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }

    fn begin(&mut self, work: impl FnOnce(&D, &AtomicBool) -> News<D::Found> + Send + 'static) -> Option<Job> {
        self.jobs += 1;
        let (number, stop) = (self.jobs, Arc::new(AtomicBool::new(false)));
        let (discs, tell, its_stop) = (self.discs.clone(), self.tell.clone(), stop.clone());
        let work = move || {
            let news = work(&discs, &its_stop);
            // Nobody hears it any more if the window is closed.
            let _ = tell.send((number, news));
        };
        let thread = Builder::new().name("setup".into()).spawn(work).ok()?;
        Some(Job { number, thread, stop })
    }

    pub fn search(&mut self) {
        self.is_awaited = true;
        // The last search may still wait for a drive. Then what it finds counts.
        if self.search.as_ref().is_none_or(|s| s.thread.is_finished()) {
            self.search = self.begin(|discs, _| News::Drives(discs.drives()));
        }
    }

    /// Forgets what was looked at before. False if the system gives no thread.
    pub fn look_at(&mut self, path: PathBuf) -> bool {
        self.job = self.begin(move |discs, _| {
            let place = Place::of(path);
            let result = discs.look_at(&place).map(|(about, found)| Good { place: place.clone(), about, found: Arc::new(found) });
            News::Looked { place, result }
        });
        self.job.is_some()
    }

    pub fn copy(&mut self, good: &Good<D::Found>, to: PathBuf) -> bool {
        let (place, found, progress) = (good.place.clone(), good.found.clone(), self.no_progress(good.about.bytes));
        self.job = self.begin(move |discs, stop| {
            News::Copied(discs.copy(&place, &found, &to, &mut |done, all, file: &str| note(&progress, stop, done, all, file)))
        });
        self.job.is_some()
    }

    pub fn list(&mut self, path: PathBuf) -> bool {
        let progress = self.no_progress(0);
        self.job = self.begin(move |discs, stop| {
            News::Listed(discs.list(&Place::of(path), &mut |done, all, file: &str| note(&progress, stop, done, all, file)))
        });
        self.job.is_some()
    }

    fn no_progress(&self, all: u64) -> Arc<Mutex<Progress>> {
        *self.progress.lock().unwrap_or_else(PoisonError::into_inner) = Progress { all, ..Progress::default() };
        self.progress.clone()
    }

    /// Copying or listing ends soon after this, and says so itself.
    pub fn stop(&self) {
        self.job.iter().for_each(|job| job.stop.store(true, Ordering::Relaxed));
    }

    /// What came to its end since the last call. An answer nobody waits for any more does not count.
    pub fn news(&mut self) -> Option<Result<News<D::Found>, Trouble>> {
        // In this order: a thread that has ended said everything before.
        let is_over = self.job.as_ref().is_some_and(|job| job.thread.is_finished());
        let is_search_over = self.is_awaited && self.search.as_ref().is_none_or(|job| job.thread.is_finished());
        while let Ok((number, news)) = self.hear.try_recv() {
            let is_wanted = |job: &Option<Job>| job.as_ref().is_some_and(|job| job.number == number);
            if is_wanted(&self.job) {
                self.job = None;
                return Some(Ok(news));
            }
            if is_wanted(&self.search) {
                (self.search, self.is_awaited) = (None, false);
                return Some(Ok(news));
            }
        }
        if is_over {
            self.job = None;
            return Some(Err(Trouble::Mistake { why: "a thread ended by itself".into() }));
        }
        if is_search_over {
            // It failed, or never began: then there is no drive to offer.
            (self.search, self.is_awaited) = (None, false);
            return Some(Ok(News::Drives(vec![])));
        }
        None
    }

    /// When the window is closed: a half copy is taken away by the thread that made it, so it gets some time for that.
    pub fn end(&mut self) {
        const MOST: Duration = Duration::from_secs(5);
        self.stop();
        let begin = Instant::now();
        while self.job.as_ref().is_some_and(|job| !job.thread.is_finished()) && begin.elapsed() < MOST {
            std::thread::sleep(Duration::from_millis(10));
        }
    }
}

/// Keeps how far it is, and says whether to go on.
fn note(progress: &Mutex<Progress>, stop: &AtomicBool, done: u64, all: u64, file: &str) -> bool {
    let mut now = progress.lock().unwrap_or_else(PoisonError::into_inner);
    (now.done, now.all) = (done, all);
    if now.file != file {
        now.file = file.into();
    }
    !stop.load(Ordering::Relaxed)
}
