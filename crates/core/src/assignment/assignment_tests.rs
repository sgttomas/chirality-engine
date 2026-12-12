//! Assignment on every pair of harnesses, through the engine's tools as a
//! supplier calls them: each case the Codex-only module covered, run for
//! every assigner's and assigned thread's harness.

use serde_json::json;

use super::fake::*;
use super::*;
use crate::api::Harness;

pub(super) fn marked(from: &ThreadId, title: Option<&str>, report: Option<TurnEnd>, text: &str) -> String {
    mark::marked(&MessageFrom { thread: from.clone(), title: title.map(String::from), report }, text)
}

#[tokio::test]
async fn every_pair_assigns_messages_finds_reads_hears_reports_and_closes() {
    for (from, to) in pairs() {
        let world = World::new(&root(&format!("pair-{from:?}-{to:?}")));
        let lead = world.thread(from, Access::FullAccess).await;
        let made = world.answer(&lead, "assign", json!({"title": "Piles", "brief": "Check the piles.", "harness": to})).await;
        let worker = ThreadId(made["thread"].as_str().unwrap().into());
        assert_eq!((made["harness"].clone(), crate::owner(&worker)), (json!(to), to), "{from:?} to {to:?}");
        assert!(world.engine.core().working(&worker), "the supplier reports the brief running");
        let summary = world.summary(&worker);
        assert_eq!((summary.assigned_by.as_ref(), summary.title.as_deref()), (Some(&lead), Some("Piles")));
        assert_eq!(world.fake(to).sent(&worker), [marked(&lead, None, None, "Check the piles.")], "the brief is marked as from the assigner");
        world.end(&worker, "The piles are fine.").await;
        world.settled().await;
        let report = marked(&worker, Some("Piles"), Some(TurnEnd::Completed), "The piles are fine.");
        assert_eq!(world.fake(from).sent(&lead).last(), Some(&report), "{from:?} to {to:?}: the report reaches the assigner");
        let view = world.engine.read_thread(&lead).await.unwrap();
        let ItemBody::UserMessage { from: sender, text, .. } = &view.turns.last().unwrap().items[0].body else { panic!("a message") };
        assert_eq!((sender.as_ref().map(|s| (&s.thread, s.report)), text.as_str()), (Some((&worker, Some(TurnEnd::Completed))), "The piles are fine."));
        world.end(&lead, "Noted.").await;
        world.settled().await;
        assert_eq!(world.fake(to).sent(&worker).len(), 1, "a report's turn reports nothing");

        // Found among the threads before it is read.
        let listed = world.answer(&lead, "threads", json!({})).await;
        let found = listed["threads"].as_array().unwrap().iter().find(|t| t["id"] == worker.0).expect("the assigned thread is listed");
        assert_eq!((found["relation"].as_str(), found["harness"].clone(), found["project"].as_str()), (Some("you assigned it"), json!(to), Some("P")));
        let other = world.answer(&worker, "threads", json!({})).await;
        assert!(other["threads"].as_array().unwrap().iter().any(|t| t["id"] == lead.0 && t["relation"] == "it assigned you"));
        let read = world.answer(&lead, "read", json!({"thread": found["id"]})).await;
        assert_eq!((read["title"].as_str(), read["status"].as_str()), (Some("Piles"), Some("idle")));
        let kinds: Vec<&str> = read["items"].as_array().unwrap().iter().map(|i| i["kind"].as_str().unwrap()).collect();
        assert_eq!(kinds, ["reply", "message"], "the brief is a message from the assigner");
        assert_eq!(read["items"][1]["from"]["thread"], lead.0);

        let sent = world.answer(&lead, "message", json!({"thread": worker.0, "text": "And the deck."})).await;
        assert_eq!(sent["delivered"], "now");
        assert_eq!(world.fake(to).sent(&worker).last(), Some(&marked(&lead, None, None, "And the deck.")));
        world.end(&worker, "The deck is fine.").await;
        world.settled().await;
        assert_eq!(world.fake(from).sent(&lead).last(), Some(&marked(&worker, Some("Piles"), Some(TurnEnd::Completed), "The deck is fine.")));
        world.end(&lead, "Noted.").await;

        assert_eq!(world.answer(&lead, "close", json!({"thread": worker.0})).await["closed"], true);
        let reports = world.fake(from).sent(&lead).len();
        world.answer(&lead, "message", json!({"thread": worker.0, "text": "One more."})).await;
        world.end(&worker, "Done.").await;
        world.settled().await;
        assert_eq!(world.fake(from).sent(&lead).len(), reports, "{from:?} to {to:?}: a closed assignment reports no more");
    }
}

#[tokio::test]
async fn a_message_to_a_running_thread_waits_for_its_turn_and_never_steers() {
    for (from, to) in pairs() {
        let world = World::new(&root(&format!("waits-{from:?}-{to:?}")));
        let (lead, other) = (world.thread(from, Access::Ask).await, world.thread(to, Access::Ask).await);
        world.engine.send(&other, message("Work on."), at(Access::Ask)).await.unwrap();
        let sent = world.answer(&lead, "message", json!({"thread": other.0, "text": "When you can."})).await;
        assert_eq!(sent["delivered"], "when its running turn ends");
        assert_eq!(world.fake(to).sent(&other).len(), 2, "nothing steered the running turn");
        world.end(&other, "Worked.").await;
        world.until("the message to start its own turn", || world.fake(to).sent(&other).len() == 3).await;
        assert_eq!(world.fake(to).sent(&other)[2], marked(&lead, None, None, "When you can."));
        assert!(world.fake(to).calls().last().unwrap().ends_with("Ask"), "with the receiving thread's own access");
    }
}

#[tokio::test]
async fn a_turn_the_person_starts_in_an_assigned_thread_reports_nothing() {
    for (from, to) in pairs() {
        let world = World::new(&root(&format!("person-{from:?}-{to:?}")));
        let lead = world.thread(from, Access::FullAccess).await;
        let made = world.answer(&lead, "assign", json!({"title": "T", "brief": "Go.", "harness": to})).await;
        let worker = ThreadId(made["thread"].as_str().unwrap().into());
        world.end(&worker, "Gone.").await;
        world.settled().await;
        world.end(&lead, "Noted.").await;
        let heard = world.fake(from).sent(&lead).len();
        world.engine.send(&worker, message("From the person."), at(Access::Ask)).await.unwrap();
        world.end(&worker, "To the person.").await;
        world.settled().await;
        assert_eq!(world.fake(from).sent(&lead).len(), heard, "{from:?} to {to:?}");
    }
}

#[tokio::test]
async fn an_assigned_thread_starts_within_its_assigners_access_or_is_refused_with_nothing_started() {
    use Access::*;
    for (from, to) in pairs() {
        for (assigner, asked) in [(ReadOnly, Some(FullAccess)), (Ask, None), (Ask, Some(ReadOnly)), (FullAccess, Some(Ask)), (FullAccess, None)] {
            let world = World::new(&root(&format!("access-{from:?}-{to:?}-{assigner:?}")));
            let lead = world.thread(from, assigner).await;
            let mut args = json!({"title": "T", "brief": "Go.", "harness": to});
            if let Some(asked) = asked {
                args["access"] = json!(asked);
            }
            let opened = world.call(&lead, "assign", args).await;
            let call = world.fake(to).calls().into_iter().rfind(|c| c.contains("within")).unwrap();
            // The level asked for, or none: the adapter's to choose under the ceiling.
            assert!(call.starts_with(&format!("open {:?} within {assigner:?}", asked.unwrap_or(Unknown))), "{call}");
            if to == Harness::Antigravity && assigner != FullAccess {
                assert!(!opened.success, "Antigravity has no level below full access");
                assert!(world.engine.snapshot().threads.iter().all(|t| t.assigned_by.is_none()) && world.engine.snapshot().threads.len() == 1, "nothing started");
                continue;
            }
            let worker = world.engine.snapshot().threads.into_iter().find(|t| t.assigned_by.as_ref() == Some(&lead)).unwrap();
            // The access it started at, as its harness's adapter knows it.
            let ToolContent::Text(text) = &opened.content[0] else { panic!("text") };
            let started: Access = serde_json::from_value(serde_json::from_str::<serde_json::Value>(text).unwrap()["access"].clone()).unwrap();
            assert_eq!(Some(started), crate::ports::HarnessAdapter::access_ceiling(world.fake(to).as_ref(), &worker.id), "{from:?} to {to:?} under {assigner:?}");
            assert!(started.within(assigner), "{from:?} to {to:?} under {assigner:?}");
        }
    }
}

#[tokio::test]
async fn an_assigners_access_the_supplier_does_not_say_is_no_ceiling_but_read_only() {
    let world = World::new(&root("unknown-ceiling"));
    let lead = world.thread(Harness::ClaudeCode, Access::FullAccess).await;
    world.fake(Harness::ClaudeCode).ceilings.lock().unwrap().clear();
    world.answer(&lead, "assign", json!({"title": "T", "brief": "Go.", "harness": "codex", "access": "fullAccess"})).await;
    let call = world.fake(Harness::Codex).calls().into_iter().rfind(|c| c.contains("within")).unwrap();
    assert_eq!(call, "open FullAccess within Unknown -", "another harness takes none of the assigner's selections");
    let worker = world.engine.snapshot().threads.into_iter().find(|t| t.assigned_by.as_ref() == Some(&lead)).unwrap();
    assert_eq!(worker.settings.unwrap().access, Access::ReadOnly);
    let same = world.answer(&lead, "assign", json!({"title": "T", "brief": "Go.", "model": "big"})).await;
    let call = world.fake(Harness::ClaudeCode).calls().into_iter().rfind(|c| c.contains("within")).unwrap();
    assert_eq!((call.as_str(), same["harness"].as_str()), ("open Unknown within Unknown big", Some("claudeCode")), "its own harness, the model named");
}

#[tokio::test]
async fn a_subagent_its_supplier_names_is_refused_every_tool_and_takes_no_message() {
    for harness in Harness::ALL {
        let world = World::new(&root(&format!("subagent-{harness:?}")));
        let (lead, other) = (world.thread(harness, Access::FullAccess).await, world.thread(harness, Access::Ask).await);
        let child = ThreadId(format!("{}-child", lead.0));
        world.fake(harness).subagents.lock().unwrap().insert(lead.clone(), other.clone());
        for (tool, args) in [("assign", json!({"title": "T", "brief": "Go."})), ("message", json!({"thread": other.0, "text": "x"})), ("threads", json!({})), ("read", json!({"thread": other.0})), ("close", json!({"thread": other.0}))] {
            assert_eq!(world.refused(&lead, tool, args).await, SUBAGENT_REFUSED, "{harness:?} {tool}");
        }
        let unknown = world.refused(&child, "threads", json!({})).await;
        assert!(unknown.contains("not found"), "{unknown}");
        let mut summary = world.summary(&other);
        summary.subagent = Some(Subagent { parent: lead.clone(), path: "/root/w".into(), nickname: None });
        world.engine.core().store.apply(harness, vec![crate::sink::Update::Thread(summary)]);
        world.fake(harness).subagents.lock().unwrap().clear();
        assert_eq!(world.refused(&other, "assign", json!({"title": "T", "brief": "Go."})).await, SUBAGENT_REFUSED, "listed as a subagent");
        let to_subagent = world.refused(&lead, "message", json!({"thread": other.0, "text": "x"})).await;
        assert_eq!(to_subagent, "A subagent takes its messages from the agent that started it.");
    }
}

#[tokio::test]
async fn assign_names_another_project_and_a_workflow_and_refuses_what_is_not_there() {
    let world = World::new(&root("projects"));
    let folder = world.projects[1].path.join(".chirality/workflows/estimate");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("WORKFLOW.md"), "---\nname: Estimate\ndescription: Estimates.\n---\nEstimate.\n").unwrap();
    let lead = world.thread(Harness::Codex, Access::FullAccess).await;
    let made = world.answer(&lead, "assign", json!({"title": "T", "brief": "Go.", "project": "q", "workflow": "estimate", "harness": "claudeCode"})).await;
    assert_eq!(made["project"], "Q");
    let picked = world.engine.workflows(&world.projects[1].id).await.unwrap().remove(0);
    let by_id = world.answer(&lead, "assign", json!({"title": "By ID", "brief": "Go.", "project": "q", "workflow": picked.id.0})).await;
    assert_eq!(by_id["project"], "Q");
    let worker = ThreadId(made["thread"].as_str().unwrap().into());
    assert_eq!(world.summary(&worker).project, ProjectId("q".into()));
    let by_path = world.answer(&lead, "assign", json!({"title": "T", "brief": "Go.", "project": world.projects[1].path})).await;
    assert_eq!(by_path["project"], "Q");
    let refused = world.refused(&lead, "assign", json!({"title": "T", "brief": "Go.", "project": "elsewhere"})).await;
    assert_eq!(refused, "There is no project \"elsewhere\"; the projects are \"P\", \"Q\".");
    let refused = world.refused(&lead, "assign", json!({"title": "T", "brief": "Go.", "workflow": "none"})).await;
    assert_eq!(refused, "There is no workflow \"none\" in P.");
    assert!(world.refused(&lead, "assign", json!({"title": "T"})).await.starts_with("Invalid arguments: "));
    assert!(world.refused(&lead, "assign", json!({"title": "T", "brief": "b", "harness": "other"})).await.starts_with("Invalid arguments: "));
    assert_eq!(world.refused(&lead, "other", json!({})).await, "There is no tool chirality.other.");
}

#[tokio::test]
async fn message_read_and_close_refuse_this_thread_and_what_it_did_not_assign() {
    let world = World::new(&root("refusals"));
    let (lead, other) = (world.thread(Harness::Codex, Access::Ask).await, world.thread(Harness::Antigravity, Access::Ask).await);
    assert_eq!(world.refused(&lead, "message", json!({"thread": lead.0, "text": "x"})).await, "That is this thread.");
    assert_eq!(world.refused(&lead, "read", json!({"thread": lead.0})).await, "That is this thread.");
    assert_eq!(world.refused(&lead, "close", json!({"thread": other.0})).await, "This thread did not assign that thread.");
    for tool in ["message", "read", "close"] {
        let missing = world.refused(&lead, tool, json!({"thread": "codex-none", "text": "x"})).await;
        assert!(missing.contains("not found") || missing.starts_with("Invalid arguments"), "{tool}: {missing}");
    }
}

#[tokio::test]
async fn a_brief_whose_turn_ends_before_its_assignment_is_recorded_still_reports() {
    for (from, to) in pairs().into_iter().filter(|(_, to)| *to != Harness::Antigravity) {
        let world = World::new(&root(&format!("quick-{from:?}-{to:?}")));
        let lead = world.thread(from, Access::Ask).await;
        *world.fake(to).quick.lock().unwrap() = Some("At once.".into());
        let made = world.answer(&lead, "assign", json!({"title": "T", "brief": "Go.", "harness": to})).await;
        let worker = ThreadId(made["thread"].as_str().unwrap().into());
        world.settled().await;
        assert_eq!(world.fake(from).sent(&lead).last(), Some(&marked(&worker, Some("T"), Some(TurnEnd::Completed), "At once.")), "{from:?} to {to:?}");
    }
}

#[tokio::test]
async fn the_engines_tools_are_pre_approved_and_its_own_namespace_alone_is_served_beside_an_applications() {
    let own = tools::namespace(&[]);
    assert!(own.tools.iter().all(|t| t.approval == ToolApproval::PreApproved));
    assert_eq!(own.tools.iter().map(|t| t.name.as_str()).collect::<Vec<_>>(), ["assign", "message", "threads", "read", "close"]);
    assert!(own.check().is_ok());
    let asking = Binding::asking(&["read"]).served(None);
    let tools = &asking.tools().namespaces[0].tools;
    assert_eq!(tools.iter().filter(|t| t.approval == ToolApproval::Ask).map(|t| t.name.as_str()).collect::<Vec<_>>(), ["read"]);
    let mut changed = own.clone();
    changed.tools[0].description.push('.');
    let handler = Arc::new(|_: ToolCall| async { ToolOutput::text("the application's") });
    let app = AppTools { namespaces: vec![ToolNamespace { name: "estimate".into(), description: "E.".into(), tools: own.tools[..1].to_vec() }], handler };
    let served = Binding::new().served(Some(app.clone()));
    assert_eq!(served.tools().namespaces.iter().map(|n| n.name.as_str()).collect::<Vec<_>>(), ["chirality", "estimate"]);
    assert_eq!(served.application_tools().map(|a| a.namespaces.clone()), Some(app.namespaces.clone()), "the application's alone, apart");
    assert!(check_namespaces(&served.tools().namespaces).is_err() && AppTools { namespaces: vec![changed], ..app.clone() }.check().is_err(), "no application declares it");
    let call = |namespace: &str| ToolCall { thread: id("t"), project: ProjectId("p".into()), turn: TurnId("t".into()), item: ItemId("i".into()), namespace: Some(namespace.into()), tool: "assign".into(), arguments: "{}".into() };
    assert_eq!(served.tools().handler.call(call("estimate")).await, ToolOutput::text("the application's"));
    assert_eq!(served.tools().handler.call(call(NAMESPACE)).await, ToolOutput::failure("The engine has shut down."), "unbound");
    let alone = Binding::new().served(None);
    assert!(alone.application_tools().is_none());
    assert_eq!(alone.tools().handler.call(call("estimate")).await, ToolOutput::failure("Unsupported tool."));
}

#[tokio::test]
async fn an_assigner_settles_once_every_thread_it_is_opening_is_open() {
    let assignments = Assignments::default();
    let lead = id("lead");
    let (first, second) = (assignments.opening(&lead), assignments.opening(&lead));
    assert_eq!(assignments.openers(), std::slice::from_ref(&lead));
    let opening = &assignments;
    let opened = async move {
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        drop(first);
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        assert!(opening.any_opening(), "the second is still opening");
        drop(second);
    };
    let both = async { tokio::join!(assignments.settled(&lead), opened) };
    tokio::time::timeout(std::time::Duration::from_secs(2), both).await.expect("settled once both are open");
    assert!(!assignments.any_opening());
    assert_eq!(assignments.openers(), Vec::<ThreadId>::new());
}

#[test]
fn each_status_is_one_word_of_the_listing() {
    let statuses = [ThreadStatus::NeedsApproval, ThreadStatus::NeedsAnswer, ThreadStatus::Working, ThreadStatus::Failed { message: "x".into() }, ThreadStatus::Idle];
    let words: Vec<&str> = statuses.iter().map(tools::status_word).collect();
    assert_eq!(words, ["waiting on the person", "waiting on the person", "running", "failed", "idle"]);
}

#[tokio::test]
async fn a_message_runs_at_its_receivers_own_access_and_one_not_known_runs_read_only() {
    for to in Harness::ALL {
        let world = World::new(&root(&format!("receiving-{to:?}")));
        let lead = world.thread(Harness::Codex, Access::FullAccess).await;
        for (own, delivered) in [(Access::ReadOnly, "ReadOnly"), (Access::Ask, "Ask"), (Access::Unknown, "ReadOnly")] {
            let other = world.thread(to, own).await;
            world.answer(&lead, "message", json!({"thread": other.0, "text": "Look."})).await;
            let prompt = world.fake(to).calls().into_iter().rev().find(|c| c.starts_with(&format!("prompt {} ", other.0))).expect("prompted");
            assert!(prompt.ends_with(delivered), "{to:?} at {own:?}: {prompt}, never the sender's full access");
            world.end(&other, "Looked.").await;
            world.settled().await;
            world.end(&lead, "Heard.").await;
        }
    }
}

#[tokio::test]
async fn every_event_of_an_assigned_thread_names_its_assigner_and_title() {
    for (from, to) in pairs() {
        let world = World::new(&root(&format!("told-{from:?}-{to:?}")));
        let lead = world.thread(from, Access::FullAccess).await;
        let mut events = world.engine.subscribe();
        let made = world.answer(&lead, "assign", json!({"title": "Piles", "brief": "Check the piles.", "harness": to})).await;
        let worker = ThreadId(made["thread"].as_str().unwrap().into());
        let told: Vec<ThreadSummary> = std::iter::from_fn(|| events.try_recv().ok()).filter_map(|n| match n.event {
            Event::Thread { thread } if thread.id == worker => Some(thread),
            _ => None,
        }).collect();
        assert!(!told.is_empty(), "{from:?} to {to:?}");
        for thread in told {
            assert_eq!((thread.assigned_by.as_ref(), thread.title.as_deref()), (Some(&lead), Some("Piles")), "{from:?} to {to:?}");
        }
    }
}

#[test]
fn a_recipients_last_report_once_done_is_not_held() {
    let assignments = Assignments::default();
    let (first, second) = (ThreadId("first".into()), ThreadId("second".into()));
    let (none, done) = assignments.reserve_report(&first);
    assert!(none.is_none());
    let (_, pending) = assignments.reserve_report(&second);
    done.send(()).unwrap();
    let (waits, _) = assignments.reserve_report(&second);
    assert!(waits.is_some(), "the second's earlier report is still waited on");
    assert_eq!(assignments.last_report.lock().unwrap().keys().collect::<Vec<_>>(), [&second], "the first's, done, is dropped");
    drop(pending);
}

#[tokio::test]
async fn a_read_going_on_from_a_suppliers_page_asks_the_supplier_for_it() {
    let world = World::new(&root("read-page"));
    let (lead, other) = (world.thread(Harness::Codex, Access::Ask).await, world.thread(Harness::ClaudeCode, Access::Ask).await);
    let first = world.answer(&lead, "read", json!({"thread": other.0, "limit": 1})).await;
    let mut before: serde_json::Value = serde_json::from_str(first["before"].as_str().unwrap()).unwrap();
    // A supplier that reads its history whole gives the same page whichever is named.
    before["page"] = json!("its-own-page");
    let rest = world.answer(&lead, "read", json!({"thread": other.0, "before": before.to_string()})).await;
    let kinds: Vec<&str> = rest["items"].as_array().unwrap().iter().filter_map(|i| i["kind"].as_str()).collect();
    assert_eq!((first["items"][0]["kind"].as_str(), kinds.as_slice()), (Some("reply"), ["person"].as_slice()));
}

#[tokio::test]
async fn assign_says_the_access_the_new_thread_started_at_as_its_adapter_knows_it() {
    let world = World::new(&root("started-at"));
    let lead = world.thread(Harness::Codex, Access::Ask).await;
    world.fake(Harness::ClaudeCode).summaries_unknown.store(true, std::sync::atomic::Ordering::SeqCst);
    let made = world.answer(&lead, "assign", json!({"title": "T", "brief": "Go.", "harness": "claudeCode", "access": "readOnly"})).await;
    let worker = ThreadId(made["thread"].as_str().unwrap().into());
    assert_eq!(world.summary(&worker).settings.map(|s| s.access), Some(Access::Unknown), "its summary says none");
    assert_eq!(made["access"], "readOnly");
}

/// A report's look waits while its assigner's `assign` is opening a thread,
/// since that thread's first turn can end before the assignment is recorded;
/// another assigner's opening holds it not at all.
#[tokio::test]
async fn a_look_waits_until_its_assigner_opens_no_thread() {
    use std::time::Duration;
    let assignments = Assignments::default();
    let (lead, other) = (ThreadId("lead".into()), ThreadId("other".into()));
    let first = assignments.opening(&lead);
    tokio::time::timeout(Duration::from_secs(1), assignments.settled(&other)).await.expect("another assigner's opening holds no one");
    let mut waiting = std::pin::pin!(assignments.settled(&lead));
    assert!(tokio::time::timeout(Duration::from_millis(50), &mut waiting).await.is_err(), "held while its assign opens a thread");
    let second = assignments.opening(&lead);
    drop(first);
    assert!(tokio::time::timeout(Duration::from_millis(50), &mut waiting).await.is_err(), "held while another of its assigns opens one");
    drop(second);
    tokio::time::timeout(Duration::from_secs(1), waiting).await.expect("let go once it opens none");
}

/// Reports are settled only once every turn end told has been looked at.
#[tokio::test]
async fn reports_are_settled_once_every_told_end_is_looked_at() {
    use std::sync::atomic::Ordering::SeqCst;
    let world = World::new(&root("reports-settled"));
    let core = world.engine.core();
    assert!(world.engine.reports_settled(), "nothing told");
    core.store.told_ends.fetch_add(1, SeqCst);
    assert!(!world.engine.reports_settled(), "an end told and not looked at");
    core.assignments.looked.fetch_add(1, SeqCst);
    assert!(world.engine.reports_settled(), "every end looked at");
}

#[tokio::test]
async fn only_an_assignment_recovered_from_history_awaits_confirmation() {
    let world = World::new(&root("confirmation"));
    let lead = world.thread(Harness::Codex, Access::Ask).await;
    let worker = world.thread(Harness::Codex, Access::Ask).await;
    let mut summary = world.summary(&worker);
    summary.assigned_by = Some(lead.clone());
    let store = &world.engine.core().store;
    assert!(!store.unconfirmed(&worker));
    store.apply(Harness::Codex, vec![crate::sink::Update::Thread(summary)]);
    assert!(store.unconfirmed(&worker));
    store.confirmed(&worker);
    assert!(!store.unconfirmed(&worker));
    assert_eq!(store.assignment(&worker), (Some(lead), false));
}
