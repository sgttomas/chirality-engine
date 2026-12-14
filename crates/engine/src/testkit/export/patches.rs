//! The same proposed patch can end in several ways. A scripted supplier reports
//! its outcome independently of whether a file is present in the workspace.

use std::path::Path;
use std::time::Duration;

use serde_json::{Value, json};
use tokio::sync::broadcast::Receiver;

use crate::testkit::{
    fake::{self, FakeCodex, Wire},
    harness,
    lazy_codex::Root,
};
use crate::{Access, Answer, Engine, Event, Item, ItemBody, Numbered, Reach, Request, ThreadId, WorkStatus};

const THREAD: &str = "quote";
const TURN: &str = "review";

fn patch(id: &str, status: Option<&str>, path: &Path) -> Value {
    let change = json!({"kind":{"type":"add"},"path":path,"diff":"@@ -0,0 +1 @@\n+estimate\n"});
    let mut item = json!({"type":"fileChange","id":id,"changes":[change]});
    if let Some(status) = status {
        item["status"] = json!(status);
    }
    item
}

async fn until<T>(events: &mut Receiver<Numbered>, select: impl Fn(Event) -> Option<T>) -> T {
    tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            if let Some(value) = select(events.recv().await.unwrap().event) {
                return value;
            }
        }
    })
    .await
    .expect("scripted event")
}

async fn observe(wire: &Wire, events: &mut Receiver<Numbered>, method: &str, data: &Value) -> Item {
    wire.send(json!({"method":method,"params":{"threadId":THREAD,"turnId":TURN,"item":data}}));
    let item = until(events, |e| match e {
        Event::Item { thread, turn, item } if thread.0 == THREAD && turn.0 == TURN => Some(item),
        _ => None,
    })
    .await;
    assert_eq!(data["id"], item.id.0);
    assert_eq!(item.done, method == "item/completed");
    item
}

async fn answer(engine: &Engine, wire: &mut Wire, events: &mut Receiver<Numbered>, item: &Item, allow: bool) {
    let id = item.id.0.as_str();
    wire.send(json!({"id":id,"method":"item/fileChange/requestApproval","params":{"threadId":THREAD,"turnId":TURN,"itemId":id}}));
    let request = until(events, |e| match e {
        Event::Pending { request } => Some(request),
        _ => None,
    })
    .await;
    let ItemBody::FileChange { files, .. } = &item.body else { panic!("missing patch") };
    assert!(matches!(request.request, Request::FileChange { files: ref offered, .. } if offered == files));
    let response = if allow { Answer::Allow } else { Answer::Decline };
    let (answered, reply) = tokio::join!(engine.answer(&request.id, response), wire.next());
    answered.unwrap();
    assert_eq!(reply["id"], id);
    assert_eq!(reply["result"]["decision"], if allow { "accept" } else { "decline" });
}

fn check(item: &Item, status: Option<WorkStatus>, path: &Path) {
    let ItemBody::FileChange { files, status: reported } = &item.body else { panic!("missing patch") };
    assert_eq!(*reported, status);
    assert_eq!(files.len(), 1);
    assert_eq!(files[0].path, path);
    assert!(files[0].diff.contains("+estimate"));
}

async fn history(engine: &Engine, wire: &mut Wire, thread: &Value, turn: &Value) -> Vec<Item> {
    let id = ThreadId(THREAD.into());
    let (read, ()) = tokio::join!(engine.read_thread(&id), async {
        wire.answer("thread/read", json!({"thread":thread})).await;
        wire.answer("thread/turns/list", json!({"data":[turn],"nextCursor":null})).await;
    });
    let view = read.unwrap();
    assert_eq!(view.turns.len(), 1);
    view.turns.into_iter().next().unwrap().items
}

#[tokio::test]
async fn interface_data_file_change_outcomes() {
    let root = Root::new("patch-outcomes");
    let project = root.0.join("project");
    let path = project.join("quote.txt");
    let thread = fake::thread(THREAD, project.to_str().unwrap(), "Estimate");
    let config = || root.config(harness::harnesses(&root.0, None, None, None));
    let (connector, mut wires) = FakeCodex::new();
    let engine = Engine::start_with(config(), connector, None).await.unwrap();
    let mut wire = wires.recv().await.unwrap();
    fake::add_listing(&engine, &mut wire, &project, vec![thread.clone()]).await;
    let mut events = engine.subscribe();
    let target = ThreadId(THREAD.into());
    let sending = engine.send(&target, harness::text("Propose an estimate"), harness::settings(Access::ReadOnly));
    let (sent, ()) = tokio::join!(sending, async {
        wire.answer("thread/resume", json!({"thread":thread})).await;
        let frame = wire.next().await;
        assert_eq!(frame["method"], "turn/start");
        assert_eq!(frame["params"]["sandboxPolicy"]["type"], "readOnly");
        wire.send(json!({"id":frame["id"],"result":{"turn":fake::turn(TURN,"inProgress",json!([]))}}));
    });
    sent.unwrap();
    wire.send(json!({"method":"turn/started","params":{"threadId":THREAD,"turn":fake::turn(TURN,"inProgress",json!([]))}}));
    let mut raw = vec![];
    let mut observed = vec![];
    for (id, supplied, expected) in [
        ("declined", Some("declined"), Some(WorkStatus::Declined)),
        ("allowed", Some("completed"), Some(WorkStatus::Completed)),
        ("failed", Some("failed"), Some(WorkStatus::Failed)),
        ("missing", None, None),
        ("unrecognized", Some("other"), None),
    ] {
        let draft = patch(id, Some("inProgress"), &path);
        let started = observe(&wire, &mut events, "item/started", &draft).await;
        check(&started, Some(WorkStatus::Running), &path);
        answer(&engine, &mut wire, &mut events, &started, id != "declined").await;
        let returned = patch(id, supplied, &path);
        let ended = observe(&wire, &mut events, "item/completed", &returned).await;
        check(&ended, expected, &path);
        assert!(!path.try_exists().unwrap());
        raw.push(returned);
        observed.push(ended);
    }
    let turn = fake::turn(TURN, "completed", json!(raw));
    wire.send(json!({"method":"turn/completed","params":{"threadId":THREAD,"turn":turn}}));
    until(&mut events, |e| matches!(e, Event::TurnEnded { .. }).then_some(())).await;
    assert_eq!(history(&engine, &mut wire, &thread, &turn).await, observed);
    engine.shutdown().await;
    drop(engine);

    let (connector, mut wires) = FakeCodex::new();
    let reopened = Engine::made_with(config(), connector, None).unwrap();
    let (connected, mut wire) = tokio::join!(reopened.connect(), async {
        let mut wire = wires.recv().await.unwrap();
        wire.answer("thread/list", json!({"data":[thread],"nextCursor":null})).await;
        wire
    });
    connected.unwrap();
    let mut items = history(&reopened, &mut wire, &thread, &turn).await;
    assert_eq!(items, observed);
    assert!(!path.try_exists().unwrap());
    reopened.shutdown().await;

    let file = super::out_dir().parent().unwrap().join("overlap-data/patches/items.json");
    for item in &mut items {
        let ItemBody::FileChange { files, .. } = &mut item.body else { panic!("missing patch") };
        files[0].path = "/work/run/project/quote.txt".into();
    }
    let data = serde_json::to_string_pretty(&items).unwrap() + "\n";
    if std::env::var_os("CHIRALITY_EXPORT").is_some() {
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, data).unwrap();
    } else {
        super::same_as_committed(&file, &data);
    }
}
