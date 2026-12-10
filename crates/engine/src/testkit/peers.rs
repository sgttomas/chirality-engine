//! Threads as peers, recorded: a message mentions threads, which its history
//! names again, and a new thread's title leaves them out.

use std::sync::Arc;

use super::harness::{Ctx, settings, text};
use super::stub::{Reply, message, says};
use crate::api::*;

fn summary(ctx: &Ctx, thread: &ThreadId) -> ThreadSummary {
    ctx.engine.snapshot().threads.into_iter().find(|t| &t.id == thread).expect("the thread is in the snapshot")
}

fn bodies(turn: &Turn) -> Vec<ItemBody> {
    turn.items.iter().map(|i| i.body.clone()).collect()
}

async fn named(ctx: &mut Ctx, project: &ProjectId, key: &str, title: &str) -> ThreadId {
    ctx.script(key, says(key, "Ready."));
    let thread = ctx.engine.start_thread(project, Harness::Codex, text(&format!("STUB[{key}] Start.")), settings(Access::Ask)).await.unwrap();
    assert_eq!(ctx.turn_ended(&thread).await.1, TurnState::Completed);
    ctx.engine.rename(&thread, title.into()).await.unwrap();
    thread
}

/// A message mentioning threads, in this project and another (of three): the agent gets a reference to each, its
/// history names them again, and a new thread's title leaves them out.
pub async fn thread_refs(ctx: &mut Ctx) {
    let here = ctx.engine.add_project(ctx.run.project()).await.unwrap();
    let other_path = ctx.run.root.join("other");
    std::fs::create_dir_all(&other_path).unwrap();
    let other = ctx.engine.add_project(other_path).await.unwrap();
    let piles = named(ctx, &here.id, "piles", "Pile plan").await;
    let steel = named(ctx, &other.id, "steel", "Steel estimate").await;
    // More threads, and a third project, for the interface's list of them.
    named(ctx, &here.id, "bearing", "Bearing check").await;
    let yard_path = ctx.run.root.join("yard");
    std::fs::create_dir_all(&yard_path).unwrap();
    let yard = ctx.engine.add_project(yard_path).await.unwrap();
    named(ctx, &yard.id, "yard", "Yard layout").await;
    let refs = vec![ThreadRef { thread: piles.clone(), title: Some("Pile plan".into()) }, ThreadRef { thread: steel.clone(), title: Some("Steel estimate".into()) }];

    // A new thread whose first message mentions one: its title, read from Codex's listing, is the text alone.
    ctx.script("compare", says("compare", "Compared."));
    let first = Message { text: "STUB[compare] Check @Pile plan".into(), attachments: vec![], workflow: None, threads: refs[..1].to_vec() };
    let compare = ctx.engine.start_thread(&here.id, Harness::Codex, first, settings(Access::Ask)).await.unwrap();
    assert_eq!(ctx.turn_ended(&compare).await.1, TurnState::Completed);
    ctx.engine.remove_project(&here.id).await.unwrap();
    let here = ctx.engine.add_project(ctx.run.project()).await.unwrap();
    assert_eq!(summary(ctx, &compare).title.as_deref(), Some("STUB[compare] Check @Pile plan"));
    assert_eq!((summary(ctx, &compare).project, summary(ctx, &piles).title), (here.id.clone(), Some("Pile plan".into())));

    // A message mentioning a thread here and one in the other project: the agent's input holds a
    // reference to each, with its project, and the history names them again.
    let deck = named(ctx, &here.id, "deck", "Deck survey").await;
    ctx.script("refs", Arc::new(|request| {
        let input = request.body["input"].to_string();
        let seen = ["Pile plan", "Steel estimate"].iter().all(|t| input.contains(&format!("title=\\\"{t}\\\""))) && input.contains("project=\\\"other\\\"");
        Reply::Items(vec![message("msg_refs", if seen { "Both threads are referenced." } else { "No references." })])
    }));
    let mention = Message { text: "STUB[refs] Compare @Pile plan with @Steel estimate".into(), attachments: vec![], workflow: None, threads: refs.clone() };
    ctx.engine.send(&deck, mention, settings(Access::Ask)).await.unwrap();
    assert_eq!(ctx.turn_ended(&deck).await.1, TurnState::Completed);
    let view = ctx.read_thread(&deck).await;
    let ItemBody::UserMessage { text, threads, .. } = &view.turns[1].items[0].body else { panic!("{:?}", view.turns[1].items[0]) };
    assert_eq!((text.as_str(), threads), ("STUB[refs] Compare @Pile plan with @Steel estimate", &refs));
    assert_eq!(bodies(&view.turns[1]).last(), Some(&ItemBody::AgentMessage { text: "Both threads are referenced.".into() }));
    ctx.engine.mark_read(&piles);
}
