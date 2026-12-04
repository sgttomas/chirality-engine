//! Work the engine does once, as its own task; every caller waits for the same result.

use std::sync::Mutex;

pub(crate) struct Once<T>(Mutex<Option<tokio::sync::watch::Receiver<Option<T>>>>);

impl<T> Default for Once<T> {
    fn default() -> Self {
        Once(Mutex::new(None))
    }
}

impl<T: Clone + Send + Sync + 'static> Once<T> {
    /// The result of `work`, begun by the first caller; `None` if its task ended without one.
    pub async fn run<F: Future<Output = T> + Send + 'static>(&self, work: impl FnOnce() -> F) -> Option<T> {
        let mut done = {
            let mut slot = self.0.lock().unwrap();
            match &*slot {
                Some(done) => done.clone(),
                None => {
                    let (tx, done) = tokio::sync::watch::channel(None);
                    let work = work();
                    tokio::spawn(async move {
                        let _ = tx.send(Some(work.await));
                    });
                    *slot = Some(done.clone());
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
        self.0.lock().unwrap().as_ref().and_then(|done| done.borrow().clone())
    }

    /// [`Once::reset`], only when the work has ended with a result `stale` takes as no longer holding.
    /// Work under way is never reset.
    pub fn reset_if(&self, stale: impl FnOnce(&T) -> bool) {
        let mut slot = self.0.lock().unwrap();
        let ended = slot.as_ref().and_then(|done| done.borrow().clone());
        if ended.is_some_and(|result| stale(&result)) {
            slot.take();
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

    #[tokio::test]
    async fn work_under_way_is_never_reset() {
        let once = Once::<u32>::default();
        let (release, held) = tokio::sync::oneshot::channel::<()>();
        let running = once.run(|| async move {
            let _ = held.await;
            7
        });
        tokio::pin!(running);
        assert!(tokio::time::timeout(std::time::Duration::from_millis(20), &mut running).await.is_err(), "begun, and waiting");
        once.reset_if(|_| true);
        assert_eq!(once.ended(), None, "still running");
        release.send(()).unwrap();
        assert_eq!(running.await, Some(7));
        assert_eq!(once.ended(), Some(7), "the same work, not reset");
    }
}
