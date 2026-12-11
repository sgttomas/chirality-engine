//! The frame transport seam: every adapter reads and writes whole supplier
//! frames here, so recorded frames can stand where a live process would.
//!
//! A frame is one line of a supplier's stream, without its line ending.
//! [`piped`] carries frames over a launched supplier's pipes; a test makes
//! [`Frames`] from a recording instead.

use std::fs::File;
use std::sync::Arc;
use std::time::Duration;

use chirality_engine_anchor::{Stop, SupervisedChild};
use tokio::io::{AsyncBufRead, AsyncBufReadExt, AsyncReadExt, AsyncWrite, AsyncWriteExt, BufReader};
use tokio::sync::{Mutex, watch};

/// How long a supplier is given to end by itself once its input has closed.
pub const GRACE: Duration = Duration::from_secs(2);

/// Why a frame was not read or written.
#[derive(Debug)]
pub enum FrameError {
    /// The supplier's stream has ended, or was closed.
    Ended,
    /// A frame longer than its transport carries.
    TooLong,
    Io(std::io::Error),
}

/// A supplier's frames, in the order it sent them.
#[async_trait::async_trait]
pub trait FrameSource: Send {
    /// The next frame; [`FrameError::Ended`] after the last.
    async fn next(&mut self) -> Result<Vec<u8>, FrameError>;

    /// How many frames are ready now, when the source can tell; a contained
    /// session's drain reads no more than these.
    fn ready_len(&self) -> Option<usize> {
        None
    }
}

/// Frames to a supplier.
#[async_trait::async_trait]
pub trait FrameSink: Send + Sync {
    /// Writes one frame, and returns once the supplier's input has taken it.
    async fn send(&self, frame: &[u8]) -> Result<(), FrameError>;
    /// Ends the supplier's input.
    async fn close(&self);
}

/// One supplier as its adapter holds it: its frames each way, and its process.
pub struct Frames {
    pub source: Box<dyn FrameSource>,
    pub sink: Arc<dyn FrameSink>,
    pub supplier: Supplier,
}

/// Frames over a launched supplier's pipes, each of at most `max` bytes, with
/// `lease` as [`Supplier::new`] holds it. Its error output, when piped, is
/// read and dropped, so it never blocks on it.
pub(crate) fn piped(mut child: SupervisedChild, lease: Option<File>, max: usize) -> Frames {
    if let Some(mut errors) = child.stderr.take() {
        tokio::spawn(async move { tokio::io::copy(&mut errors, &mut tokio::io::sink()).await });
    }
    Frames {
        source: Box::new(Lines { reader: child.stdout.take().map(BufReader::new), max }),
        sink: Arc::new(Input(Mutex::new(child.stdin.take()))),
        supplier: Supplier::new(child.stop_handle(), lease),
    }
}

/// A supplier's process as its adapter holds it: its supervisor's handle, and
/// when it has been reaped.
#[derive(Clone)]
pub struct Supplier {
    stop: Stop,
    reaped: watch::Receiver<bool>,
}

impl Supplier {
    /// The supplier behind `stop`. `lease`, the launch's hold on the version
    /// it runs, is kept until its supervisor has reaped it, by a thread of its
    /// own: the runtime that launched it may end first. That thread holds no
    /// handle that keeps the supplier running, so it ends once the supplier
    /// does, and the supplier is stopped once every handle to it is dropped.
    pub fn new(stop: Stop, lease: Option<File>) -> Supplier {
        let (done, reaped) = watch::channel(false);
        let exited = stop.exited();
        std::thread::spawn(move || {
            block_on(exited);
            drop(lease);
            done.send_replace(true);
        });
        Supplier { stop, reaped }
    }

    /// Asks its supervisor to end it, and every process it started, now.
    pub fn stop(&self) {
        self.stop.stop();
    }

    pub fn is_reaped(&self) -> bool {
        *self.reaped.borrow()
    }

    /// Resolves once it has been reaped and its lease let go.
    pub fn reaped(&self) -> std::pin::Pin<Box<dyn Future<Output = ()> + Send>> {
        let (mut reaped, exited) = (self.reaped.clone(), self.stop.exited());
        Box::pin(async move {
            let _ = reaped.wait_for(|done| *done).await;
            exited.await;
        })
    }

    /// Gives it [`GRACE`] to end once `closing` has closed its input, then
    /// stops it. Returns once it has been reaped.
    pub async fn end(&self, closing: impl Future<Output = ()>) {
        let ended = async {
            closing.await;
            self.reaped().await;
        };
        if tokio::time::timeout(GRACE, ended).await.is_err() {
            self.stop();
            self.reaped().await;
        }
    }
}

/// Runs `future` to its end on this thread, parked while it waits, with no runtime.
fn block_on<F: Future>(future: F) -> F::Output {
    struct Unpark(std::thread::Thread);
    impl std::task::Wake for Unpark {
        fn wake(self: Arc<Self>) {
            self.0.unpark();
        }
    }
    let waker = std::task::Waker::from(Arc::new(Unpark(std::thread::current())));
    let mut context = std::task::Context::from_waker(&waker);
    let mut future = std::pin::pin!(future);
    loop {
        if let std::task::Poll::Ready(output) = future.as_mut().poll(&mut context) {
            return output;
        }
        std::thread::park();
    }
}

/// Lines of a supplier's output as frames; a blank line is none.
struct Lines<R> {
    reader: Option<R>,
    max: usize,
}

#[async_trait::async_trait]
impl<R: AsyncBufRead + Unpin + Send> FrameSource for Lines<R> {
    async fn next(&mut self) -> Result<Vec<u8>, FrameError> {
        let reader = self.reader.as_mut().ok_or(FrameError::Ended)?;
        loop {
            let mut frame = Vec::new();
            // Read as far as a frame of `max` bytes and its line ending, and no further.
            reader.take((self.max as u64).saturating_add(2)).read_until(b'\n', &mut frame).await.map_err(FrameError::Io)?;
            let whole = frame.pop_if(|last| *last == b'\n').is_some();
            frame.pop_if(|last| *last == b'\r');
            if frame.len() > self.max {
                return Err(FrameError::TooLong);
            }
            // The stream's end: nothing more, or a line the supplier never finished.
            if !whole {
                return Err(FrameError::Ended);
            }
            if !frame.iter().all(u8::is_ascii_whitespace) {
                return Ok(frame);
            }
        }
    }
}

/// A supplier's input; `None` once it has been closed.
struct Input<W>(Mutex<Option<W>>);

#[async_trait::async_trait]
impl<W: AsyncWrite + Unpin + Send> FrameSink for Input<W> {
    async fn send(&self, frame: &[u8]) -> Result<(), FrameError> {
        let mut input = self.0.lock().await;
        let input = input.as_mut().ok_or(FrameError::Ended)?;
        let line = [frame, b"\n"].concat();
        input.write_all(&line).await.map_err(FrameError::Io)?;
        input.flush().await.map_err(FrameError::Io)
    }

    async fn close(&self) {
        self.0.lock().await.take();
    }
}

#[cfg(test)]
#[path = "frames_tests.rs"]
mod tests;
