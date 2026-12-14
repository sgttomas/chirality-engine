//! Reopening the owner's comparison requires neither the original conversation
//! nor a guess at the instructions that were once at a particular path.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, atomic::Ordering};
use std::time::Duration;

use serde_json::json;
use sha2::{Digest, Sha256};
use tokio::sync::broadcast::Receiver;

use super::{ceiling::Given, fake, frames, native_plane};
use crate::{
    Access, Attachment, Engine, EngineError, Event, Harness, HarnessAction, InstallState, ItemBody, Message, Numbered, ProjectId, Reach,
    ThreadId, TurnSettings, TurnState, WorkflowId,
};

type Prices = [i32; 3];

const BASE: Prices = [12, 25, 31];
const EDIT: Prices = [16, 25, 24];
const CHANGE: Prices = [4, 0, -7];
const A: &str = "Inspect the saved estimates.";
const B: &str = "Subtract the base prices from the revised prices for every part.";
const C: &str = "Total the changes in the attached comparison.";
const SESSION: &str = "estimate-origin-session";
const QUESTION: &str = "Compare base.json with revised.json. Save the differences separately.";
#[derive(Clone, Copy, PartialEq, Debug)]
struct Caller {
    account: &'static str,
    grant: &'static str,
}

const AUTHOR: Caller = Caller { account: "origin-account-marker", grant: "origin-grant-marker" };
const READER: Caller = Caller { account: "recipient-account", grant: "recipient-grant" };

fn workflow(step: &str) -> String {
    format!("---\nname: comparison\ndescription: Compare estimates.\n---\n{step}\n")
}

fn write(path: &Path, prices: Prices) {
    fs::write(path, serde_json::to_vec(&prices).unwrap()).unwrap();
}

fn digest(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

#[derive(Debug, PartialEq)]
struct Source {
    used: Option<Vec<u8>>,
    now: Option<Vec<u8>>,
}

#[derive(Debug, PartialEq)]
enum Refusal {
    NoGrant,
    Missing,
    Replacement,
    Unsupported,
}

struct Owner {
    inputs: [PathBuf; 2],
    comparison: PathBuf,
    evidence: Option<[Vec<u8>; 2]>,
    compared_by: Option<Caller>,
    recipient_allowed: bool,
    resolutions: Vec<Option<String>>,
}

impl Owner {
    fn saved(folder: &Path, first: Prices, second: Prices) -> Self {
        let inputs = [folder.join("base.json"), folder.join("revised.json")];
        write(&inputs[0], first);
        write(&inputs[1], second);
        Self {
            inputs,
            comparison: folder.join("changes.json"),
            evidence: None,
            compared_by: None,
            recipient_allowed: false,
            resolutions: vec![],
        }
    }

    fn compare(&mut self, caller: Caller) -> Result<String, Refusal> {
        if caller != AUTHOR {
            return Err(Refusal::NoGrant);
        }
        let read = self.inputs.each_ref().map(|path| fs::read(path).unwrap());
        let [base, revision] = read.each_ref().map(|bytes| serde_json::from_slice::<Prices>(bytes).unwrap());
        let changes = std::array::from_fn(|i| revision[i] - base[i]);
        write(&self.comparison, changes);
        self.evidence = Some(read);
        self.compared_by = Some(caller);
        Ok(digest(&fs::read(&self.comparison).unwrap()))
    }

    fn inspect(&self) -> [Source; 2] {
        std::array::from_fn(|i| Source { used: self.evidence.as_ref().map(|data| data[i].clone()), now: fs::read(&self.inputs[i]).ok() })
    }

    fn resolve(&mut self, caller: Caller, reference: &str) -> Result<PathBuf, Refusal> {
        if !self.recipient_allowed || caller != READER {
            return Err(Refusal::NoGrant);
        }
        let found = fs::read(&self.comparison).ok().map(|bytes| digest(&bytes));
        self.resolutions.push(found.clone());
        if found.ok_or(Refusal::Missing)? != reference {
            return Err(Refusal::Replacement);
        }
        Ok(self.comparison.clone())
    }
}

fn originals(owner: &Owner, first: Prices, second: Prices) {
    let expected = [first, second].map(|cells| serde_json::to_vec(&cells).unwrap());
    assert_eq!(owner.evidence.as_ref(), Some(&expected));
    assert_eq!(owner.inputs.each_ref().map(|p| fs::read(p).unwrap()), expected);
    assert!(!owner.inputs.contains(&owner.comparison));
}

fn reopen(owner: &mut Owner, key: &str) -> Prices {
    let path = owner.resolve(READER, key).unwrap();
    serde_json::from_slice(&fs::read(path).unwrap()).unwrap()
}

#[test]
fn a_separate_result_depends_on_each_saved_input_in_order() {
    let root = super::lazy_codex::Root::new("saved-estimates");
    for (first, second, difference) in [(BASE, EDIT, CHANGE), ([15, 25, 30], EDIT, [1, 0, -6]), (BASE, [16, 18, 24], [4, -7, -7])] {
        let mut owner = Owner::saved(&root.0, first, second);
        let reference = owner.compare(AUTHOR).unwrap();
        owner.recipient_allowed = true;
        assert_eq!(reopen(&mut owner, &reference), difference);
        originals(&owner, first, second);
    }
}

#[test]
fn a_readable_replacement_does_not_reconstruct_an_unrecorded_basis() {
    let root = super::lazy_codex::Root::new("saved-sources");
    let mut owner = Owner::saved(&root.0, BASE, EDIT);
    let reference = owner.compare(AUTHOR).unwrap();
    owner.recipient_allowed = true;
    let [base, revision] = [BASE, EDIT].map(|p| Some(serde_json::to_vec(&p).unwrap()));
    let replacement = [3, 7, 11];
    let replaced = Some(serde_json::to_vec(&replacement).unwrap());
    write(&owner.inputs[0], replacement);
    fs::remove_file(&owner.inputs[1]).unwrap();
    assert_eq!(owner.inspect(), [Source { used: base.clone(), now: replaced.clone() }, Source { used: revision.clone(), now: None },]);
    assert_eq!(reopen(&mut owner, &reference), CHANGE);
    write(&owner.inputs[1], replacement);
    assert_eq!(owner.inspect()[1], Source { used: revision, now: replaced.clone() });
    write(&owner.inputs[0], BASE);
    owner.evidence = None;
    assert_eq!(owner.inspect(), [Source { used: None, now: base }, Source { used: None, now: replaced }]);
    assert_eq!(reopen(&mut owner, &reference), CHANGE);
}

async fn select(engine: &Engine, project: &ProjectId, step: &str) -> WorkflowId {
    let list = engine.workflows(project).await.unwrap();
    let [choice] = list.as_slice() else { panic!("the one project workflow") };
    let document = engine.read_workflow(project, &choice.id).await.unwrap();
    assert_eq!(document.workflow, *choice);
    assert_eq!(document.body, workflow(step));
    choice.id.clone()
}

fn message(text: &str, id: &WorkflowId) -> Message {
    Message { text: text.into(), workflow: Some(id.clone()), attachments: vec![], threads: vec![] }
}

fn attachment(reference: &str, path: PathBuf, selected: &WorkflowId) -> Message {
    let mut next = message(&format!("Total comparison {reference}"), selected);
    next.attachments.push(Attachment::File { path });
    next
}

fn no_delivery(events: &mut Receiver<Numbered>) {
    loop {
        match events.try_recv() {
            Ok(n) => assert!(!matches!(n.event, Event::TurnStarted { .. } | Event::Queued { .. } | Event::Item { .. })),
            Err(tokio::sync::broadcast::error::TryRecvError::Empty) => return,
            Err(error) => panic!("lost evidence of delivery: {error}"),
        }
    }
}

async fn ended(events: &mut Receiver<Numbered>, id: &ThreadId) -> Vec<String> {
    tokio::time::timeout(Duration::from_secs(10), async {
        let mut answers = vec![];
        loop {
            match events.recv().await.unwrap().event {
                Event::Item { thread, item, .. } if item.done && thread == *id => {
                    if let ItemBody::AgentMessage { text, .. } = item.body {
                        answers.push(text);
                    }
                }
                Event::TurnEnded { thread, state, .. } => {
                    assert_eq!(thread, *id);
                    assert_eq!(state, TurnState::Completed);
                    return answers;
                }
                _ => {}
            }
        }
    })
    .await
    .expect("turn ends")
}

// The fresh thread receives a file only after the owner resolves the current
// reference. A supporting host can inspect the offer before handing off.
async fn handoff(
    engine: &Engine,
    project: &ProjectId,
    harness: Harness,
    caller: Caller,
    owner: &mut Owner,
    reference: &str,
    selected: &WorkflowId,
) -> Result<ThreadId, Refusal> {
    let path = owner.resolve(caller, reference)?;
    let state = engine.snapshot().harnesses.into_iter().find(|s| s.harness == harness).unwrap();
    if !state.capabilities.offers(HarnessAction::Attach) {
        return Err(Refusal::Unsupported);
    }
    let settings = TurnSettings { access: Access::Ask, values: [("model".into(), "m".into())].into() };
    let request = attachment(reference, path, selected);
    assert!(independent(&serde_json::to_string(&request).unwrap()));
    Ok(engine.start_thread(project, harness, request, settings).await.unwrap())
}

async fn native(engine: &Engine, h: Harness) -> (Arc<Given>, frames::StandIn) {
    let (end, supplier) = frames::stand_in();
    let given = Arc::new(Given::default());
    given.frames.lock().unwrap().push_back(end);
    engine.checked().await;
    assert!(engine.inner().harnesses.suppliers.set(given.clone()).is_ok());
    engine.inner().installs.publish(
        h,
        InstallState::Ready {
            version: chirality_engine_install::versions(h).tested.into(),
            path: "/scripted/estimates".into(),
            update_available: None,
            rollback_version: None,
        },
    );
    (given, supplier)
}

async fn origin(wire: &mut frames::StandIn, owner: &mut Owner, path: &Path) {
    let hello = wire.next().await.unwrap();
    assert_eq!(hello["method"], "initialize");
    wire.say(&json!({"jsonrpc":"2.0","id":hello["id"],"result":{"protocolVersion":1}}));
    let new = wire.next().await.unwrap();
    assert_eq!(new["method"], "session/new");
    let mut plane = native_plane::Plane::default();
    plane.sent(&new);
    let opened = json!({"jsonrpc":"2.0","id":new["id"],"result":{"sessionId":SESSION,"configOptions":[]}});
    wire.say(&opened);
    plane.after(&opened, &[]).await.unwrap();

    let request = wire.next().await.unwrap();
    assert_eq!(request["method"], "session/prompt");
    assert_eq!(request["params"]["sessionId"], SESSION);
    let prompt = request["params"]["prompt"][0]["text"].as_str().unwrap();
    let (question, instructions) = prompt.split_once("\n\n<workflow>\n").unwrap();
    assert_eq!(question, QUESTION);
    assert!(instructions.contains(&format!("<path>{}</path>", path.display())));
    assert!(instructions.contains(&workflow(B)));
    assert!(!instructions.contains(A) && !instructions.contains(C));

    let reference = owner.compare(AUTHOR).unwrap();
    wire.say(&json!({"jsonrpc":"2.0","method":"session/update","params":{"sessionId":SESSION,
        "update":{"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":reference}}}}));
    wire.say(&json!({"jsonrpc":"2.0","id":request["id"],"result":{"stopReason":"end_turn"}}));
}

async fn recorded(engine: &Engine, source: &ThreadId, id: &WorkflowId) {
    let history = engine.read_thread(source).await.unwrap();
    let public = serde_json::to_string(&history).unwrap();
    for instructions in [A, B, C] {
        assert!(!public.contains(instructions), "a history path cannot establish earlier instructions");
    }
    let choices: Vec<_> = history
        .turns
        .iter()
        .flat_map(|t| &t.items)
        .filter_map(|i| match &i.body {
            ItemBody::UserMessage { text, workflow, .. } => Some((text.as_str(), workflow.as_ref())),
            _ => None,
        })
        .collect();
    assert_eq!(choices, [(QUESTION, Some(id))]);
}

fn independent(text: &str) -> bool {
    [QUESTION, SESSION, AUTHOR.account, AUTHOR.grant, A, B].iter().all(|mark| !text.contains(mark))
}

async fn recipient(wire: &mut fake::Wire, folder: &Path, reference: &str) -> Prices {
    let start = wire.next().await;
    assert_eq!(start["method"], "thread/start");
    assert!(independent(&start.to_string()));
    let id = "recipient";
    wire.send(json!({"id":start["id"],"result":{"thread":fake::thread(id, folder.to_str().unwrap(), "New estimate")}}));
    let ask = wire.next().await;
    assert_eq!(ask["method"], "turn/start");
    assert_eq!(ask["params"]["threadId"], id);
    assert!(independent(&ask.to_string()));
    let inputs = ask["params"]["input"].as_array().unwrap();
    assert_eq!(inputs.len(), 3);
    assert_eq!(inputs[0]["text"], format!("Total comparison {reference}"));
    let path = inputs[1]["text"].as_str().unwrap().strip_prefix("Attached file: ").unwrap();
    assert!(inputs[2]["text"].as_str().unwrap().contains(&workflow(C)));
    assert_eq!(Path::new(path), folder.join("changes.json"));
    let bytes = fs::read(path).unwrap();
    assert_eq!(digest(&bytes), reference);
    let changes: Prices = serde_json::from_slice(&bytes).unwrap();
    let total = changes.iter().sum::<i32>().to_string();
    let turn = fake::turn("summary", "inProgress", json!([]));
    wire.send(json!({"id": ask["id"], "result":{"turn":turn}}));
    wire.send(json!({"method":"turn/started","params":{"threadId":id,"turn":turn}}));
    wire.send(json!({"method":"item/completed","params":{"threadId":id,"turnId":"summary",
        "item":{"type":"agentMessage","id":"total","text":total}}}));
    wire.send(json!({"method":"turn/completed","params":{"threadId":id,"turn":fake::turn("summary","completed",json!([]))}}));
    changes
}

#[tokio::test]
async fn the_path_survives_while_use_requires_the_right_artifact_a_fresh_grant_and_a_capable_recipient() {
    exchange(false).await;
}

#[tokio::test]
async fn a_different_harness_can_reopen_the_result_after_one_input_changes_and_another_disappears() {
    exchange(true).await;
}

async fn exchange(change_sources: bool) {
    let (engine, _, mut codex, _, folder) = fake::start_engine("workflow-source", None).await;
    let project = fake::add_listing(&engine, &mut codex, &folder, vec![]).await.id;
    let folder_workflow = folder.join(".chirality/workflows/comparison");
    fs::create_dir_all(&folder_workflow).unwrap();
    let path = folder_workflow.join("WORKFLOW.md");
    fs::write(&path, workflow(A)).unwrap();
    let id = select(&engine, &project, A).await;
    assert_eq!(Path::new(&id.0), path);
    let (edited, delta, replacement, total) =
        if change_sources { ([15, 20, 43], [3, -5, 12], [1, 9, 0], "10") } else { (EDIT, CHANGE, [3, 0, -6], "-3") };
    let mut owner = Owner::saved(&folder, BASE, edited);
    for denied in [READER, Caller { account: READER.account, ..AUTHOR }, Caller { grant: READER.grant, ..AUTHOR }] {
        assert_eq!(owner.compare(denied), Err(Refusal::NoGrant));
        assert_eq!(owner.compared_by, None);
        assert!(owner.evidence.is_none() && !owner.comparison.exists());
    }
    let (_, mut supplier) = native(&engine, Harness::Antigravity).await;
    let mut events = engine.subscribe();
    fs::write(&path, workflow(B)).unwrap();
    let settings = TurnSettings { access: Access::Ask, values: Default::default() };
    let opening = engine.start_thread(&project, Harness::Antigravity, message(QUESTION, &id), settings);
    let (thread, ()) = tokio::join!(opening, origin(&mut supplier, &mut owner, &path));
    let thread = thread.unwrap();
    assert_eq!(thread.0, format!("antigravity:{SESSION}"));
    let [reference]: [String; 1] = ended(&mut events, &thread).await.try_into().expect("one public answer");
    assert_eq!(reference, digest(&fs::read(&owner.comparison).unwrap()));
    originals(&owner, BASE, edited);
    let author = owner.compared_by.expect("the owner observed the comparison caller");
    assert_eq!(author.account, "origin-account-marker");
    assert_eq!(author.grant, "origin-grant-marker");
    assert!(independent(&reference));
    assert!(independent(&fs::read_to_string(&owner.comparison).unwrap()));
    for marker in [QUESTION, &thread.0, author.account, author.grant] {
        let mut contaminated = attachment(&reference, owner.comparison.clone(), &id);
        contaminated.text.push_str(marker);
        assert!(!independent(&serde_json::to_string(&contaminated).unwrap()));
    }
    fs::remove_file(&path).unwrap();
    assert!(matches!(engine.read_workflow(&project, &id).await, Err(EngineError::NotFound { .. })));
    recorded(&engine, &thread, &id).await;
    fs::write(&path, workflow(C)).unwrap();
    assert_eq!(engine.read_workflow(&project, &id).await.unwrap().body, workflow(C));
    recorded(&engine, &thread, &id).await;
    engine.shutdown().await;
    drop(engine);

    let revised = [99, 1, 3];
    if change_sources {
        write(&owner.inputs[0], revised);
        fs::remove_file(&owner.inputs[1]).unwrap();
    }
    let expected = [
        Source {
            used: Some(serde_json::to_vec(&BASE).unwrap()),
            now: Some(serde_json::to_vec(if change_sources { &revised } else { &BASE }).unwrap()),
        },
        Source { used: Some(serde_json::to_vec(&edited).unwrap()), now: (!change_sources).then(|| serde_json::to_vec(&edited).unwrap()) },
    ];
    assert_eq!(owner.inspect(), expected);

    let (fresh, _, mut wire, _, scratch) = fake::start_engine("workflow-receiver", None).await;
    let dest = fake::add_listing(&fresh, &mut wire, &folder, vec![]).await.id;
    let (other, unused) = native(&fresh, Harness::ClaudeCode).await;
    let selected = select(&fresh, &dest, C).await;
    assert_eq!(selected, id);
    let mut next = fresh.subscribe();
    let mut denied = async |owner: &mut Owner, harness: Harness, caller: Caller, reason| {
        assert!(fresh.snapshot().threads.is_empty());
        let result = tokio::select! {
            result = handoff(&fresh, &dest, harness, caller, owner, &reference, &selected) => result,
            frame = wire.next() => panic!("denied handoff dispatched {}", frame["method"]),
        };
        assert_eq!(result, Err(reason));
        assert!(fresh.snapshot().threads.is_empty());
    };
    denied(&mut owner, Harness::Codex, READER, Refusal::NoGrant).await;
    owner.recipient_allowed = true;
    for old in [author, Caller { account: author.account, ..READER }, Caller { grant: author.grant, ..READER }] {
        denied(&mut owner, Harness::Codex, old, Refusal::NoGrant).await;
    }
    let result = fs::read(&owner.comparison).unwrap();
    fs::remove_file(&owner.comparison).unwrap();
    denied(&mut owner, Harness::Codex, READER, Refusal::Missing).await;
    assert_ne!(replacement, delta);
    assert_eq!(replacement.iter().sum::<i32>(), delta.iter().sum::<i32>());
    write(&owner.comparison, replacement);
    denied(&mut owner, Harness::Codex, READER, Refusal::Replacement).await;
    fs::write(&owner.comparison, &result).unwrap();
    denied(&mut owner, Harness::ClaudeCode, READER, Refusal::Unsupported).await;
    let unsupported = attachment(&reference, owner.comparison.clone(), &selected);
    assert!(matches!(
        fresh.start_thread(&dest, Harness::ClaudeCode, unsupported, TurnSettings { access: Access::Ask, values: Default::default() }).await,
        Err(EngineError::Unsupported { harness: Harness::ClaudeCode, action: HarnessAction::Attach, .. })
    ));
    assert_eq!(other.started.load(Ordering::SeqCst), 0);
    assert!(unused.sent.is_empty());
    wire.quiet().await;
    no_delivery(&mut next);
    assert!(fresh.snapshot().threads.is_empty());
    assert_eq!(owner.resolutions, [None, Some(digest(&serde_json::to_vec(&replacement).unwrap())), Some(reference.clone())]);

    let sending = handoff(&fresh, &dest, Harness::Codex, READER, &mut owner, &reference, &selected);
    let (opened, used) = tokio::join!(sending, recipient(&mut wire, &folder, &reference));
    let opened = opened.unwrap();
    assert_ne!(opened, thread);
    assert_eq!(used, delta);
    let recipients = fresh.snapshot().threads;
    assert_eq!(recipients.len(), 1);
    assert_eq!((&recipients[0].id, recipients[0].harness), (&opened, Harness::Codex));
    assert_eq!(ended(&mut next, &opened).await, [total]);
    assert!(independent(&serde_json::to_string(&fresh.snapshot()).unwrap()));
    assert_eq!(owner.resolutions.len(), 4);
    assert_eq!(owner.resolutions.last(), Some(&Some(reference.clone())));
    assert_eq!(reopen(&mut owner, &reference), delta);
    assert_eq!(owner.inspect(), expected);
    let counts = (owner.resolutions.len(), fresh.snapshot().threads.len());
    owner.recipient_allowed = false;
    let refused = tokio::select! {
        result = handoff(&fresh, &dest, Harness::Codex, READER, &mut owner, &reference, &selected) => result,
        frame = wire.next() => panic!("revoked handoff dispatched {}", frame["method"]),
    };
    assert_eq!(refused, Err(Refusal::NoGrant));
    wire.quiet().await;
    no_delivery(&mut next);
    assert_eq!((owner.resolutions.len(), fresh.snapshot().threads.len()), counts);
    assert_eq!(fs::read(&owner.comparison).unwrap(), result);
    fresh.shutdown().await;
    for root in [&folder, &scratch] {
        fs::remove_dir_all(root.parent().unwrap()).unwrap();
    }
}
