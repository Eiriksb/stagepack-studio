//! The threads a map's frames are drawn on: one pool for the whole program, started the first time
//! a frame is drawn, as many as there are cores up to eight, never more.
//!
//! [`each`] runs a number of tasks on the pool and on the thread that asks, and returns once all
//! are done: so the tasks may borrow what the caller holds. Several callers may share the pool at
//! once, as the audience's and the presenter's windows do; each works through its own tasks itself
//! as well, so none waits on another's.

use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Condvar, Mutex, OnceLock};

/// The most threads a frame is drawn on, the asking one among them.
const MOST_THREADS: usize = 8;

/// How many threads a frame is drawn on, if a test has said: 0 for as many as the pool has.
static THREADS_FOR_TESTS: AtomicUsize = AtomicUsize::new(0);

/// A job for a thread of the pool.
type Job = Box<dyn FnOnce() + Send>;

struct Pool {
    /// How many threads draw, the asking one among them.
    threads: usize,
    jobs: Mutex<Sender<Job>>,
}

fn pool() -> &'static Pool {
    static POOL: OnceLock<Pool> = OnceLock::new();
    POOL.get_or_init(|| {
        let threads = std::thread::available_parallelism().map_or(1, std::num::NonZero::get).clamp(1, MOST_THREADS);
        start(threads, |at, work| std::thread::Builder::new().name(format!("map frames {at}")).spawn(work).map(drop))
    })
}

/// A pool of up to `wanted` threads, the asking one among them, each of the others started by
/// `spawn` with its number and its work: only those that started are counted, so that no job is
/// sent for a thread that isn't there to take it.
fn start(wanted: usize, spawn: impl Fn(usize, Box<dyn FnOnce() + Send>) -> std::io::Result<()>) -> Pool {
    let (jobs, taken) = channel::<Job>();
    let taken = Arc::new(Mutex::new(taken));
    let mut threads = 1;
    for at in 1..wanted {
        let taken = taken.clone();
        let work = Box::new(move || {
            loop {
                let job = taken.lock().unwrap_or_else(std::sync::PoisonError::into_inner).recv();
                match job {
                    Ok(job) => job(),
                    Err(_) => return,
                }
            }
        });
        if spawn(at, work).is_ok() {
            threads += 1;
        }
    }
    Pool { threads, jobs: Mutex::new(jobs) }
}

/// Has frames drawn on `threads` threads, the asking one among them, or on as many as the pool has
/// for 0: for the tests that time a frame on fewer cores than the computer has.
#[doc(hidden)]
pub fn set_map_draw_threads(threads: usize) {
    THREADS_FOR_TESTS.store(threads, Ordering::SeqCst);
}

/// How many threads a frame is drawn on.
pub(crate) fn threads() -> usize {
    let most = pool().threads;
    match THREADS_FOR_TESTS.load(Ordering::SeqCst) {
        0 => most,
        some => some.min(most),
    }
}

/// What the tasks of one [`each`] share: the next to take, and how many helpers are at work and
/// whether more may start.
struct Tasks {
    next: AtomicUsize,
    count: usize,
    /// The task to run, as a pointer that lives only until `each` returns: a helper uses it only
    /// while `at_work` counts it and `closed` is false when it began.
    run: *const (dyn Fn(usize) + Sync),
    state: Mutex<(usize, bool)>,
    done: Condvar,
    panicked: Mutex<Option<Box<dyn std::any::Any + Send>>>,
}

// SAFETY: `run` points at a closure that is `Sync`, and is used only while `each` waits for it.
unsafe impl Send for Tasks {}
// SAFETY: as above.
unsafe impl Sync for Tasks {}

impl Tasks {
    /// Takes and runs tasks until none are left.
    fn work(&self) {
        loop {
            let at = self.next.fetch_add(1, Ordering::SeqCst);
            if at >= self.count {
                return;
            }
            // SAFETY: `each` doesn't return while anyone works through its tasks.
            let run = unsafe { &*self.run };
            if let Err(panic) = catch_unwind(AssertUnwindSafe(|| run(at))) {
                self.panicked.lock().unwrap_or_else(std::sync::PoisonError::into_inner).get_or_insert(panic);
            }
        }
    }
}

/// Runs `run(0)` to `run(count - 1)`, each once, on [`threads`] threads, this one among them, and
/// returns once all are done. A task that panics has `each` panic once all are done.
pub(crate) fn each(count: usize, run: &(dyn Fn(usize) + Sync)) {
    each_after(count, || {}, run);
}

/// As [`each`], but this thread does `first` before it joins in the tasks, which the pool's
/// threads begin on meanwhile.
pub(crate) fn each_after(count: usize, first: impl FnOnce(), run: &(dyn Fn(usize) + Sync)) {
    let threads = threads().min(count.max(1));
    if threads <= 1 {
        first();
        (0..count).for_each(run);
        return;
    }
    // SAFETY: the lifetime is only widened for as long as this function waits, below, for every
    // helper that began to finish, and none begins after it's closed.
    let run: *const (dyn Fn(usize) + Sync + 'static) = unsafe { std::mem::transmute::<*const (dyn Fn(usize) + Sync + '_), *const (dyn Fn(usize) + Sync + 'static)>(run) };
    let tasks = Arc::new(Tasks { next: AtomicUsize::new(0), count, run, state: Mutex::new((0, false)), done: Condvar::new(), panicked: Mutex::new(None) });
    {
        let jobs = pool().jobs.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        for _ in 1..threads {
            let tasks = tasks.clone();
            let job: Job = Box::new(move || {
                {
                    let mut state = tasks.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                    if state.1 {
                        return;
                    }
                    state.0 += 1;
                }
                tasks.work();
                let mut state = tasks.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                state.0 -= 1;
                tasks.done.notify_all();
            });
            jobs.send(job).ok();
        }
    }
    // A panic in `first` still waits for the helpers, which borrow what the caller holds.
    let first = catch_unwind(AssertUnwindSafe(first));
    tasks.work();
    let mut state = tasks.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    state.1 = true;
    while state.0 > 0 {
        state = tasks.done.wait(state).unwrap_or_else(std::sync::PoisonError::into_inner);
    }
    drop(state);
    if let Err(panic) = first {
        resume_unwind(panic);
    }
    if let Some(panic) = tasks.panicked.lock().unwrap_or_else(std::sync::PoisonError::into_inner).take() {
        resume_unwind(panic);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pool_counts_only_the_threads_that_started() {
        let none = start(8, |_, _| Err(std::io::Error::other("no threads")));
        assert_eq!(none.threads, 1, "the asking thread alone");
        // Of threads 1 to 7, the even ones start.
        let some = start(8, |at, work| if at % 2 == 0 { std::thread::Builder::new().spawn(work).map(drop) } else { Err(std::io::Error::other("no thread")) });
        assert_eq!(some.threads, 4);
    }

    #[test]
    fn each_task_runs_once_and_may_borrow() {
        let seen: Vec<AtomicUsize> = (0..1000).map(|_| AtomicUsize::new(0)).collect();
        each(seen.len(), &|at| {
            seen[at].fetch_add(1, Ordering::SeqCst);
        });
        assert!(seen.iter().all(|count| count.load(Ordering::SeqCst) == 1));
    }

    #[test]
    fn callers_share_the_pool_at_once() {
        std::thread::scope(|scope| {
            for _ in 0..4 {
                scope.spawn(|| {
                    for _ in 0..50 {
                        let total = AtomicUsize::new(0);
                        each(64, &|at| {
                            total.fetch_add(at, Ordering::SeqCst);
                        });
                        assert_eq!(total.load(Ordering::SeqCst), 64 * 63 / 2);
                    }
                });
            }
        });
    }
}
