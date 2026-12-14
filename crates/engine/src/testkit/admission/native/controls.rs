//! The host alone chooses when to prepare a session. Compare the live
//! selections, the saved selections and every frame before a later prompt.
use super::*;

impl Native {
    /// Exercise the last check independently of the earlier snapshot and
    /// session checks. No output or prompt exists at this point.
    async fn transport_busy(&self) {
        let hub = &self.engine.inner().harnesses;
        let slot = hub.session_slot(&hub.session_key(&self.project, self.harness, Some(&self.thread)).unwrap()).unwrap();
        let session = slot.open().lock().await.as_ref().unwrap().session.clone();
        assert!(session.reserve(&TurnId("racing".into()), INPUT.into()).is_none());
    }

    async fn options(&self) -> Vec<HarnessOption> {
        self.engine.harness_options(&self.project, self.harness, Some(&self.thread), None).await.unwrap()
    }

    fn expect_control(&self, request: &Value, key: &str, value: &str) {
        if self.harness == ClaudeCode {
            let expected = match key {
                "model" => json!({"subtype":"set_model","model":value}),
                _ => json!({"subtype":"set_permission_mode","mode":value}),
            };
            assert_eq!(request["request"], expected);
        } else {
            assert_eq!(request["method"], "session/set_config_option");
            assert_eq!(request["params"], json!({"sessionId":SESSION,"configId":key,"value":value}));
        }
    }

    fn confirm(&self, frame: &Value, mode: &str) {
        if self.harness == ClaudeCode {
            self.cli.say(&success(frame, json!({"mode":mode})));
        } else {
            self.cli.say(&json!({"jsonrpc":"2.0","id":frame["id"],"result":{}}));
        }
    }

    fn reject(&self, frame: &Value) {
        if self.harness == ClaudeCode {
            self.cli.say(&json!({"type":"control_response","response":{"subtype":"error","request_id":frame["request_id"],"error":"declined"}}));
        } else {
            self.cli.say(&json!({"jsonrpc":"2.0","id":frame["id"],"error":{"code":-32602,"message":"declined"}}));
        }
    }

    async fn choices(&self, model: &str, mode: &str) {
        let options = self.options().await;
        for (id, value) in selected(self.harness, model, mode).values {
            assert_eq!(options.iter().find(|o| o.id == id).unwrap().current, value, "{id}");
        }
        assert!(self.cli.sent.is_empty());
    }

    fn prepare(&self, settings: TurnSettings) -> tokio::task::JoinHandle<Result<Vec<HarnessOption>>> {
        let (engine, project, harness, id) = (self.engine.clone(), self.project.clone(), self.harness, self.thread.clone());
        tokio::spawn(async move { engine.harness_options(&project, harness, Some(&id), Some(settings)).await })
    }
}

#[tokio::test]
async fn each_expected_choice_is_compared_without_changing_either_live_or_saved_settings() {
    for h in [ClaudeCode, Antigravity] {
        let mut site = Native::open(h, false).await;
        let target = selected(h, "other", "plan");
        site.choices("default", "default").await;
        let prep = site.prepare(target.clone());
        for (key, value) in [("model", "other"), ("mode", "plan")] {
            let frame = site.cli.next().await.unwrap();
            site.expect_control(&frame, key, value);
            site.declined(current(), NotIdle).await;
            site.confirm(&frame, value);
        }
        prep.await.unwrap().unwrap();
        site.choices("other", "plan").await;
        assert_eq!(site.summary().settings, Some(target.clone()));
        for (model, mode) in [("default", "plan"), ("other", "default")] {
            site.declined(selected(h, model, mode), NeedsPreparation).await;
            site.choices("other", "plan").await;
            assert_eq!(site.summary().settings, Some(target.clone()));
        }
        let (turn, frame) = site.allowed(target.clone(), "plan").await;
        site.declined(selected(h, "default", "default"), NotIdle).await;
        site.end(&turn, &frame, false).await;
        site.choices("other", "plan").await;
        assert_eq!(site.summary().settings, Some(target));
        site.close().await;
    }
}

#[tokio::test]
async fn a_partly_failed_explicit_preparation_cannot_be_completed_by_an_attempt() {
    for h in [ClaudeCode, Antigravity] {
        let mut site = Native::open(h, false).await;
        let before = site.summary().settings;
        let target = selected(h, "other", "plan");
        let prep = site.prepare(target.clone());
        let model = site.cli.next().await.unwrap();
        site.expect_control(&model, "model", "other");
        site.confirm(&model, "other");
        let mode = site.cli.next().await.unwrap();
        site.expect_control(&mode, "mode", "plan");
        site.reject(&mode);
        assert!(prep.await.unwrap().is_err());
        site.declined(target.clone(), NeedsPreparation).await;
        site.declined(selected(h, "default", "default"), NeedsPreparation).await;
        site.choices("other", "default").await;
        assert_eq!(site.summary().settings, before);
        let repair = site.prepare(target.clone());
        let mode = site.cli.next().await.unwrap();
        site.expect_control(&mode, "mode", "plan");
        site.confirm(&mode, "plan");
        repair.await.unwrap().unwrap();
        let (turn, frame) = site.allowed(target, "plan").await;
        site.end(&turn, &frame, false).await;
        site.close().await;
    }
}

#[tokio::test]
async fn a_held_native_start_remains_exclusive_after_its_caller_leaves() {
    for h in [ClaudeCode, Antigravity] {
        let mut site = Native::open(h, false).await;
        let (engine, thread) = (site.engine.clone(), site.thread.clone());
        let job = tokio::spawn(async move { engine.send(&thread, message("first"), selected(h, "other", "default")).await });
        let changing = site.cli.next().await.unwrap();
        site.expect_control(&changing, "model", "other");
        assert_eq!(site.summary().status, ThreadStatus::Idle);
        site.declined(current(), NotIdle).await;
        job.abort();
        assert!(job.await.unwrap_err().is_cancelled());
        let bad = site.engine.try_start_turn(&ProjectId("wrong".into()), &site.thread, message("competing"), current()).await;
        assert!(matches!(bad, Err(EngineError::NotFound { .. })));
        site.declined(current(), NotIdle).await;
        site.declined(selected(h, "other", "plan"), NotIdle).await;
        site.reject(&changing);
        site.cli.taken().await;
        site.choices("default", "default").await;
        let (turn, request) = site.allowed(current(), "default").await;
        site.end(&turn, &request, false).await;
        site.close().await;
    }
}

#[tokio::test]
async fn full_access_requires_separate_confirmation_and_an_explicit_request_every_time() {
    let full = selected(ClaudeCode, "default", "bypassPermissions");
    let manual = Native::open(ClaudeCode, false).await;
    manual.declined(full.clone(), NeedsPreparation).await;
    manual.choices("default", "default").await;
    manual.close().await;

    let mut site = Native::open(ClaudeCode, true).await;
    site.declined(current(), NeedsPreparation).await;
    let (turn, frame) = site.allowed(full, "bypassPermissions").await;
    site.end(&turn, &frame, false).await;
    assert!(site.summary().settings.unwrap().value("permissionMode").is_none());
    site.declined(current(), NeedsPreparation).await;
    let (engine, thread) = (site.engine.clone(), site.thread.clone());
    let ordinary = tokio::spawn(async move { engine.send(&thread, message("normal"), current()).await });
    let mode = site.cli.next().await.unwrap();
    site.expect_control(&mode, "mode", "default");
    site.confirm(&mode, "default");
    ordinary.await.unwrap().unwrap();
    let (turn, request) = site.prompt("normal", "default").await;
    site.end(&turn, &request, false).await;
    site.choices("default", "default").await;
    site.close().await;
}

#[tokio::test]
async fn a_between_turn_approval_is_still_busy() {
    let mut site = Native::open(ClaudeCode, false).await;
    site.cli.say(&json!({"type":"control_request","request_id":"pending","request":{"subtype":"can_use_tool","tool_name":"Bash","input":{"command":"echo present"}}}));
    loop {
        if let Event::Pending { request } = site.event().await {
            assert_eq!(request.thread, site.thread);
            break;
        }
    }
    site.transport_busy().await;
    site.declined(selected(ClaudeCode, "other", "acceptEdits"), NotIdle).await;
    site.cli.say(&json!({"type":"control_cancel_request","request_id":"pending"}));
    while !matches!(site.event().await, Event::Resolved { .. }) {}
    site.cli.taken().await;
    site.choices("default", "default").await;
    let (turn, frame) = site.allowed(current(), "default").await;
    site.end(&turn, &frame, false).await;
    site.close().await;
}

#[tokio::test]
async fn background_work_and_its_supplier_turn_never_inherit_a_competing_access_change() {
    let mut site = Native::open(ClaudeCode, false).await;
    let (first, frame) = site.allowed(current(), "default").await;
    let recorded = std::fs::read_to_string(crate::testkit::transcript::fixture_of("claude", "subagent_background")).unwrap();
    let frames: Vec<Value> = recorded.lines().map(|l| serde_json::from_str(l).unwrap()).collect();
    let emit = |index: usize| {
        let mut event = frames[index]["frame"].clone();
        event["session_id"] = json!(SESSION);
        site.cli.say(&event);
    };
    let start = frames.iter().position(|e| e["label"] == "system/task_started").unwrap();
    let tool = frames[..start].iter().rposition(|e| e["label"] == "assistant").unwrap();
    for index in tool..=start {
        emit(index);
    }
    site.cli.taken().await;
    site.end(&first, &frame, false).await;
    assert_eq!(site.summary().status, ThreadStatus::Idle);
    site.transport_busy().await;
    site.declined(selected(ClaudeCode, "default", "acceptEdits"), NotIdle).await;
    site.declined(current(), NotIdle).await;
    site.choices("default", "default").await;
    let done = frames.iter().find(|e| e["label"] == "system/task_notification").unwrap();
    let mut note = done["frame"].clone();
    note["session_id"] = json!(SESSION);
    site.cli.say(&note);
    site.cli.say(&json!({"type":"system","subtype":"init","session_id":SESSION,"permissionMode":"default"}));
    let own = site.started().await;
    site.cli.taken().await;
    site.declined(selected(ClaudeCode, "other", "acceptEdits"), NotIdle).await;
    site.check(Some(&own)).await;
    site.choices("default", "default").await;
    site.end(&own, &Value::Null, false).await;
    site.cli.taken().await;
    let (fresh, frame) = site.allowed(selected(ClaudeCode, "default", "default"), "default").await;
    site.end(&fresh, &frame, false).await;
    site.close().await;
}

#[tokio::test]
async fn a_restricted_claude_session_never_attempts_to_prepare_full_access() {
    let mut site = Native::with_policy(ClaudeCode, false, ToolPolicy::ApplicationCatalog).await;
    let full = selected(ClaudeCode, "default", "bypassPermissions");
    let before = site.summary();
    let conditional = site.engine.try_start_turn(&site.project, &site.thread, message(INPUT), full.clone()).await;
    let ordinary = site.engine.send(&site.thread, message(INPUT), full).await;
    let expected = EngineError::Invalid { message: "Full access is unavailable in a restricted session.".into() };
    assert_eq!(conditional, Err(expected.clone()));
    assert_eq!(ordinary, Err(expected));
    assert_eq!(site.summary(), before);
    assert_eq!(site.given.started.load(Ordering::SeqCst), 1);
    assert!(site.cli.sent.is_empty());
    let (turn, frame) = site.allowed(current(), "default").await;
    site.end(&turn, &frame, false).await;
    site.close().await;
}

#[tokio::test]
async fn undeclared_inputs_and_a_removed_native_project_never_reach_a_supplier() {
    for harness in [ClaudeCode, Antigravity] {
        let mut site = Native::open(harness, false).await;
        let mut attach = message("file");
        attach.attachments.push(Attachment::File { path: "a.txt".into() });
        let mut mention = message("peer");
        mention.threads.push(ThreadRef { thread: ThreadId("peer".into()), title: None });
        for (msg, expected) in [(attach, HarnessAction::Attach), (mention, HarnessAction::Mention)] {
            let result = site.engine.try_start_turn(&site.project, &site.thread, msg, current()).await;
            assert!(matches!(result, Err(EngineError::Unsupported { action, .. }) if action == expected));
        }
        let wrong = site.engine.try_start_turn(&ProjectId("missing".into()), &site.thread, message(INPUT), current()).await;
        assert!(matches!(wrong, Err(EngineError::NotFound { .. })));
        assert!(site.cli.sent.is_empty());
        let (turn, frame) = site.allowed(current(), "default").await;
        site.end(&turn, &frame, false).await;
        site.engine.remove_project(&site.project).await.unwrap();
        let removed = site.engine.try_start_turn(&site.project, &site.thread, message(INPUT), current()).await;
        assert!(matches!(removed, Err(EngineError::NotFound { .. })));
        assert_eq!(site.given.started.load(Ordering::SeqCst), 1);
        site.close().await;
    }
}

#[tokio::test]
async fn a_conditional_prompt_uses_the_selected_projects_current_workflow() {
    for harness in [ClaudeCode, Antigravity] {
        let mut site = Native::open(harness, false).await;
        let dir = site.root.join("project/.chirality/workflows/estimate");
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("WORKFLOW.md");
        std::fs::write(&file, "Earlier instructions.").unwrap();
        let flow = site.engine.workflows(&site.project).await.unwrap().into_iter().find(|w| w.name == "estimate").unwrap();
        let mut input = message(INPUT);
        input.workflow = Some(flow.id.clone());
        std::fs::remove_file(&file).unwrap();
        let before = site.summary();
        let gone = site.engine.try_start_turn(&site.project, &site.thread, input.clone(), current()).await;
        assert!(matches!(gone, Err(EngineError::NotFound { .. })));
        assert_eq!(site.summary(), before);
        assert!(site.cli.sent.is_empty());
        assert!(site.engine.snapshot().queued.is_none());

        let body = "Check quantities before calculating.";
        std::fs::write(&file, body).unwrap();
        let result = site.engine.try_start_turn(&site.project, &site.thread, input, current()).await.unwrap();
        let expected = format!("{INPUT}\n\n<workflow>\n<name>estimate</name>\n<path>{}</path>\n{body}\n</workflow>", flow.id.0);
        let (turn, frame) = site.prompt(&expected, "default").await;
        assert_eq!(result, Accepted { turn: turn.clone() });
        site.check(Some(&turn)).await;
        site.end(&turn, &frame, false).await;
        site.close().await;
    }
}

#[tokio::test]
async fn a_refusal_leaves_the_following_peer_delivery_at_the_prepared_choices() {
    for h in [ClaudeCode, Antigravity] {
        for competing in [false, true] {
            let mut site = Native::open(h, false).await;
            let baseline = site.summary().settings;
            if competing {
                let mode = if h == ClaudeCode { "acceptEdits" } else { "plan" };
                site.declined(selected(h, "other", mode), NeedsPreparation).await;
            }
            site.choices("default", "default").await;
            let (engine, thread) = (site.engine.clone(), site.thread.clone());
            let peer = ThreadId("peer".into());
            let incoming = engine.send_from(&thread, peer.clone(), Some(TurnEnd::Completed), message("previous report"));
            let (sent, frame) = tokio::join!(incoming, site.cli.next());
            sent.unwrap();
            let frame = frame.unwrap();
            let text = if h == ClaudeCode {
                assert_eq!(frame["type"], "user");
                site.cli.say(&json!({"type":"command_lifecycle","state":"started","session_id":SESSION,"command_uuid":frame["uuid"]}));
                site.cli.say(&json!({"type":"system","subtype":"init","session_id":SESSION,"permissionMode":"default"}));
                frame["message"]["content"].as_str().unwrap()
            } else {
                assert_eq!(frame["method"], "session/prompt");
                frame["params"]["prompt"][0]["text"].as_str().unwrap()
            };
            let (origin, content) = crate::assignment::mark::parse(text).unwrap();
            assert_eq!((origin.thread, origin.report, content), (peer, Some(TurnEnd::Completed), "previous report"));
            let turn = site.started().await;
            site.cli.taken().await;
            site.check(Some(&turn)).await;
            site.end(&turn, &frame, false).await;
            site.choices("default", "default").await;
            assert_eq!(site.summary().settings, baseline);
            site.close().await;
        }
    }
}

#[tokio::test]
async fn when_a_native_lease_cannot_begin_no_prompt_or_false_receipt_is_sent() {
    let mut site = Native::open(Antigravity, false).await;
    let hub = &site.engine.inner().harnesses;
    let slot = hub.session_slot(&hub.session_key(&site.project, site.harness, Some(&site.thread)).unwrap()).unwrap();
    let bridge = slot.open().lock().await.as_ref().unwrap().tools.clone().unwrap();
    bridge.close().await;
    let outcome = site.engine.try_start_turn(&site.project, &site.thread, message(INPUT), current()).await;
    assert!(matches!(outcome, Err(EngineError::Invalid { .. })));
    let turn = site.started().await;
    loop {
        if let Event::TurnEnded { turn: ended, state, .. } = site.event().await {
            assert_eq!(ended, turn);
            assert!(matches!(state, TurnState::Failed { .. }));
            break;
        }
    }
    site.close().await;
}

#[tokio::test]
async fn a_supplier_report_of_full_access_cannot_replace_explicit_preparation() {
    let mut site = Native::open(ClaudeCode, true).await;
    let normal = selected(ClaudeCode, "default", "default");
    let prepare = site.prepare(normal.clone());
    let mode = site.cli.next().await.unwrap();
    site.expect_control(&mode, "mode", "default");
    site.confirm(&mode, "default");
    prepare.await.unwrap().unwrap();
    site.choices("default", "default").await;
    let (turn, frame) = site.allowed(normal, "default").await;
    site.cli.say(&json!({"type":"system","subtype":"status","session_id":SESSION,"permissionMode":"bypassPermissions"}));
    site.end(&turn, &frame, false).await;
    let hub = &site.engine.inner().harnesses;
    let slot = hub.session_slot(&hub.session_key(&site.project, site.harness, Some(&site.thread)).unwrap()).unwrap();
    let session = slot.open().lock().await.as_ref().unwrap().session.clone();
    assert!(session.allows_full_access());
    assert!(session.options().iter().any(|o| o.id == "permissionMode" && o.current == "bypassPermissions"));
    assert!(session.confirmed_options().is_none());
    assert!(site.summary().settings.unwrap().value("permissionMode").is_none());
    let full = selected(ClaudeCode, "default", "bypassPermissions");
    site.declined(full.clone(), NeedsPreparation).await;
    // The unconfirmed mode is no longer an offered choice. First restore
    // a permitted mode, then explicitly select and confirm Full access.
    let reset = site.prepare(selected(ClaudeCode, "default", "default"));
    let request = site.cli.next().await.unwrap();
    site.expect_control(&request, "mode", "default");
    site.confirm(&request, "default");
    reset.await.unwrap().unwrap();
    let prepare = site.prepare(full.clone());
    let confirm = site.cli.next().await.unwrap();
    site.expect_control(&confirm, "mode", "bypassPermissions");
    site.confirm(&confirm, "bypassPermissions");
    prepare.await.unwrap().unwrap();
    let (turn, frame) = site.allowed(full, "bypassPermissions").await;
    site.end(&turn, &frame, false).await;
    site.close().await;
}
