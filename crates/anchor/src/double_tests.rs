//! The double under the real supervisor: no process, the same handles.

use super::*;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

const SOON: Duration = Duration::from_secs(5);

#[tokio::test]
async fn the_double_s_pipes_are_the_supplier_s() {
    let (mut child, mut double) = SupervisedChild::double().unwrap();
    assert!(format!("{double:?}").contains("Double"));
    let mut stdin = child.stdin.take().unwrap();
    stdin.write_all(b"to the supplier\n").await.unwrap();
    drop(stdin);
    let mut written = String::new();
    double.stdin.read_to_string(&mut written).await.unwrap();
    assert_eq!(written, "to the supplier\n", "its input, to the end");

    double.stdout.write_all(b"from the supplier\n").await.unwrap();
    double.stderr.write_all(b"its errors\n").await.unwrap();
    let Double { stdout, stderr, .. } = double;
    drop((stdout, stderr));
    let (mut out, mut errors) = (String::new(), String::new());
    child.stdout.take().unwrap().read_to_string(&mut out).await.unwrap();
    child.stderr.take().unwrap().read_to_string(&mut errors).await.unwrap();
    assert_eq!((out.as_str(), errors.as_str()), ("from the supplier\n", "its errors\n"));
}

#[tokio::test]
async fn the_double_runs_until_it_exits_or_is_stopped() {
    let (child, double) = SupervisedChild::double().unwrap();
    let supplier = child.stop_handle();
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert_eq!(supplier.exit(), None, "running");
    double.exit(3);
    let exit = tokio::time::timeout(SOON, supplier.exited()).await.expect("ended in time");
    assert_eq!(exit, Exit { code: Some(3) }, "as if it had ended on its own");
    supplier.stop();
    double.exit(4);
    assert_eq!(supplier.exit(), Some(exit), "the first end stays");

    let (child, _double) = SupervisedChild::double().unwrap();
    let supplier = child.stop_handle();
    supplier.stop();
    let exit = tokio::time::timeout(SOON, supplier.exited()).await.expect("ended in time");
    assert_eq!(exit, Exit { code: None }, "ended by the stop");

    let (child, _double) = SupervisedChild::double().unwrap();
    let exited = child.stop_handle().exited();
    drop(child);
    tokio::time::timeout(SOON, exited).await.expect("dropping every handle stops it");
}
