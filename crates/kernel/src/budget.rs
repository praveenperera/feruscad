//! Limits on time and triangles for everything that runs inside of them

use std::cell::{Cell, RefCell};
use std::convert::Infallible;
use std::fmt;
use std::sync::Arc;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
#[cfg(not(target_arch = "wasm32"))]
use std::time::Instant;

use crate::error::ShapeError;

/// What a run may use. Work that needs more fails with
/// [`ShapeErrorKind::OverBudget`](crate::ShapeErrorKind::OverBudget)
///
/// The threads that this library works with share it. Work that the caller itself moves to other
/// threads inside of [`run`](Self::run), as in `run(|| pool.install(..))`, has no budget there, so
/// its limits do not hold for it. `pool.install(|| budget.run(..))` keeps them
///
/// Work with parallel steps of its own, from `rayon` or a crate that uses it, belongs in
/// [`outside_budget`] when it is done inside of a run
#[derive(Clone, Debug, Default)]
pub struct Budget {
    /// How long everything together may take. On wasm32 the host must enforce the deadline
    pub time: Option<Duration>,
    /// The most triangles that one solid may have
    pub triangles: Option<usize>,
    /// Another thread sets it to stop the work
    pub stop: Option<Arc<AtomicBool>>,
}

/// After so many small steps, a long search asks whether it may go on. The question costs more than
/// one of the steps
pub(crate) const STEPS: u64 = 1024;

thread_local! {
    /// The small steps of this thread since it last asked
    static STEPPED: Cell<u64> = const { Cell::new(0) };
}

/// Counts small steps of a loop that can be long, and fails once the budget of this thread is used
/// up. A step takes some billionths of a second, and work on two curves counts as [`CURVES`]
///
/// Every loop calls it whose length depends on the shape, unless it goes over the shape only once
#[inline]
pub(crate) fn step(count: usize) -> Result<(), Limit> {
    let steps = STEPPED.get().saturating_add(count as u64);
    if steps < STEPS {
        STEPPED.set(steps);
        return Ok(());
    }
    STEPPED.set(0);
    limit_now().map_or(Ok(()), Err)
}

/// How work asks for its budget, where the same work also has callers that cannot fail
pub(crate) trait Pace {
    /// What ends the work early
    type End;

    /// Counts small steps, as the function [`step`] does
    fn step(count: usize) -> Result<(), Self::End>;
}

/// Ends with the budget of the thread
pub(crate) struct Watched;

impl Pace for Watched {
    type End = Limit;

    #[inline]
    fn step(count: usize) -> Result<(), Limit> {
        step(count)
    }
}

/// Goes on to its end whatever the budget says, so its results are always whole
pub(crate) struct ToTheEnd;

impl Pace for ToTheEnd {
    type End = Infallible;

    #[inline]
    fn step(_: usize) -> Result<(), Infallible> {
        Ok(())
    }
}

/// The steps of a question about two curves, such as where they meet
pub(crate) const CURVES: usize = 32;

/// The limit that a run has come to
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Limit {
    /// The time is over
    Time,
    /// A solid has too many triangles
    Triangles,
    /// Another thread asked to stop
    Stopped,
}

impl fmt::Display for Limit {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Time => "the time of the budget is over",
            Self::Triangles => "a solid has more triangles than the budget allows",
            Self::Stopped => "the run was asked to stop",
        })
    }
}

impl std::error::Error for Limit {}

/// A budget in use
#[derive(Clone, Debug)]
struct Watch {
    #[cfg(not(target_arch = "wasm32"))]
    ends: Option<Instant>,
    triangles: Option<usize>,
    stop: Option<Arc<AtomicBool>>,
    /// The first limit that the run came to. It stays, so nobody can go on by hiding the error
    reached: OnceLock<Limit>,
    /// The budget that this one runs in, which counts too
    outer: Option<Arc<Watch>>,
}

thread_local! {
    static WATCH: RefCell<Option<Arc<Watch>>> = const { RefCell::new(None) };
}

impl Watch {
    /// The limit of this budget, or else of one around it
    ///
    /// Every one around is asked, also when this one is over. Each has to keep a limit of its own, as the
    /// work between two of them can hide this answer
    fn look(&self) -> Option<Limit> {
        let outer = self.outer.as_ref().and_then(|w| w.look());
        if let Some(&limit) = self.reached.get() {
            return Some(limit);
        }
        let is_stopped = self
            .stop
            .as_ref()
            .is_some_and(|s| s.load(Ordering::Relaxed));
        let own = if is_stopped {
            Some(Limit::Stopped)
        } else {
            #[cfg(target_arch = "wasm32")]
            {
                None
            }
            #[cfg(not(target_arch = "wasm32"))]
            self.ends
                .is_some_and(|end| Instant::now() >= end)
                .then_some(Limit::Time)
        };
        own.map(|limit| self.reach(limit)).or(outer)
    }

    /// The same for a solid with so many triangles
    fn look_at(&self, triangles: usize) -> Option<Limit> {
        let outer = self.outer.as_ref().and_then(|w| w.look_at(triangles));
        let own = self
            .triangles
            .is_some_and(|most| triangles > most)
            .then_some(Limit::Triangles);
        own.map(|limit| self.reach(limit)).or(outer)
    }

    /// The time until this budget or one around it is over. None without a limit
    #[cfg(not(target_arch = "wasm32"))]
    fn time_left(&self) -> Option<Duration> {
        let outer = self.outer.as_ref().and_then(|w| w.time_left());
        let own = self
            .ends
            .map(|end| end.saturating_duration_since(Instant::now()));
        own.into_iter().chain(outer).min()
    }

    fn reach(&self, limit: Limit) -> Limit {
        *self.reached.get_or_init(|| limit)
    }

    // each active cap still applies, with a fresh latch only for this attempt
    fn for_attempt(&self) -> Arc<Self> {
        Arc::new(Self {
            outer: self.outer.as_deref().map(Self::for_attempt),
            reached: OnceLock::new(),
            ..self.clone()
        })
    }

    // a flag can clear after the worker sees it. Keep its first observation
    // in the watch that supplied that flag, even under a nested budget
    fn keep_cancellation(&self, trial: &Self) {
        if let Some(&limit @ (Limit::Time | Limit::Stopped)) = trial.reached.get() {
            self.reach(limit);
        }
        if let (Some(outer), Some(inner)) = (&self.outer, &trial.outer) {
            outer.keep_cancellation(inner);
        }
    }
}

/// Puts the budget from before back, also when the work panics
struct Restore(Option<Arc<Watch>>);

impl Drop for Restore {
    fn drop(&mut self) {
        WATCH.with(|w| *w.borrow_mut() = self.0.take());
    }
}

impl Budget {
    /// Wrap work for another thread so it inherits this thread's active budgets,
    /// including their original deadlines and shared stop flags.
    pub fn inherit<T>(work: impl FnOnce() -> T) -> impl FnOnce() -> T {
        let budget = SharedBudget(WATCH.with(|watch| watch.borrow().clone()));
        move || budget.lent_to(work)
    }

    /// Does the work within the limits. Once one of them is reached, the answer is that limit,
    /// whatever the work returns
    pub fn run<R>(&self, work: impl FnOnce() -> R) -> Result<R, Limit> {
        let outer = WATCH.with(|w| w.borrow().clone());
        let watch = Arc::new(Watch {
            #[cfg(not(target_arch = "wasm32"))]
            ends: self.time.and_then(|t| Instant::now().checked_add(t)),
            triangles: self.triangles,
            stop: self.stop.clone(),
            reached: OnceLock::new(),
            outer: outer.clone(),
        });
        let restore = Restore(outer);
        WATCH.with(|w| *w.borrow_mut() = Some(watch.clone()));
        let made = work();
        drop(restore);
        match watch.look() {
            Some(limit) => Err(limit),
            None => Ok(made),
        }
    }

    /// Tries optional work under every active limit and discards its result on failure
    ///
    /// Only the triangle limit is local to this attempt. A timeout or a stop still
    /// ends the enclosing run. A limit already reached prevents the attempt
    pub fn attempt<R>(work: impl FnOnce() -> R) -> Result<R, Limit> {
        let Some(outer) = WATCH.with(|w| w.borrow().clone()) else {
            return Ok(work());
        };
        if let Some(limit) = outer.look() {
            return Err(limit);
        }
        let trial = outer.for_attempt();
        let made = SharedBudget(Some(Arc::clone(&trial))).lent_to(work);
        let hit = trial.look();
        outer.keep_cancellation(&trial);
        match outer.look().or(hit) {
            Some(limit) => Err(limit),
            None => Ok(made),
        }
    }
}

/// Does work that waits for threads of its own, such as that of another crate with `rayon`, with the
/// budget of this thread put aside. Fails when a limit is reached before or after it
///
/// A thread of a pool that waits for others takes on whatever comes, also a whole run of somebody
/// else. That one would count for the budget of this thread otherwise, and be refused for its limits.
/// So the limits do not hold for the work itself either, and a time that is over ends it only once
/// it is done
pub fn outside_budget<R>(work: impl FnOnce() -> R) -> Result<R, Limit> {
    limit_now().map_or(Ok(()), Err)?;
    let made = SharedBudget::hand_out(|_| work());
    limit_now().map_or(Ok(made), Err)
}

/// The limit that the budget of this thread has come to. It stays, so an error that comes with one may
/// only say that the work did not finish, and nothing about the shape
pub fn limit_now() -> Option<Limit> {
    WATCH.with(|w| w.borrow().as_ref().and_then(|w| w.look()))
}

/// Whether the budget of this thread has less time left than this. Work that nobody needs can leave it
/// to the rest then, before the limit ends the whole run
pub(crate) fn is_short_of(time: Duration) -> bool {
    #[cfg(target_arch = "wasm32")]
    {
        let _ = time;
        false
    }
    #[cfg(not(target_arch = "wasm32"))]
    WATCH.with(|w| {
        let left = w.borrow().as_ref().and_then(|w| w.time_left());
        left.is_some_and(|left| left < time)
    })
}

/// Fails once the budget that this thread works in is used up. Long loops ask this now and then
pub fn check_budget() -> Result<(), ShapeError> {
    limit_now().map_or(Ok(()), |limit| Err(limit.into()))
}

/// Fails when a solid with so many triangles goes over the budget
pub(crate) fn check_triangles(count: usize) -> Result<(), Limit> {
    let limit = WATCH.with(|w| w.borrow().as_ref().and_then(|w| w.look_at(count)));
    limit.map_or(Ok(()), Err)
}

/// The budget of one thread, for the threads that work for it. The limits of a budget hold for all
/// of them together
#[derive(Debug)]
pub(crate) struct SharedBudget(Option<Arc<Watch>>);

impl SharedBudget {
    /// Lets the work hand the budget of this thread to pieces, and wait for them.
    ///
    /// The thread itself has none until then. While it waits it can take on a piece of some other
    /// run, or a whole one, which would count as inside of this budget otherwise
    pub(crate) fn hand_out<R>(work: impl FnOnce(&Self) -> R) -> R {
        let budget = Self(WATCH.take());
        let _restore = Restore(budget.0.clone());
        work(&budget)
    }

    /// Does a part of the work in this budget, unless a limit is reached already
    pub(crate) fn within<R>(&self, work: impl FnOnce() -> R) -> Result<R, ShapeError> {
        self.lent_to(|| {
            check_budget()?;
            Ok(work())
        })
    }

    /// Does a part of the work in this budget, also when a limit is reached. The work finds out by
    /// itself then
    pub(crate) fn lent_to<R>(&self, work: impl FnOnce() -> R) -> R {
        let _restore = Restore(WATCH.with(|w| w.replace(self.0.clone())));
        work()
    }
}

#[cfg(kani)]
mod proofs;

#[cfg(test)]
mod tests;

#[cfg(test)]
mod test_support {
    use super::{Budget, Limit, check_triangles, limit_now};
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};
    #[cfg(not(target_arch = "wasm32"))]
    use std::time::Duration;

    fn cap(triangles: usize) -> Budget {
        Budget {
            triangles: Some(triangles),
            ..Budget::default()
        }
    }

    #[test]
    fn an_attempt_discards_oversized_results_under_the_tightest_cap() {
        for (a, b) in [(20, 10), (10, 20)] {
            let run = cap(a).run(|| {
                cap(b).run(|| {
                    let attempt = Budget::attempt(|| {
                        assert_eq!(check_triangles(10), Ok(()));
                        assert_eq!(check_triangles(11), Err(Limit::Triangles));
                        11
                    });
                    assert_eq!(attempt, Err(Limit::Triangles));
                    assert_eq!(limit_now(), None);
                    Budget::attempt(|| {
                        check_triangles(9).unwrap();
                        9
                    })
                })
            });
            assert_eq!(run, Ok(Ok(Ok(9))));
        }
    }

    #[test]
    fn stopping_after_a_triangle_limit_still_cancels_the_run() {
        let flag = Arc::new(AtomicBool::new(false));
        let budget = Budget {
            stop: Some(Arc::clone(&flag)),
            ..cap(10)
        };
        let run = budget.run(|| {
            let attempt = Budget::attempt(|| {
                assert_eq!(check_triangles(11), Err(Limit::Triangles));
                flag.store(true, Ordering::Relaxed);
            });
            assert_eq!(attempt, Err(Limit::Stopped));
            flag.store(false, Ordering::Relaxed);
        });
        assert_eq!(run, Err(Limit::Stopped));
    }

    #[test]
    fn a_stop_seen_in_an_attempt_ends_the_run() {
        let flag = Arc::new(AtomicBool::new(false));
        let budget = Budget {
            stop: Some(flag.clone()),
            ..Budget::default()
        };
        let run = budget.run(|| {
            let attempt = Budget::attempt(|| {
                flag.store(true, Ordering::Relaxed);
                assert_eq!(limit_now(), Some(Limit::Stopped));
                flag.store(false, Ordering::Relaxed);
            });
            assert_eq!(attempt, Err(Limit::Stopped));
            assert_eq!(
                Budget::attempt(|| panic!("already stopped")),
                Err(Limit::Stopped)
            );
        });
        assert_eq!(run, Err(Limit::Stopped));
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn the_outer_deadline_still_ends_an_attempt() {
        let budget = Budget {
            time: Some(Duration::ZERO),
            ..Budget::default()
        };
        let run = budget.run(|| {
            assert_eq!(
                Budget::attempt(|| panic!("already out of time")),
                Err(Limit::Time)
            );
        });
        assert_eq!(run, Err(Limit::Time));
    }
}
