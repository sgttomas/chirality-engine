//! Supplier activity and identity can change while a thread loads or the
//! response is on its way. Observe the frames independently of the summary.
use super::*;

#[tokio::test]
async fn a_restart_reservation_precludes_dispatch_without_holding_the_host_request() {
    let mut site = Site::open().await;
    let inner = site.driver.engine.inner().clone();
    let restarting = inner.restarting.lock().await;
    let held = inner.work.hold(&inner.store).expect("a quiet Codex");
    site.busy().await;
    // After retirement a normal connection waits for the replacement.
    // Conditional admission must still refuse while the restart holds it.
    let old = inner.current.lock().unwrap().take().unwrap();
    site.busy().await;
    // Recovery after an unexpected exit has no managed restart hold.
    drop(held);
    site.busy().await;
    site.driver.codex.quiet().await;
    *inner.current.lock().unwrap() = Some(old);
    // The process can take work while the restart task refreshes listings.
    let turn = site.active("after-restart").await;
    drop(restarting);
    site.driver.finish(&turn).await;
    site.close().await;
}

#[tokio::test]
async fn two_valid_projects_cannot_be_crossed_and_an_archived_thread_cannot_be_reused() {
    let mut site = Site::open().await;
    let d = &mut site.driver;
    let folder = d.engine.snapshot().projects[0].path.join("another");
    std::fs::create_dir(&folder).unwrap();
    let separate = fake::add_listing(&d.engine, &mut d.codex, &folder, vec![]).await;
    assert_ne!(separate.id, d.project);
    let before = d.engine.snapshot();
    let send = async |project: &ProjectId| {
        let attempt = d.engine.try_start_turn(project, &d.other, message(INPUT), settings("m"));
        timeout(LIMIT, attempt).await.expect("waited for an invalid target")
    };
    assert!(matches!(send(&separate.id).await, Err(EngineError::NotFound { .. })));
    assert_eq!(d.engine.snapshot().threads, before.threads);
    let (archived, ()) = tokio::join!(d.engine.archive(&d.other), async {
        let frame = d.codex.next().await;
        assert_eq!(frame["method"], "thread/archive");
        assert_eq!(frame["params"]["threadId"], d.other.0);
        d.codex.send(json!({"id":frame["id"],"result":{}}));
    });
    archived.unwrap();
    assert!(!d.engine.snapshot().threads.iter().any(|t| t.id == d.other));
    assert!(matches!(send(&d.project).await, Err(EngineError::NotFound { .. })));
    assert_eq!(d.engine.snapshot().queued, before.queued);
    d.codex.quiet().await;
    let fresh = site.active("other-valid-thread").await;
    assert_eq!(site.call(&fresh).await["content"][0]["text"], "read");
    site.driver.finish(&fresh).await;
    site.close().await;
}

#[tokio::test]
async fn the_adapter_rechecks_the_project_the_resumed_identity_and_the_target_after_loading() {
    use crate::ports::HarnessAdapter;
    let mut site = Site::open().await;
    let d = &site.driver;
    let adapter = crate::codex::CodexAdapter(d.engine.inner().codex.clone());
    let wrong = timeout(LIMIT, adapter.try_start_turn(&ProjectId("other".into()), &d.target, message(INPUT), settings("m")))
        .await
        .expect("a mismatched project reached the supplier");
    assert!(matches!(wrong, Err(EngineError::NotFound { .. })));
    let job = site.submit(INPUT, settings("m"));
    let frame = site.driver.codex.next().await;
    assert_eq!(frame["method"], "thread/resume");
    site.driver.codex.send(json!({"id":frame["id"],"result":{"thread":fake::thread("other","/","other")}}));
    assert!(matches!(job.await.unwrap(), Err(EngineError::Supplier { .. })));
    let retry = site.submit(INPUT, settings("m"));
    let frame = site.driver.codex.next().await;
    assert_eq!(frame["method"], "thread/resume");
    let target = site.driver.target.clone();
    let store = &site.driver.engine.inner().store;
    store.update_thread(&target, |entry| {
        entry.subagent = Some(Subagent { parent: site.driver.other.clone(), path: "/root/child".into(), nickname: None });
    });
    site.driver.codex.send(json!({"id":frame["id"],"result":{"thread":fake::thread(&target.0,"/","chosen")}}));
    assert!(matches!(retry.await.unwrap(), Err(EngineError::NotFound { .. })));
    assert!(matches!(site.submit(INPUT, settings("m")).await.unwrap(), Err(EngineError::Invalid { .. })));
    store.update_thread(&target, |entry| entry.subagent = None);
    site.driver.codex.quiet().await;
    // The session is now loaded. An explicit request needs no second resume.
    let last = site.submit(INPUT, settings("m"));
    let start = site.driver.codex.next().await;
    assert_eq!(start["method"], "turn/start");
    site.accept(&start, "checked");
    site.started("checked").await;
    let turn = TurnId("checked".into());
    assert_eq!(last.await.unwrap().unwrap(), Accepted { turn: turn.clone() });
    site.driver.finish(&turn).await;
    site.close().await;
}

#[tokio::test]
async fn activity_starting_and_finishing_during_resume_is_not_an_idle_admission() {
    let mut site = Site::open().await;
    let job = site.submit(INPUT, settings("m"));
    let resume = site.driver.codex.next().await;
    assert_eq!(resume["method"], "thread/resume");
    site.started("intervening").await;
    site.driver.finish(&TurnId("intervening".into())).await;
    site.driver.codex.send(json!({"id":resume["id"],"result":{"thread":fake::thread(&site.driver.target.0,"/","chosen")}}));
    assert_eq!(timeout(LIMIT, job).await.unwrap().unwrap().unwrap(), NotIdle);
    site.driver.codex.quiet().await;
    site.close().await;
}

#[tokio::test]
async fn a_different_operation_resuming_the_same_thread_cannot_delay_a_conditional_prompt() {
    let mut site = Site::open().await;
    let engine = site.driver.engine.clone();
    let thread = site.driver.target.clone();
    let fork = tokio::spawn(async move { engine.fork(&thread, &TurnId("prior".into())).await });
    let resume = site.driver.codex.next().await;
    assert_eq!(resume["method"], "thread/resume");
    site.busy().await;
    site.driver.codex.quiet().await;
    site.driver.codex.send(json!({"id":resume["id"],"error":{"code":-32602,"message":"not loaded"}}));
    assert!(fork.await.unwrap().is_err());
    let turn = site.active("after-fork").await;
    site.driver.finish(&turn).await;
    site.close().await;
}

#[tokio::test]
async fn an_active_resume_for_a_fork_cannot_be_treated_as_an_idle_load() {
    let mut site = Site::open().await;
    let engine = site.driver.engine.clone();
    let thread = site.driver.target.clone();
    let fork = tokio::spawn(async move { engine.fork(&thread, &TurnId("earlier".into())).await });
    site.resume("active").await;
    let request = site.driver.codex.next().await;
    assert_eq!(request["method"], "thread/fork");
    site.driver.codex.send(json!({"id":request["id"],"error":{"code":-32602,"message":"no such cut"}}));
    assert!(fork.await.unwrap().is_err());
    for status in ["active", "idle"] {
        let start = site.submit(INPUT, settings("m"));
        let read = site.driver.codex.next().await;
        assert_eq!(read["method"], "thread/read", "a recheck keeps the session and its existing configuration");
        assert_eq!(read["params"]["threadId"], site.driver.target.0);
        let thread = json!({"id":site.driver.target.0,"status":{"type":status},"cwd":"/"});
        site.driver.codex.send(json!({"id":read["id"],"result":{"thread":thread}}));
        if status == "active" {
            assert_eq!(timeout(LIMIT, start).await.unwrap().unwrap().unwrap(), NotIdle);
            site.driver.codex.quiet().await;
        } else {
            let offered = site.prompt(INPUT).await;
            site.accept(&offered, "after");
            site.started("after").await;
            let turn = TurnId("after".into());
            assert_eq!(start.await.unwrap().unwrap(), Accepted { turn: turn.clone() });
            site.driver.finish(&turn).await;
        }
    }
    site.close().await;
}

#[tokio::test]
async fn a_start_reply_conflicting_with_the_running_turn_is_uncertain() {
    let mut site = Site::open().await;
    let attempt = site.submit(INPUT, settings("m"));
    let request = site.prompt(INPUT).await;
    site.started("observed").await;
    site.accept(&request, "different");
    assert!(matches!(attempt.await.unwrap(), Err(EngineError::Supplier { .. })));
    site.busy().await;
    site.driver.finish(&TurnId("observed".into())).await;
    site.driver.codex.quiet().await;
    let fresh = site.active("fresh").await;
    site.driver.finish(&fresh).await;
    site.close().await;
}

#[tokio::test]
async fn an_unconfirmed_conditional_start_cannot_lend_its_settings_to_another_turn() {
    use crate::ports::HarnessAdapter;
    for (prior, requested) in [(Access::ReadOnly, Access::FullAccess), (Access::FullAccess, Access::ReadOnly)] {
        let mut site = Site::open().await;
        let mut saved = settings("established");
        saved.access = prior;
        let first = site.submit(INPUT, saved.clone());
        let prompt = site.prompt(INPUT).await;
        site.accept(&prompt, "first");
        site.started("first").await;
        let turn = TurnId("first".into());
        assert_eq!(first.await.unwrap().unwrap(), Accepted { turn: turn.clone() });
        site.driver.finish(&turn).await;

        let adapter = crate::codex::CodexAdapter(site.driver.engine.inner().codex.clone());
        let target = site.driver.target.clone();
        assert_eq!(adapter.access_ceiling(&target), Some(prior));
        let mut events = site.driver.engine.subscribe();
        let mut proposed = settings("proposed");
        proposed.access = requested;
        let job = site.submit(INPUT, proposed.clone());
        let frame = site.prompt(INPUT).await;
        site.started("other").await;
        assert_eq!(adapter.access_ceiling(&target), Some(Access::ReadOnly));
        assert_eq!(site.status().settings.as_ref(), Some(&saved));
        site.accept(&frame, "conflict");
        assert!(matches!(job.await.unwrap(), Err(EngineError::Supplier { .. })));
        assert_eq!(site.status().settings.as_ref(), Some(&saved));
        while let Ok(n) = events.try_recv() {
            if let Event::Thread { thread } = n.event && thread.id == target {
                assert_eq!(thread.settings.as_ref(), Some(&saved));
            }
        }
        site.driver.finish(&TurnId("other".into())).await;
        let fresh = site.submit(INPUT, proposed.clone());
        let frame = site.prompt(INPUT).await;
        site.started("confirmed").await;
        assert_eq!(adapter.access_ceiling(&target), Some(Access::ReadOnly));
        site.accept(&frame, "confirmed");
        let turn = TurnId("confirmed".into());
        assert_eq!(fresh.await.unwrap().unwrap(), Accepted { turn: turn.clone() });
        assert_eq!(adapter.access_ceiling(&target), Some(requested));
        assert_eq!(site.status().settings, Some(proposed));
        site.driver.finish(&turn).await;
        site.close().await;
    }
}

#[tokio::test]
async fn a_late_reply_cannot_erase_the_failure_of_an_admitted_turn() {
    let mut site = Site::open().await;
    let attempt = site.submit(INPUT, settings("m"));
    let request = site.prompt(INPUT).await;
    site.started("failed").await;
    let mut failed = fake::turn("failed", "failed", json!([]));
    failed["error"] = json!({"message":"work failed"});
    site.driver.codex.send(json!({"method":"turn/completed","params":{"threadId":site.driver.target.0,"turn":failed}}));
    loop {
        if let Event::TurnEnded { turn, state, .. } = timeout(LIMIT, site.events.recv()).await.unwrap().unwrap().event {
            assert_eq!(turn.0, "failed");
            assert!(matches!(state, TurnState::Failed { .. }));
            break;
        }
    }
    site.accept(&request, "failed");
    assert_eq!(attempt.await.unwrap().unwrap(), Accepted { turn: TurnId("failed".into()) });
    assert!(matches!(site.status().status, ThreadStatus::Failed { .. }));
    site.close().await;
}

/// An account refresh can hold the notification consumer after the transport
/// received a thread's active status. Its sibling must still be usable.
#[tokio::test]
async fn codex_activity_already_on_the_wire_precludes_only_the_affected_thread() {
    for during_resume in [false, true] {
        let (engine, _wires, mut wire, supplier, folder) = fake::start_engine("conditional-routed", None).await;
        let project = fake::add_listing(&engine, &mut wire, &folder, vec![fake::thread("a", "", "A"), fake::thread("b", "", "B")]).await;
        let session = engine.inner().session().unwrap();
        assert!(session.client.drained().await);
        let start = |name: &str| {
            let (engine, project, thread) = (engine.clone(), project.id.clone(), ThreadId(name.into()));
            tokio::spawn(async move { engine.try_start_turn(&project, &thread, message(INPUT), settings("m")).await })
        };
        let resume = |name: &str| json!({"thread":fake::thread(name, folder.to_str().unwrap(), name)});
        let early = if during_resume {
            let job = start("a");
            let loading = wire.next().await;
            assert_eq!(loading["method"], "thread/resume");
            Some((job, loading))
        } else {
            None
        };
        supplier.hold("account/read");
        wire.send(json!({"method":"account/updated","params":{}}));
        let account = wire.next().await;
        assert_eq!(account["method"], "account/read");
        let status = async |wire: &Wire, kind: &str| {
            let at = session.client.routed();
            wire.send(json!({"method":"thread/status/changed","params":{"threadId":"a","status":{"type":kind}}}));
            timeout(LIMIT, async {
                while session.client.routed() == at {
                    tokio::task::yield_now().await;
                }
            })
            .await
            .unwrap();
        };
        status(&wire, "active").await;
        assert!(engine.snapshot().threads.iter().all(|s| s.status == ThreadStatus::Idle));
        let attempt = match early {
            Some((job, loading)) => {
                wire.send(json!({"id":loading["id"],"result":resume("a")}));
                job
            }
            None => start("a"),
        };
        assert_eq!(timeout(LIMIT, attempt).await.unwrap().unwrap(), Ok(NotIdle));
        assert!(engine.snapshot().queued.is_none());
        let other = start("b");
        wire.answer("thread/resume", resume("b")).await;
        let b = wire.next().await;
        assert_eq!(b["method"], "turn/start");
        assert_eq!(b["params"]["threadId"], "b");
        wire.send(json!({"id":b["id"],"result":turn("other")}));
        assert_eq!(timeout(LIMIT, other).await.unwrap().unwrap(), Ok(Accepted { turn: TurnId("other".into()) }));
        wire.send(json!({"id":account["id"],"result":{"account":null}}));
        assert!(timeout(LIMIT, session.client.drained()).await.unwrap());
        assert_eq!(timeout(LIMIT, start("a")).await.unwrap().unwrap(), Ok(NotIdle));
        status(&wire, "idle").await;
        assert!(timeout(LIMIT, session.client.drained()).await.unwrap());
        let fresh = start("a");
        if !during_resume {
            wire.answer("thread/resume", resume("a")).await;
        }
        let a = wire.next().await;
        assert_eq!(a["method"], "turn/start");
        assert_eq!(a["params"]["threadId"], "a");
        wire.send(json!({"id":a["id"],"result":turn("fresh")}));
        assert_eq!(fresh.await.unwrap().unwrap(), Accepted { turn: TurnId("fresh".into()) });
        wire.quiet().await;
        engine.shutdown().await;
        std::fs::remove_dir_all(folder.parent().unwrap()).unwrap();
    }
}

#[tokio::test]
async fn an_active_status_alone_blocks_a_start_before_a_codex_load() {
    let mut site = Site::open().await;
    let inner = site.driver.engine.inner().clone();
    let id = site.driver.target.0.clone();
    inner.work.note("thread/status/changed", &json!({"threadId":id,"status":{"type":"active"}}));
    assert_eq!(site.status().status, ThreadStatus::Idle);
    site.busy().await;
    site.driver.codex.quiet().await;
    inner.work.note("thread/status/changed", &json!({"threadId":id,"status":{"type":"idle"}}));
    let turn = site.active("now-idle").await;
    site.driver.finish(&turn).await;
    site.close().await;
}

#[tokio::test]
async fn early_completion_or_a_missing_start_event_cannot_leave_a_phantom_turn() {
    for before_reply in [false, true] {
        let mut site = Site::open().await;
        let first = site.submit(INPUT, settings("m"));
        let frame = site.prompt(INPUT).await;
        let turn = TurnId("no-notification".into());
        if before_reply {
            site.driver.finish(&turn).await;
        }
        site.accept(&frame, &turn.0);
        assert_eq!(first.await.unwrap().unwrap(), Accepted { turn: turn.clone() });
        if !before_reply {
            assert_eq!(site.status().status, ThreadStatus::Working);
            site.busy().await;
            // Codex normally announces idle before it sends the turn's
            // completion. Even a turn without a start event still owns it.
            let id = site.driver.target.0.clone();
            site.driver.codex.send(json!({"method":"thread/status/changed","params":{"threadId":id,"status":{"type":"idle"}}}));
            timeout(LIMIT, async {
                while site.status().status != ThreadStatus::Idle {
                    tokio::task::yield_now().await;
                }
            })
            .await
            .unwrap();
            site.busy().await;
            site.driver.codex.quiet().await;
            site.driver.finish(&turn).await;
        }
        assert_eq!(site.status().status, ThreadStatus::Idle);
        let fresh = site.active("following").await;
        site.driver.finish(&fresh).await;
        site.close().await;
    }
}
