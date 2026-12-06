//! The frame transport over pipes: lines as frames, their limit, a closed
//! input, and a supplier's end, with a double where a process would be.

use super::*;
use std::pin::Pin;
use std::task::{Context, Poll};
use tokio::io::{AsyncRead, AsyncReadExt, ReadBuf};

const SOON: Duration = Duration::from_secs(5);

fn lines(text: &'static [u8], max: usize) -> Lines<&'static [u8]> {
    Lines { reader: Some(text), max }
}

/// What a pipe gives, which a test waits for only so long.
async fn soon<T>(piped: impl Future<Output = T>) -> T {
    tokio::time::timeout(SOON, piped).await.expect("in time")
}

async fn frames_of(mut source: impl FrameSource) -> (Vec<String>, FrameError) {
    let mut frames = Vec::new();
    loop {
        match source.next().await {
            Ok(frame) => frames.push(String::from_utf8(frame).unwrap()),
            Err(end) => return (frames, end),
        }
        assert!(frames.len() <= 8, "more frames than any of these streams holds");
    }
}

#[tokio::test]
async fn each_line_is_a_frame_without_its_ending_and_a_blank_line_is_none() {
    let (frames, end) = frames_of(lines(b"{\"a\":1}\r\n\n  \t\r\n{\"b\":2}\nx\n", 16)).await;
    assert_eq!(frames, ["{\"a\":1}", "{\"b\":2}", "x"]);
    assert!(matches!(end, FrameError::Ended), "{end:?}");
    assert!(matches!(frames_of(Lines::<&[u8]> { reader: None, max: 16 }).await, (frames, FrameError::Ended) if frames.is_empty()), "no output at all");
}

#[tokio::test]
async fn a_frame_may_be_as_long_as_the_limit_and_no_longer() {
    let (frames, end) = frames_of(lines(b"12345\n12345\r\n123456\nafter\n", 5)).await;
    assert_eq!(frames, ["12345", "12345"], "a frame of exactly the limit, with either line ending");
    assert!(matches!(end, FrameError::TooLong), "{end:?}");
    let (frames, end) = frames_of(lines(b"ok\n1234567890123456789\n", 5)).await;
    assert_eq!(frames, ["ok"]);
    assert!(matches!(end, FrameError::TooLong), "a line read no further than the limit: {end:?}");
}

#[tokio::test]
async fn a_line_the_supplier_never_finished_is_not_a_frame() {
    let (frames, end) = frames_of(lines(b"whole\n{\"cut\":", 64)).await;
    assert_eq!(frames, ["whole"]);
    assert!(matches!(end, FrameError::Ended), "{end:?}");
}

/// A stream that fails.
struct Broken;

impl AsyncRead for Broken {
    fn poll_read(self: Pin<&mut Self>, _: &mut Context<'_>, _: &mut ReadBuf<'_>) -> Poll<std::io::Result<()>> {
        Poll::Ready(Err(std::io::Error::other("broken")))
    }
}

impl AsyncWrite for Broken {
    fn poll_write(self: Pin<&mut Self>, _: &mut Context<'_>, _: &[u8]) -> Poll<std::io::Result<usize>> {
        Poll::Ready(Err(std::io::Error::other("broken")))
    }
    fn poll_flush(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        Poll::Ready(Ok(()))
    }
    fn poll_shutdown(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        Poll::Ready(Ok(()))
    }
}

#[tokio::test]
async fn a_stream_that_fails_is_an_error_of_its_own() {
    let (frames, end) = frames_of(Lines { reader: Some(BufReader::new(Broken)), max: 16 }).await;
    assert!(frames.is_empty());
    assert!(matches!(end, FrameError::Io(_)), "{end:?}");
    let failed = Input(Mutex::new(Some(Broken))).send(b"frame").await;
    assert!(matches!(failed, Err(FrameError::Io(_))), "{failed:?}");
}

#[tokio::test]
async fn a_frame_is_written_as_one_line_until_the_input_is_closed() {
    let (supplier_end, mut read) = tokio::io::duplex(64);
    let input = Input(Mutex::new(Some(supplier_end)));
    input.send(b"{\"a\":1}").await.unwrap();
    input.send(b"second").await.unwrap();
    input.close().await;
    let mut written = String::new();
    soon(read.read_to_string(&mut written)).await.unwrap();
    assert_eq!(written, "{\"a\":1}\nsecond\n", "each frame and its line ending, and then the end of the input");
    assert!(matches!(input.send(b"late").await, Err(FrameError::Ended)));
}

#[tokio::test]
async fn frames_pass_over_a_launched_supplier_s_pipes() {
    let (child, mut double) = SupervisedChild::double().unwrap();
    let Frames { mut source, sink, supplier } = piped(child, None, 64);
    sink.send(b"to the supplier").await.unwrap();
    let mut line = [0; 16];
    soon(double.stdin.read_exact(&mut line)).await.unwrap();
    assert_eq!(&line, b"to the supplier\n");
    double.stdout.write_all(b"from the supplier\n").await.unwrap();
    assert_eq!(soon(source.next()).await.unwrap(), b"from the supplier");
    // More than a pipe holds: written only because it is read and dropped.
    let errors = vec![b'e'; 1024 * 1024];
    soon(double.stderr.write_all(&errors)).await.unwrap();
    assert!(!supplier.is_reaped());
    supplier.stop();
    tokio::time::timeout(SOON, supplier.reaped()).await.expect("stopped and reaped");
    assert!(supplier.is_reaped());

    let (mut child, _double) = SupervisedChild::double().unwrap();
    drop((child.stdin.take(), child.stdout.take()));
    let Frames { mut source, sink, .. } = piped(child, None, 64);
    assert!(matches!(sink.send(b"nowhere").await, Err(FrameError::Ended)), "no input was piped");
    assert!(matches!(soon(source.next()).await, Err(FrameError::Ended)), "no output was piped");
}

#[tokio::test]
async fn the_launch_s_lease_is_kept_until_the_supplier_is_reaped() {
    let path = std::env::temp_dir().join(format!("chirality-frames-lease-{}", std::process::id()));
    std::fs::write(&path, b"").unwrap();
    let lease = File::open(&path).unwrap();
    lease.lock_shared().unwrap();
    let (child, double) = SupervisedChild::double().unwrap();
    let supplier = Supplier::new(child.stop_handle(), Some(lease));
    let other = File::open(&path).unwrap();
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert!(matches!(other.try_lock(), Err(std::fs::TryLockError::WouldBlock)), "leased while the supplier runs");
    double.exit(0);
    tokio::time::timeout(SOON, supplier.reaped()).await.expect("reaped");
    // A process another test is starting can hold a copy for the instant between its fork and exec.
    let deadline = std::time::Instant::now() + Duration::from_secs(2);
    while matches!(other.try_lock(), Err(std::fs::TryLockError::WouldBlock)) && std::time::Instant::now() < deadline {
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    other.try_lock().expect("let go by the time the reap is told");
    let _ = std::fs::remove_file(&path);
}

#[tokio::test]
async fn a_supplier_that_ends_with_its_input_is_not_stopped() {
    let (child, mut double) = SupervisedChild::double().unwrap();
    let Frames { sink, supplier, .. } = piped(child, None, 64);
    let stop = Supplier::clone(&supplier);
    let ending = tokio::spawn(async move {
        let mut rest = Vec::new();
        double.stdin.read_to_end(&mut rest).await.unwrap();
        double.exit(7);
        double
    });
    tokio::time::timeout(SOON, supplier.end(sink.close())).await.expect("ended within its grace");
    assert_eq!(stop.stop.exit().map(|exit| exit.code), Some(Some(7)), "its own exit, not a stop's");
    drop(ending.await.unwrap());
}

#[tokio::test]
async fn a_supplier_that_outstays_its_grace_is_stopped() {
    let (child, _double) = SupervisedChild::double().unwrap();
    let Frames { sink, supplier, .. } = piped(child, None, 64);
    let started = std::time::Instant::now();
    tokio::time::timeout(GRACE + SOON, supplier.end(sink.close())).await.expect("stopped once its grace was over");
    assert!(started.elapsed() >= GRACE, "given its grace first");
    assert_eq!(supplier.stop.exit().map(|exit| exit.code), Some(None), "then stopped");
    assert!(supplier.is_reaped());
}

#[test]
fn the_lease_outlives_the_runtime_that_launched_the_supplier_until_it_is_reaped() {
    let path = std::env::temp_dir().join(format!("chirality-frames-teardown-{}", std::process::id()));
    std::fs::write(&path, b"").unwrap();
    let first = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
    let (supplier, stop, double) = first.block_on(async {
        let lease = File::open(&path).unwrap();
        lease.lock_shared().unwrap();
        let (child, double) = SupervisedChild::double().unwrap();
        let stop = child.stop_handle();
        (Supplier::new(child.stop_handle(), Some(lease)), stop, double)
    });
    drop(first);
    let other = File::open(&path).unwrap();
    std::thread::sleep(Duration::from_millis(50));
    assert!(matches!(other.try_lock(), Err(std::fs::TryLockError::WouldBlock)), "leased while the supplier runs, its runtime gone");
    let second = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
    second.block_on(async {
        assert!(tokio::time::timeout(Duration::from_millis(50), supplier.reaped()).await.is_err(), "not reaped while it runs");
        assert!(!supplier.is_reaped() && stop.exit().is_none());
        double.exit(0);
        tokio::time::timeout(SOON, supplier.reaped()).await.expect("reaped");
        assert!(stop.exit().is_some(), "told reaped only once its supervisor has reaped it");
        let deadline = std::time::Instant::now() + Duration::from_secs(2);
        while matches!(other.try_lock(), Err(std::fs::TryLockError::WouldBlock)) && std::time::Instant::now() < deadline {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        other.try_lock().expect("let go once reaped");
    });
    let _ = std::fs::remove_file(&path);
}
