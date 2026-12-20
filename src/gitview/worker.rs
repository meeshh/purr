//! A thread that runs git for one git view, so a slow `git status` or a push never blocks the window. It
//! refreshes on its own every few seconds while the view is on screen, and wakes the window when it has news.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::thread;
use std::time::Duration;

use crate::git::Repo;
use crate::git::ops::Op;

use super::model::{Content, Snapshot, Target};

/// How often the view checks for changes made outside it (an editor saving, a commit in a shell).
const POLL: Duration = Duration::from_secs(2);

pub enum Job {
    Refresh,
    Load(Target),
    Run(Op),
    /// Show only what changed since this commit (or everything, with None).
    Base(Option<String>),
}

pub enum Reply {
    Snapshot(Result<Snapshot, String>),
    Loaded(Target, Result<Content, String>),
    Done(Op, Result<String, String>),
}

/// Wakes the window's event loop so it redraws and picks up replies.
pub type Wake = Box<dyn Fn() + Send>;

pub struct Worker {
    jobs: Sender<Job>,
    replies: Receiver<Reply>,
    visible: Arc<AtomicBool>,
}

impl Worker {
    pub fn start(repo: Repo, wake: Wake) -> Worker {
        let (jobs, job_rx) = channel();
        let (reply_tx, replies) = channel();
        let visible = Arc::new(AtomicBool::new(true));
        let seen = visible.clone();
        thread::Builder::new()
            .name("purr-git".into())
            .spawn(move || run(&repo, &job_rx, &Out { tx: reply_tx, wake }, &seen))
            .expect("spawn the git thread");
        Worker { jobs, replies, visible }
    }

    pub fn send(&self, job: Job) {
        let _ = self.jobs.send(job);
    }

    pub fn replies(&self) -> impl Iterator<Item = Reply> + '_ {
        self.replies.try_iter()
    }

    pub fn set_visible(&self, on: bool) {
        self.visible.store(on, Ordering::Relaxed);
    }
}

struct Out {
    tx: Sender<Reply>,
    wake: Wake,
}

impl Out {
    fn send(&self, reply: Reply) -> bool {
        let ok = self.tx.send(reply).is_ok();
        (self.wake)();
        ok
    }
}

/// What the thread last told the view, so it only sends what changed.
#[derive(Default)]
struct Seen {
    snapshot: Option<Snapshot>,
    loaded: Option<(Target, Result<Content, String>)>,
    base: Option<String>,
}

/// The thread's loop. It ends when the view (and so the job sender) is dropped.
fn run(repo: &Repo, jobs: &Receiver<Job>, out: &Out, visible: &AtomicBool) {
    let mut seen = Seen::default();
    loop {
        let first = match jobs.recv_timeout(POLL) {
            Ok(job) => job,
            Err(RecvTimeoutError::Timeout) if visible.load(Ordering::Relaxed) => Job::Refresh,
            Err(RecvTimeoutError::Timeout) => continue,
            Err(RecvTimeoutError::Disconnected) => return,
        };
        let mut batch = vec![first];
        batch.extend(jobs.try_iter());
        if !seen.work(repo, batch, out) {
            return;
        }
    }
}

impl Seen {
    /// Runs a batch of jobs. Only the newest load matters, and one refresh covers any number asked for.
    /// False once the view is gone.
    fn work(&mut self, repo: &Repo, batch: Vec<Job>, out: &Out) -> bool {
        let newest_load = batch.iter().rposition(|j| matches!(j, Job::Load(_)));
        let mut refresh = false;
        for (i, job) in batch.into_iter().enumerate() {
            let alive = match job {
                Job::Refresh => {
                    refresh = true;
                    true
                }
                Job::Base(base) => {
                    self.base = base;
                    self.snapshot = None;
                    refresh = true;
                    true
                }
                Job::Load(t) if Some(i) == newest_load => self.load(repo, t, out),
                Job::Load(_) => true,
                Job::Run(op) => {
                    refresh = true;
                    let result = op.run(repo);
                    out.send(Reply::Done(op, result))
                }
            };
            if !alive {
                return false;
            }
        }
        !refresh || self.refresh(repo, out)
    }

    fn load(&mut self, repo: &Repo, target: Target, out: &Out) -> bool {
        let content = target.load(repo);
        self.loaded = Some((target.clone(), content.clone()));
        out.send(Reply::Loaded(target, content))
    }

    /// A new snapshot, and the shown target read again, each sent only if it changed.
    fn refresh(&mut self, repo: &Repo, out: &Out) -> bool {
        let snap = Snapshot::read(repo, self.base.as_deref());
        let changed = match &snap {
            Ok(s) => self.snapshot.as_ref() != Some(s),
            Err(_) => true,
        };
        if changed {
            self.snapshot = snap.as_ref().ok().cloned();
            if !out.send(Reply::Snapshot(snap)) {
                return false;
            }
        }
        let Some((target, before)) = self.loaded.take() else { return true };
        let now = target.load(repo);
        let alive = now == before || out.send(Reply::Loaded(target.clone(), now.clone()));
        self.loaded = Some((target, now));
        alive
    }
}
