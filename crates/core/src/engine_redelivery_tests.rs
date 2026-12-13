use super::*;

fn stopped() -> EngineError {
    EngineError::Unavailable { harness: Harness::ClaudeCode, message: "stopped".into() }
}

/// A message whose supplier stopped as it was sent waits out the supplier's
/// absence, and is told as not delivered when the supplier, back, refuses it,
/// or cannot give the thread's history.
#[tokio::test]
async fn a_message_whose_supplier_stopped_is_told_when_the_supplier_back_refuses_it() {
    let refused = || EngineError::Supplier { harness: Harness::ClaudeCode, message: "no".into() };
    let scripts: [Vec<(&'static str, EngineError)>; 2] = [
        vec![("prompt", stopped()), ("history", stopped()), ("prompt", stopped()), ("prompt", refused())],
        vec![("prompt", stopped()), ("history", refused())],
    ];
    for (n, script) in scripts.into_iter().enumerate() {
        let (engine, turns, root) = engine_over(&format!("unsettled-{n}"), vec![HarnessAction::Send]);
        let receiver = engine.start_thread(&ProjectId("p".into()), Harness::ClaudeCode, message("receiver"), any_settings()).await.unwrap();
        let lead = engine.start_thread(&ProjectId("p".into()), Harness::ClaudeCode, message("lead"), any_settings()).await.unwrap();
        turns.end(&receiver, "receiver");
        turns.end(&lead, "lead");
        engine.core().gate.flush().await;
        *turns.failing.lock().unwrap() = script;
        let from = MessageFrom { thread: lead, title: None, report: None };
        assert!(matches!(engine.deliver(&receiver, from, Delivery::Message, "Look.").await, Ok(Posted::Later)));
        let told = tokio::time::timeout(Duration::from_secs(9), async {
            loop {
                if let Some(ThreadStatus::Failed { message }) = engine.core().store.summary(&receiver).map(|s| s.status) {
                    return message;
                }
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        });
        assert_eq!(told.await.expect("told"), "A message from another thread was not delivered: no", "script {n}");
        assert!(turns.failing.lock().unwrap().is_empty(), "script {n}: every scripted answer was asked for");
        let _ = std::fs::remove_dir_all(root);
    }
}

/// The person's own message, waiting and then refused or lost as its turn
/// starts, is theirs to send again: it is not told as another thread's
/// message not delivered, nor sent again.
#[tokio::test]
async fn the_persons_waiting_message_refused_or_lost_is_not_told_or_sent_again() {
    for (n, failure) in [EngineError::Supplier { harness: Harness::ClaudeCode, message: "no".into() }, stopped()].into_iter().enumerate() {
        let (engine, turns, root) = engine_over(&format!("persons-{n}"), vec![HarnessAction::Send]);
        let thread = engine.start_thread(&ProjectId("p".into()), Harness::ClaudeCode, message("first"), any_settings()).await.unwrap();
        send(&engine, &thread, "second").await;
        *turns.failing.lock().unwrap() = vec![("prompt", failure)];
        turns.end(&thread, "first");
        given(&turns, &["open first", "prompt second"]).await;
        tokio::time::sleep(Duration::from_millis(400)).await;
        assert_eq!(turns.calls(), ["open first", "prompt second"], "{n}: not sent again");
        assert!(!matches!(engine.core().store.summary(&thread).map(|s| s.status), Some(ThreadStatus::Failed { .. })), "{n}: not told as another thread's");
        let _ = std::fs::remove_dir_all(root);
    }
}

/// A read whose history still shows a turn running that its supplier has
/// told ended does not take the thread: a message after it starts at once.
#[tokio::test]
async fn a_read_after_a_turn_was_told_ended_does_not_take_the_thread() {
    let (engine, turns, root) = engine_over("read-ended", vec![HarnessAction::Send]);
    let thread = engine.start_thread(&ProjectId("p".into()), Harness::ClaudeCode, message("first"), any_settings()).await.unwrap();
    turns.end(&thread, "first");
    engine.core().gate.flush().await;
    // A turn whose start was never told, in a history that is behind: the thread is idle by its supplier's word.
    turns.turns.lock().unwrap().push((thread.clone(), Turn { id: TurnId("unseen".into()), items: vec![], state: TurnState::Running }));
    let view = engine.read_thread(&thread).await.unwrap();
    assert_eq!(view.turns.last().map(|t| t.id.0.as_str()), Some("unseen"), "the history is behind");
    let from = MessageFrom { thread: ThreadId("claudeCode:lead".into()), title: None, report: None };
    assert!(matches!(engine.deliver(&thread, from, Delivery::Message, "Now.").await, Ok(Posted::Now)));
    let _ = std::fs::remove_dir_all(root);
}

/// A message whose supplier stopped as it was sent is not sent again once
/// its sender is archived, nor its receiver.
#[tokio::test]
async fn a_message_whose_supplier_stopped_is_not_sent_once_either_thread_is_archived() {
    for receiver_archived in [false, true] {
        let (engine, turns, root) = engine_over(&format!("unsettled-archived-{receiver_archived}"), vec![HarnessAction::Send, HarnessAction::Archive]);
        let p = ProjectId("p".into());
        let receiver = engine.start_thread(&p, Harness::ClaudeCode, message("receiver"), any_settings()).await.unwrap();
        let sender = engine.start_thread(&p, Harness::ClaudeCode, message("sender"), any_settings()).await.unwrap();
        turns.end(&receiver, "receiver");
        turns.end(&sender, "sender");
        engine.core().gate.flush().await;
        *turns.failing.lock().unwrap() = vec![("prompt", stopped())];
        let from = MessageFrom { thread: sender.clone(), title: None, report: None };
        assert!(matches!(engine.deliver(&receiver, from, Delivery::Message, "Once.").await, Ok(Posted::Later)));
        engine.archive(if receiver_archived { &receiver } else { &sender }).await.unwrap();
        tokio::time::sleep(Duration::from_millis(900)).await;
        let tries = turns.calls().into_iter().filter(|c| c.starts_with("prompt ") && c.ends_with("Once.")).count();
        assert_eq!(tries, 1, "receiver archived: {receiver_archived}: not sent again");
        let _ = std::fs::remove_dir_all(root);
    }
}

/// The wait for a supplier to come back ends at its deadline, though a read
/// of history is still unanswered then: the message is told as not delivered.
#[tokio::test]
async fn a_message_whose_supplier_stopped_is_told_at_its_deadline_though_its_history_is_unanswered() {
    let (engine, turns, root) = engine_over("unsettled-deadline", vec![HarnessAction::Send]);
    let receiver = engine.start_thread(&ProjectId("p".into()), Harness::ClaudeCode, message("receiver"), any_settings()).await.unwrap();
    turns.end(&receiver, "receiver");
    engine.core().gate.flush().await;
    *turns.failing.lock().unwrap() = vec![("prompt", stopped())];
    *turns.slow.lock().unwrap() = Duration::from_secs(30);
    let from = MessageFrom { thread: ThreadId("claudeCode:lead".into()), title: None, report: None };
    assert!(matches!(engine.deliver(&receiver, from, Delivery::Message, "Late.").await, Ok(Posted::Later)));
    let told = tokio::time::timeout(Duration::from_secs(12), async {
        loop {
            if let Some(ThreadStatus::Failed { message }) = engine.core().store.summary(&receiver).map(|s| s.status) {
                return message;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    });
    assert_eq!(told.await.expect("told by the deadline"), "A message from another thread was not delivered: Claude Code is not running: it was not back in time");
    assert_eq!(turns.calls().into_iter().filter(|c| c.ends_with("Late.")).count(), 1, "not sent again");
    let _ = std::fs::remove_dir_all(root);
}

/// A report whose supplier stopped as it was sent is not sent once its
/// assignment is closed; nor is a send that never answers waited on past the deadline.
#[tokio::test]
async fn a_report_whose_supplier_stopped_is_not_sent_once_closed_and_a_silent_send_meets_the_deadline() {
    let (engine, turns, root) = engine_over("unsettled-closed", vec![HarnessAction::Send]);
    let p = ProjectId("p".into());
    let (lead, worker) = (engine.start_thread(&p, Harness::ClaudeCode, message("lead"), any_settings()).await.unwrap(), engine.start_thread(&p, Harness::ClaudeCode, message("worker"), any_settings()).await.unwrap());
    turns.end(&lead, "lead");
    turns.end(&worker, "worker");
    engine.core().gate.flush().await;
    engine.core().store.assigned(&worker, &lead, None);
    *turns.failing.lock().unwrap() = vec![("prompt", stopped())];
    let from = MessageFrom { thread: worker.clone(), title: None, report: Some(TurnEnd::Completed) };
    assert!(matches!(engine.deliver(&lead, from, Delivery::Report(TurnEnd::Completed), "Reported.").await, Ok(Posted::Later)));
    engine.core().store.closed(&worker);
    tokio::time::sleep(Duration::from_millis(900)).await;
    assert_eq!(turns.calls().into_iter().filter(|c| c.ends_with("Reported.")).count(), 1, "not sent after the close");
    // Sent again once back, and that send never answers: told at the deadline.
    *turns.failing.lock().unwrap() = vec![("prompt", stopped())];
    let from = MessageFrom { thread: worker.clone(), title: None, report: None };
    assert!(matches!(engine.deliver(&lead, from, Delivery::Message, "Never answered, pends").await, Ok(Posted::Later)));
    let told = tokio::time::timeout(Duration::from_secs(12), async {
        loop {
            if let Some(ThreadStatus::Failed { message }) = engine.core().store.summary(&lead).map(|s| s.status) {
                return message;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    });
    assert!(told.await.expect("told by the deadline").ends_with("it was not back in time"));
    let _ = std::fs::remove_dir_all(root);
}

/// Unlike a message sent immediately, this one is in the deliverer's hands
/// when the supplier answers. Only an uncertain reply calls for a history check.
#[tokio::test]
async fn a_waiting_thread_message_retries_only_after_an_uncertain_reply() {
    for uncertain in [false, true] {
        let (engine, turns, root) = engine_over(&format!("queued-reply-{uncertain}"), WITHOUT_STEER.to_vec());
        let receiver = engine.start_thread(&ProjectId("p".into()), Harness::ClaudeCode, message("receiver"), any_settings()).await.unwrap();
        let sender = engine.start_thread(&ProjectId("p".into()), Harness::ClaudeCode, message("sender"), any_settings()).await.unwrap();
        let from = MessageFrom { thread: sender, title: None, report: None };
        let refused = EngineError::Supplier { harness: Harness::ClaudeCode, message: "declined".into() };
        *turns.failing.lock().unwrap() = vec![("prompt", if uncertain { stopped() } else { refused })];
        assert!(matches!(engine.deliver(&receiver, from.clone(), Delivery::Message, "Look.").await, Ok(Posted::Later)));
        assert_eq!(engine.waiting(Some(&receiver)), 1);
        turns.end(&receiver, "receiver");
        let status = tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                let status = engine.core().store.summary(&receiver).unwrap().status;
                if matches!(status, ThreadStatus::Working | ThreadStatus::Failed { .. }) && turns.calls().len() > 2 {
                    break status;
                }
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        }).await.expect("delivery settled");
        let prompt = format!("prompt {}", mark::marked(&from, "Look."));
        if uncertain {
            assert_eq!(status, ThreadStatus::Working);
            assert_eq!(turns.calls()[2..], [prompt.clone(), prompt]);
        } else {
            assert!(matches!(status, ThreadStatus::Failed { message } if message.ends_with("declined")));
            assert_eq!(turns.calls()[2..], [prompt]);
        }
        engine.shutdown().await;
        let _ = std::fs::remove_dir_all(root);
    }
}
