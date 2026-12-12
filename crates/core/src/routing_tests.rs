//! The routing index: what it records of each harness's threads, what it
//! keeps when a project goes, and that a write interrupted at any step loses
//! no thread recorded before it.

use std::path::PathBuf;

use super::*;
use crate::sink::Update;
use crate::store::Store;

struct Scratch(PathBuf);

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn scratch(name: &str) -> Scratch {
    let dir = std::env::temp_dir().join(format!("chirality-routing-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    Scratch(dir)
}

fn project(id: &str) -> Project {
    Project { id: ProjectId(id.into()), name: id.into(), path: PathBuf::from(format!("/{id}")) }
}

fn thread(id: &str, project: &str, updated_at: i64) -> ThreadSummary {
    ThreadSummary {
        harness: Harness::Codex,
        id: ThreadId(id.into()),
        project: ProjectId(project.into()),
        title: Some(format!("Title of {id}")),
        status: ThreadStatus::Working,
        unread: true,
        forked_from: Some(ThreadId("elsewhere".into())),
        subagent: None,
        assigned_by: None,
        updated_at,
        settings: None,
    }
}

fn turn(access: Access) -> TurnSettings {
    TurnSettings { access, values: [("model".to_string(), "gpt-6.2-astra".to_string()), ("effort".to_string(), "high".to_string())].into() }
}

fn chosen(mode: &str) -> TurnSettings {
    TurnSettings { access: Access::Unknown, values: [("mode".to_string(), mode.to_string())].into() }
}

/// A store recording into the index in `dir`, with the projects `p` and `q`.
fn store(dir: &Path) -> Store {
    let store = Store::new();
    store.route_with(Routes::load(dir).unwrap());
    store.set_projects(vec![project("p"), project("q")]);
    store
}

#[test]
fn each_harness_records_what_opens_its_threads_and_they_come_back_from_disk() {
    let dir = scratch("each");
    let store = store(&dir.0);
    let codex = ThreadSummary { settings: Some(turn(Access::FullAccess)), ..thread("019a", "p", 30) };
    let subagent = ThreadSummary { subagent: Some(Subagent { parent: ThreadId("019a".into()), path: "/root/worker".into(), nickname: Some("Boole".into()) }), ..thread("019b", "p", 10) };
    let claude = ThreadSummary { harness: Harness::ClaudeCode, settings: Some(chosen("plan")), ..thread("claudeCode:s1", "p", 20) };
    let agy = ThreadSummary { harness: Harness::Antigravity, settings: Some(chosen("auto")), ..thread("antigravity:s1", "q", 5) };
    store.apply(Harness::Codex, vec![Update::Thread(codex), Update::Thread(subagent)]);
    store.apply(Harness::ClaudeCode, vec![Update::Thread(claude)]);
    store.apply(Harness::Antigravity, vec![Update::Thread(agy)]);

    let reopened = Routes::load(&dir.0).unwrap();
    let recorded = reopened.recorded(&ProjectId("p".into()));
    let ids: Vec<(Harness, &str)> = recorded.iter().map(|(h, t)| (*h, t.id.0.as_str())).collect();
    assert_eq!(ids, [(Harness::Codex, "019a"), (Harness::ClaudeCode, "claudeCode:s1"), (Harness::Codex, "019b")], "newest first");
    let (_, codex) = &recorded[0];
    assert_eq!((codex.harness, codex.settings.clone()), (Harness::Codex, Some(turn(Access::FullAccess))));
    assert_eq!((codex.title.as_deref(), codex.updated_at, &codex.project), (Some("Title of 019a"), 30, &ProjectId("p".into())));
    assert_eq!((&codex.status, codex.unread, &codex.forked_from, &codex.assigned_by), (&ThreadStatus::Idle, false, &None, &None), "only what opens it");
    let (_, claude) = &recorded[1];
    assert_eq!((claude.harness, claude.settings.clone()), (Harness::ClaudeCode, Some(chosen("plan"))));
    let (_, subagent) = &recorded[2];
    assert_eq!(subagent.subagent, Some(Subagent { parent: ThreadId("019a".into()), path: String::new(), nickname: None }), "under its parent");
    let agy = reopened.recorded(&ProjectId("q".into()));
    assert_eq!((agy[0].0, agy[0].1.settings.clone()), (Harness::Antigravity, Some(chosen("auto"))));
    assert_eq!(reopened.harness(&ThreadId("antigravity:s1".into())), Some(Harness::Antigravity));
    assert_eq!(reopened.harness(&ThreadId("019b".into())), Some(Harness::Codex));
    assert_eq!(reopened.harness(&ThreadId("unknown".into())), None);
}

#[test]
fn an_assignment_and_its_close_are_recorded_and_kept_with_nothing_said_in_them() {
    let dir = scratch("assigned");
    let store = store(&dir.0);
    let (lead, worker, other) = (ThreadId("claudeCode:lead".into()), ThreadId("019w".into()), ThreadId("antigravity:o".into()));
    store.apply(Harness::ClaudeCode, vec![Update::Thread(ThreadSummary { harness: Harness::ClaudeCode, ..thread(&lead.0, "p", 1) })]);
    store.apply(Harness::Codex, vec![Update::Thread(ThreadSummary { title: Some("Check the piles secretly".into()), assigned_by: Some(ThreadId("assigner".into())), ..thread(&worker.0, "p", 2) })]);
    store.apply(Harness::Antigravity, vec![Update::Thread(ThreadSummary { harness: Harness::Antigravity, ..thread(&other.0, "p", 3) })]);
    // An adapter tells of an assignment only where its supplier keeps one made before the index kept them: taken where none is recorded.
    let recovered = ThreadId("assigner".into());
    assert_eq!(store.assignment(&worker), (Some(recovered.clone()), false), "taken where none is recorded");
    assert_eq!(store.summary(&worker).unwrap().assigned_by, Some(recovered));
    store.assigned(&worker, &lead, None);
    store.assigned(&other, &lead, None);
    store.closed(&other);
    assert_eq!(store.summary(&worker).unwrap().assigned_by.as_ref(), Some(&lead), "told at once");
    store.apply(Harness::Codex, vec![Update::Thread(thread(&worker.0, "p", 4))]);
    assert_eq!(store.summary(&worker).unwrap().assigned_by.as_ref(), Some(&lead), "a recorded assignment is kept through the adapter's next word");
    store.apply(Harness::Antigravity, vec![Update::Thread(ThreadSummary { harness: Harness::Antigravity, ..thread(&other.0, "p", 5) })]);
    assert_eq!(store.assignment(&other), (Some(lead.clone()), true), "and its close");
    store.assigned(&ThreadId("unrouted".into()), &lead, None);
    store.closed(&ThreadId("unrouted".into()));
    let reopened = Routes::load(&dir.0).unwrap();
    assert_eq!((reopened.assignment(&worker), reopened.assignment(&other)), ((Some(lead.clone()), false), (Some(lead.clone()), true)));
    assert_eq!(reopened.assignment(&ThreadId("unrouted".into())), (None, false));
    let recorded = reopened.recorded(&ProjectId("p".into()));
    assert_eq!(recorded.iter().map(|(_, t)| t.assigned_by.clone()).collect::<Vec<_>>(), [Some(lead.clone()), Some(lead.clone()), None], "newest first");
    let text = std::fs::read_to_string(dir.0.join("routing.json")).unwrap();
    assert!(text.contains("\"assignedBy\"") && text.contains("\"closed\": true"));
}

#[test]
fn an_ended_thread_is_forgotten_and_one_that_leaves_with_its_project_is_kept() {
    let dir = scratch("ended");
    let store = store(&dir.0);
    store.apply(Harness::Codex, vec![Update::Thread(thread("a", "p", 1)), Update::Thread(thread("b", "p", 2)), Update::Thread(thread("c", "q", 3))]);
    store.apply(Harness::Codex, vec![Update::ThreadRemoved(ThreadId("a".into()))]);
    store.set_projects(vec![project("p")]);
    store.apply(Harness::Codex, vec![Update::ThreadRemoved(ThreadId("c".into())), Update::Thread(thread("d", "q", 4))]);
    store.apply(Harness::Codex, vec![Update::ThreadRemoved(ThreadId("never-told".into()))]);
    let reopened = Routes::load(&dir.0).unwrap();
    assert_eq!(reopened.harness(&ThreadId("a".into())), None, "archived in a project the engine has");
    assert_eq!(reopened.harness(&ThreadId("b".into())), Some(Harness::Codex));
    assert_eq!(reopened.harness(&ThreadId("c".into())), Some(Harness::Codex), "kept for when its project is added again");
    assert_eq!(reopened.harness(&ThreadId("d".into())), None, "told of in a project the engine no longer has");
}

#[test]
fn a_thread_whose_id_is_not_of_its_harness_is_not_recorded() {
    let dir = scratch("foreign-id");
    let store = store(&dir.0);
    store.apply(Harness::ClaudeCode, vec![Update::Thread(thread("antigravity:s", "p", 1)), Update::Thread(thread("claudeCodes", "p", 1))]);
    assert!(Routes::load(&dir.0).unwrap().recorded(&ProjectId("p".into())).is_empty());
    assert!(!dir.0.join(FILE).exists(), "nothing changed, nothing written");
}

#[test]
fn a_change_that_alters_no_route_writes_nothing() {
    let dir = scratch("unchanged");
    let store = store(&dir.0);
    store.apply(Harness::Codex, vec![Update::Thread(thread("a", "p", 1))]);
    std::fs::remove_file(dir.0.join(FILE)).unwrap();
    store.apply(Harness::Codex, vec![Update::Thread(ThreadSummary { status: ThreadStatus::Idle, unread: false, ..thread("a", "p", 1) })]);
    assert!(!dir.0.join(FILE).exists(), "status and unread are not routes");
    store.apply(Harness::Codex, vec![Update::Thread(thread("a", "p", 2))]);
    assert!(dir.0.join(FILE).exists(), "recency is");
}

/// The index on disk after `a` and `b` are recorded, and the routes it holds.
fn recorded_two(dir: &Path) -> Routes {
    let routes = Routes::load(dir).unwrap();
    routes.apply(vec![Change::Record(Harness::Codex, Box::new(thread("a", "p", 1))), Change::Record(Harness::Codex, Box::new(thread("b", "p", 2)))]);
    routes
}

fn ids_on_disk(dir: &Path) -> Vec<String> {
    Routes::load(dir).unwrap().recorded(&ProjectId("p".into())).into_iter().map(|(_, t)| t.id.0).collect()
}

/// A write stopped after each of its steps: the staged file made, partly
/// written, written whole, and in place of the index. Each time, the threads
/// recorded before it are on disk when the index is read again, and the next
/// write puts the new one there too.
#[test]
fn a_write_interrupted_at_each_step_loses_no_thread_recorded_before_it() {
    let next = Stored { threads: vec![Route::of(Harness::Codex, &thread("a", "p", 1)).unwrap(), Route::of(Harness::Codex, &thread("b", "p", 2)).unwrap(), Route::of(Harness::Codex, &thread("c", "p", 3)).unwrap()] };
    let whole = serde_json::to_vec_pretty(&next).unwrap();
    for (step, staged) in [("made", &whole[..0]), ("partly written", &whole[..whole.len() / 2]), ("written whole", &whole[..])] {
        let dir = scratch(&format!("interrupted-{}", step.replace(' ', "-")));
        recorded_two(&dir.0);
        stage(&dir.0, staged).unwrap();
        assert_eq!(ids_on_disk(&dir.0), ["b", "a"], "stopped once the staged file was {step}");
        let routes = Routes::load(&dir.0).unwrap();
        routes.apply(vec![Change::Record(Harness::Codex, Box::new(thread("c", "p", 3)))]);
        assert_eq!(ids_on_disk(&dir.0), ["c", "b", "a"], "the next write, after the staged file was {step}");
    }
    let dir = scratch("interrupted-replaced");
    recorded_two(&dir.0);
    stage(&dir.0, &whole).unwrap();
    replace(&dir.0).unwrap();
    assert_eq!(ids_on_disk(&dir.0), ["c", "b", "a"], "stopped once the staged file replaced the index");
    assert!(!dir.0.join(STAGED).exists());
}

#[test]
fn a_write_that_fails_leaves_the_index_as_it_was_and_the_next_change_writes_it() {
    let dir = scratch("failed");
    let routes = recorded_two(&dir.0);
    // A folder where the staged file goes makes the write fail, even for an administrator.
    std::fs::create_dir(dir.0.join(STAGED)).unwrap();
    routes.apply(vec![Change::Record(Harness::Codex, Box::new(thread("c", "p", 3)))]);
    assert_eq!(ids_on_disk(&dir.0), ["b", "a"]);
    assert_eq!(routes.harness(&ThreadId("c".into())), Some(Harness::Codex), "routed while the engine runs");
    std::fs::remove_dir(dir.0.join(STAGED)).unwrap();
    routes.apply(Vec::new());
    assert_eq!(ids_on_disk(&dir.0), ["c", "b", "a"], "written again by the next change, though it changes nothing");
    std::fs::remove_file(dir.0.join(FILE)).unwrap();
    routes.apply(Vec::new());
    assert!(!dir.0.join(FILE).exists(), "once written, nothing is written again for no change");
}

#[test]
fn an_index_that_cannot_be_read_is_refused_and_none_yet_is_empty() {
    let dir = scratch("unreadable");
    assert!(Routes::load(&dir.0).unwrap().recorded(&ProjectId("p".into())).is_empty());
    std::fs::create_dir_all(&dir.0).unwrap();
    std::fs::write(dir.0.join(FILE), b"{\"threads\": [").unwrap();
    assert!(Routes::load(&dir.0).err().unwrap().to_string().contains("routing.json cannot be read"));
    std::fs::remove_file(dir.0.join(FILE)).unwrap();
    std::fs::create_dir(dir.0.join(FILE)).unwrap();
    assert!(Routes::load(&dir.0).err().unwrap().to_string().contains("routing.json cannot be read"));
}

/// Two engines on one state folder: each writes only its own changes over the
/// index on disk, so neither loses the other's threads, and one's removal
/// removes only a thread it holds.
#[test]
fn engines_sharing_a_folder_keep_each_others_threads() {
    let dir = scratch("shared");
    let first = Routes::load(&dir.0).unwrap();
    let second = Routes::load(&dir.0).unwrap();
    first.apply(vec![Change::Record(Harness::Codex, Box::new(thread("lead", "p", 1)))]);
    second.apply(vec![Change::Record(Harness::Codex, Box::new(thread("second", "p", 2)))]);
    assert_eq!(ids_on_disk(&dir.0), ["second", "lead"]);
    second.apply(vec![Change::Forget(ThreadId("lead".into()))]);
    assert_eq!(ids_on_disk(&dir.0), ["second", "lead"], "the second engine never held the lead");
    first.apply(vec![Change::Record(Harness::Codex, Box::new(thread("lead", "p", 3)))]);
    first.apply(vec![Change::Forget(ThreadId("lead".into()))]);
    assert_eq!(ids_on_disk(&dir.0), ["second"]);
}

/// A write that cannot take the lock, or finds the index on disk unreadable,
/// writes nothing; [`Routes::save`] writes it once it can.
#[test]
fn a_write_without_the_lock_or_over_an_unreadable_index_writes_nothing_until_it_can() {
    let dir = scratch("locked");
    let routes = recorded_two(&dir.0);
    std::fs::remove_file(dir.0.join(LOCK)).unwrap();
    std::fs::create_dir(dir.0.join(LOCK)).unwrap();
    routes.apply(vec![Change::Record(Harness::Codex, Box::new(thread("c", "p", 3)))]);
    assert_eq!(ids_on_disk(&dir.0), ["b", "a"]);
    std::fs::remove_dir(dir.0.join(LOCK)).unwrap();
    let whole = std::fs::read(dir.0.join(FILE)).unwrap();
    std::fs::write(dir.0.join(FILE), b"{").unwrap();
    routes.save();
    assert_eq!(std::fs::read(dir.0.join(FILE)).unwrap(), b"{", "an index it cannot read is not overwritten");
    std::fs::write(dir.0.join(FILE), whole).unwrap();
    routes.save();
    assert_eq!(ids_on_disk(&dir.0), ["c", "b", "a"]);
}

#[test]
fn threads_of_the_same_second_come_later_id_first() {
    let dir = scratch("same-second");
    let routes = Routes::load(&dir.0).unwrap();
    routes.apply(["019a-1", "019a-3", "019a-2"].into_iter().map(|id| Change::Record(Harness::Codex, Box::new(thread(id, "p", 5)))).collect());
    routes.apply(vec![Change::Record(Harness::Codex, Box::new(thread("019a-0", "p", 6)))]);
    let ids: Vec<String> = routes.recorded(&ProjectId("p".into())).into_iter().map(|(_, t)| t.id.0).collect();
    assert_eq!(ids, ["019a-0", "019a-3", "019a-2", "019a-1"]);
}

#[test]
fn settings_in_either_recorded_form_are_kept_and_those_that_cannot_be_read_are_not() {
    let dir = scratch("recorded-settings");
    std::fs::create_dir_all(&dir.0).unwrap();
    // As an engine before the harness-neutral API wrote them (bd5095b), then as one now does, then unreadable.
    let index = r#"{"threads":[
        {"harness":"codex","project":"p","native":"a","settings":{"turn":{"model":"m","effort":"high","access":"readOnly"}},"updatedAt":5},
        {"harness":"codex","project":"p","native":"b","settings":{"turn":{"model":"m","effort":null,"access":"fullAccess"}},"updatedAt":4},
        {"harness":"claudeCode","project":"p","native":"c","settings":{"harness":{"values":{"permissionMode":"plan"}}},"updatedAt":3},
        {"harness":"codex","project":"p","native":"d","settings":{"access":"ask","values":{"model":"m"}},"updatedAt":2},
        {"harness":"codex","project":"p","native":"e","settings":7,"updatedAt":1}
    ]}"#;
    std::fs::write(dir.0.join(FILE), index).unwrap();
    let recorded = Routes::load(&dir.0).unwrap().recorded(&ProjectId("p".into()));
    let read: Vec<(&str, Option<TurnSettings>)> = recorded.iter().map(|(_, t)| (t.id.0.as_str(), t.settings.clone())).collect();
    let settings = |access, values: &[(&str, &str)]| Some(TurnSettings { access, values: values.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect() });
    assert_eq!(read, [
        ("a", settings(Access::ReadOnly, &[("model", "m"), ("effort", "high")])),
        ("b", settings(Access::FullAccess, &[("model", "m")])),
        ("claudeCode:c", settings(Access::Unknown, &[("permissionMode", "plan")])),
        ("d", settings(Access::Ask, &[("model", "m")])),
        ("e", None),
    ]);
}

#[test]
fn a_recovered_assignment_is_held_in_memory_alone_until_its_close_is_read() {
    let dir = scratch("recovered");
    let routes = Routes::load(&dir.0).unwrap();
    let id = |s: &str| ThreadId(s.into());
    routes.apply(vec![Change::Record(Harness::Codex, Box::new(thread("w", "p", 1))), Change::Record(Harness::Codex, Box::new(thread("v", "p", 1)))]);
    routes.apply(vec![Change::Recovered(id("w"), id("a")), Change::Recovered(id("v"), id("a"))]);
    assert_eq!((routes.assignment(&id("w")), routes.unconfirmed(&id("w"))), ((Some(id("a")), false), true));
    let index = std::fs::read_to_string(dir.0.join(FILE)).unwrap();
    assert!(!index.contains("assignedBy") && !index.contains("closed"), "{index}");
    // Forgotten, it is no one's; assigned by the engine itself, that assignment stands alone.
    routes.apply(vec![Change::Forget(id("w")), Change::Assigned(id("v"), id("b"), None)]);
    assert_eq!((routes.assignment(&id("w")), routes.unconfirmed(&id("w"))), ((None, false), false));
    assert_eq!((routes.assignment(&id("v")), routes.unconfirmed(&id("v"))), ((Some(id("b")), false), false));
}

/// Where a thread was forked is kept beside its route, through any summary
/// its adapter tells again, until it is cleared, and nothing said in it is.
#[test]
fn where_a_thread_was_forked_is_kept_until_its_supplier_makes_it() {
    let dir = scratch("forked");
    let store = store(&dir.0);
    let fork = ThreadSummary { harness: Harness::ClaudeCode, id: ThreadId("claudeCode:f".into()), forked_from: Some(ThreadId("claudeCode:s".into())), ..thread("f", "p", 3) };
    let point = ForkPoint { from: ThreadId("claudeCode:s".into()), at: "m1".into() };
    store.apply(Harness::ClaudeCode, vec![Update::Thread(fork.clone()), Update::Fork(fork.id.clone(), Some(point.clone()))]);
    store.apply(Harness::ClaudeCode, vec![Update::Thread(ThreadSummary { updated_at: 4, ..fork.clone() })]);
    store.apply(Harness::ClaudeCode, vec![Update::Fork(ThreadId("claudeCode:unknown".into()), Some(point.clone()))]);
    let again = Routes::load(&dir.0).unwrap();
    assert_eq!(again.forks(&ProjectId("p".into())), [(Harness::ClaudeCode, fork.id.clone(), point.clone())]);
    assert!(again.forks(&ProjectId("q".into())).is_empty());
    let recorded = again.recorded(&ProjectId("p".into()));
    assert_eq!(recorded[0].1.forked_from.as_ref(), Some(&point.from), "a fork read again says what it was forked from");
    let index: serde_json::Value = serde_json::from_slice(&std::fs::read(dir.0.join(FILE)).unwrap()).unwrap();
    assert_eq!(index["threads"][0]["fork"], serde_json::json!({"from": "claudeCode:s", "at": "m1"}), "the thread and a message's id, nothing said");
    store.apply(Harness::ClaudeCode, vec![Update::Fork(fork.id.clone(), None)]);
    let again = Routes::load(&dir.0).unwrap();
    assert!(again.forks(&ProjectId("p".into())).is_empty(), "cleared once its supplier made it");
    assert_eq!(again.recorded(&ProjectId("p".into()))[0].1.forked_from, None);
}

#[test]
fn a_closed_assignment_assigned_again_is_open_and_the_new_assigners() {
    let dir = scratch("reassigned");
    let routes = Routes::load(&dir.0).unwrap();
    let id = |s: &str| ThreadId(s.into());
    routes.apply(vec![Change::Record(Harness::Codex, Box::new(thread("w", "p", 1))), Change::Assigned(id("w"), id("a"), None), Change::Closed(id("w"))]);
    assert_eq!(routes.assignment(&id("w")), (Some(id("a")), true));
    routes.apply(vec![Change::Assigned(id("w"), id("b"), None)]);
    assert_eq!(routes.assignment(&id("w")), (Some(id("b")), false));
}
