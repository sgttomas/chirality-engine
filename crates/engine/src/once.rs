//! Work the engine does once, as its own task; every caller waits for the same result.

use std::sync::{Arc, Mutex};

use tokio::sync::watch;

/// What a reset made while the work ran asks of its result: whether it no longer holds.
type Stale<T> = Box<dyn FnOnce(&T) -> bool + Send>;

/// The work begun, and a reset asked for while it runs.
struct Run<T> {
    done: watch::Receiver<Option<T>>,
    stale: Option<Stale<T>>,
}

pub(crate) struct Once<T>(Arc<Mutex<Option<Run<T>>>>);

impl<T> Default for Once<T> {
    fn default() -> Self {
        Once(Arc::new(Mutex::new(None)))
    }
}

impl<T: Clone + Send + Sync + 'static> Once<T> {
    /// The result of `work`, begun by the first caller; `None` if its task ended without one.
    pub async fn run<F: Future<Output = T> + Send + 'static>(&self, work: impl FnOnce() -> F) -> Option<T> {
        let mut done = {
            let mut slot = self.0.lock().unwrap();
            match &*slot {
                Some(run) => run.done.clone(),
                None => {
                    let (tx, done) = watch::channel(None);
                    let (work, state, mine) = (work(), self.0.clone(), done.clone());
                    tokio::spawn(async move {
                        let result = work.await;
                        // Under the lock, so a reset either sees the result or is seen here.
                        let mut slot = state.lock().unwrap();
                        let stale = match slot.as_mut() {
                            Some(run) if run.done.same_channel(&mine) => run.stale.take(),
                            _ => None,
                        };
                        if stale.is_some_and(|stale| stale(&result)) {
                            slot.take();
                        }
                        let _ = tx.send(Some(result));
                    });
                    *slot = Some(Run { done: done.clone(), stale: None });
                    done
                }
            }
        };
        done.wait_for(Option::is_some).await.ok().and_then(|v| v.clone())
    }

    /// The result no longer holds: the next caller begins the work again. A
    /// caller already waiting still gets the result it waits for.
    pub fn reset(&self) {
        self.0.lock().unwrap().take();
    }

    /// The result, once the work has ended with one; `None` before it begins, while it runs, or after a reset.
    pub fn ended(&self) -> Option<T> {
        self.0.lock().unwrap().as_ref().and_then(|run| run.done.borrow().clone())
    }

    /// [`Once::reset`], only when the work has ended with a result `stale` takes
    /// as no longer holding. Work under way is never reset; `stale` is asked
    /// of its result when it ends instead, so the callers waiting for it still
    /// get it, and the next caller begins the work again if it no longer holds.
    pub fn reset_if(&self, stale: impl FnOnce(&T) -> bool + Send + 'static) {
        let mut slot = self.0.lock().unwrap();
        let Some(run) = slot.as_mut() else { return };
        let ended = run.done.borrow().clone();
        match ended {
            Some(result) => {
                if stale(&result) {
                    slot.take();
                }
            }
            None => {
                let before = run.stale.take();
                run.stale = Some(Box::new(move |result| before.is_some_and(|before| before(result)) || stale(result)));
            }
        }
    }

    /// [`Once::reset`], only when the work had already ended when this was
    /// called, with a result `stale` takes as no longer holding. Work under
    /// way, or begun again meanwhile, is never reset. `stale` is asked
    /// without the lock held, so it may look at anything.
    pub fn reset_ended_if(&self, stale: impl FnOnce(&T) -> bool) {
        let (ended, result) = {
            let slot = self.0.lock().unwrap();
            let Some(run) = slot.as_ref() else { return };
            let Some(result) = run.done.borrow().clone() else { return };
            (run.done.clone(), result)
        };
        if stale(&result) {
            let mut slot = self.0.lock().unwrap();
            if slot.as_ref().is_some_and(|run| run.done.same_channel(&ended)) {
                slot.take();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn the_work_runs_once_until_it_is_reset() {
        let (once, runs) = (Once::<u32>::default(), std::sync::Arc::new(std::sync::atomic::AtomicU32::new(0)));
        let start = || {
            let runs = runs.clone();
            move || async move { runs.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1 }
        };
        assert_eq!(once.run(start()).await, Some(1));
        assert_eq!(once.run(start()).await, Some(1), "the first result");
        once.reset();
        assert_eq!(once.run(start()).await, Some(2), "begun again");
        once.reset_if(|n| *n == 1);
        assert_eq!(once.ended(), Some(2), "a result that still holds is kept");
        once.reset_if(|n| *n == 2);
        assert_eq!(once.ended(), None);
        assert_eq!(once.run(start()).await, Some(3));
    }

    /// A reset asked for while the work runs waits for its result: callers
    /// waiting still get it, and only a result that no longer holds is dropped.
    #[tokio::test]
    async fn work_under_way_is_reset_only_once_it_ends() {
        let once = Once::<u32>::default();
        for (stale, kept) in [(7, false), (8, true)] {
            once.reset();
            let (release, held) = tokio::sync::oneshot::channel::<()>();
            let running = once.run(|| async move {
                let _ = held.await;
                7
            });
            tokio::pin!(running);
            assert!(tokio::time::timeout(std::time::Duration::from_millis(20), &mut running).await.is_err(), "begun, and waiting");
            once.reset_if(move |n| *n == stale);
            assert_eq!(once.ended(), None, "still running");
            let waiting = once.run(|| async { unreachable!("joins the work under way") });
            tokio::pin!(waiting);
            assert!(tokio::time::timeout(std::time::Duration::from_millis(20), &mut waiting).await.is_err(), "joined");
            release.send(()).unwrap();
            assert_eq!((running.await, waiting.await), (Some(7), Some(7)), "every caller gets the result");
            assert_eq!(once.ended(), kept.then_some(7));
        }
        assert_eq!(once.run(|| async { 9 }).await, Some(7), "a result that still holds is kept");
    }

    /// A reset of ended work only is not applied to work under way, even
    /// when the result it then ends with is one `stale` would take.
    #[tokio::test]
    async fn a_reset_of_ended_work_leaves_work_under_way() {
        let once = Once::<u32>::default();
        let (release, held) = tokio::sync::oneshot::channel::<()>();
        let running = once.run(|| async move {
            let _ = held.await;
            7
        });
        tokio::pin!(running);
        assert!(tokio::time::timeout(std::time::Duration::from_millis(20), &mut running).await.is_err(), "begun, and waiting");
        once.reset_ended_if(|_| true);
        release.send(()).unwrap();
        assert_eq!(running.await, Some(7));
        assert_eq!(once.ended(), Some(7), "kept: it was under way");
        once.reset_ended_if(|n| *n == 8);
        assert_eq!(once.ended(), Some(7), "a result that still holds is kept");
        once.reset_ended_if(|n| *n == 7);
        assert_eq!(once.ended(), None);
    }
}
