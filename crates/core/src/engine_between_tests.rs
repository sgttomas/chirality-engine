//! What a supplier asks the person once its thread's last turn has ended is
//! asked between turns: a message sent meanwhile starts its own turn.

use std::time::Duration;

use super::queue_tests::{WITHOUT_STEER, engine_over, given, message, send, summary};
use super::tests::any_settings;
use super::*;
use crate::sink::Update;

#[tokio::test]
async fn a_message_sent_while_a_request_waits_between_turns_starts_its_turn_and_the_next_waits_for_that() {
    let (engine, turns, root) = engine_over("between", WITHOUT_STEER.to_vec());
    let thread = engine.start_thread(&ProjectId("p".into()), Harness::ClaudeCode, message("first"), any_settings()).await.unwrap();
    turns.end(&thread, "first");
    for status in [ThreadStatus::NeedsApproval, ThreadStatus::NeedsAnswer] {
        turns.sink.commit(vec![Update::Thread(summary(&thread, status.clone()))]).unwrap();
        engine.core().gate.flush().await;
        assert!(!engine.core().working(&thread), "{status:?} after the last turn ended is no turn's");
    }
    send(&engine, &thread, "second").await;
    given(&turns, &["open first", "prompt second"]).await;
    send(&engine, &thread, "third").await;
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert_eq!(turns.calls(), ["open first", "prompt second"], "the next waits for the turn the first started");
    turns.end(&thread, "second");
    given(&turns, &["open first", "prompt second", "prompt third"]).await;
    let _ = std::fs::remove_dir_all(root);
}
