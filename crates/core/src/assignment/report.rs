//! The report of a turn another thread's message started (an assignment's
//! brief, or any message): that turn's last reply and how it ended,
//! delivered back to that thread through the turn-delivery queue, marked as a
//! report. A report's own turn reports nothing, and a closed assignment
//! reports no more.
//!
//! Who a turn reports to is known when it ends: the thread the queue
//! delivered its first message from, or else, when its first message is
//! marked as from the thread that assigned it, that thread (a brief, or a
//! message the engine did not see start, as after a restart). Only the read
//! of history a report needs has a deadline; a report found is delivered as
//! any message is, after the recipient's earlier ones.

use std::sync::{Arc, Weak};
use std::time::Duration;

use tokio::sync::mpsc;

use super::Ended;
use crate::Engine;
use crate::api::*;
use crate::engine::Core;
use crate::ports::History;
use crate::queue::Delivery;
use crate::sink::{SinkMode, StreamEvent, Update};

/// How long a report's read of history may take before it is given up.
pub const REPORT_LIMIT: Duration = if cfg!(any(test, feature = "testkit")) { Duration::from_secs(2) } else { Duration::from_secs(30) };

/// Looks at each turn that ends, in the order they end, until the engine is gone.
pub(crate) async fn report_ends(core: Weak<Core>, mut ended: mpsc::UnboundedReceiver<Ended>) {
    while let Some(turn) = ended.recv().await {
        let Some(core) = core.upgrade() else { return };
        consider(core, turn);
    }
}

/// What a look at an ended turn found that reports.
struct Found {
    recipient: ThreadId,
    end: TurnEnd,
    reply: String,
}

fn end_of(state: &TurnState) -> Option<TurnEnd> {
    match state {
        TurnState::Completed => Some(TurnEnd::Completed),
        TurnState::Interrupted => Some(TurnEnd::Stopped),
        TurnState::Failed { .. } => Some(TurnEnd::Failed),
        TurnState::Running => None,
    }
}

/// A turn that may report: its report is looked at after its recipient's earlier ones.
fn consider(core: Arc<Core>, ended: Ended) {
    let (assigner, closed) = core.store.assignment(&ended.thread);
    // The recipient where it is known now; an assignment still being recorded is found from the turn's mark.
    let known = ended.owed.clone().or(assigner.filter(|_| !closed));
    if known.is_none() && !core.assignments.any_opening() {
        counted(&core);
        return;
    }
    let reserved = known.as_ref().map(|recipient| core.assignments.reserve_report(recipient));
    tokio::spawn(async move {
        let (before, done) = reserved.map_or((None, None), |(before, done)| (before, Some(done)));
        if let Some(before) = before {
            let _ = before.await;
        }
        report(&Engine::of_core(core.clone()), &ended).await;
        if let Some(done) = done {
            let _ = done.send(());
        }
        counted(&core);
    });
}

fn counted(_core: &Core) {
    #[cfg(any(test, feature = "testkit"))]
    _core.assignments.looked.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
}

async fn report(engine: &Engine, ended: &Ended) {
    let looked = tokio::time::timeout(REPORT_LIMIT, look(engine, ended)).await.unwrap_or_else(|_| Err("its supplier did not answer in time".into()));
    match looked {
        Ok(Some(found)) => post(engine, ended, found).await,
        Ok(None) => {}
        // Said only where a report was owed: a turn the queue started with the recipient's message.
        Err(why) if ended.owed.is_some() => not_reported(engine.core(), ended, &why),
        Err(_) => {}
    }
}

/// The ended turn as its supplier keeps it, if it reports.
async fn look(engine: &Engine, ended: &Ended) -> std::result::Result<Option<Found>, String> {
    let core = engine.core();
    let (Some(summary), Some(end)) = (core.store.summary(&ended.thread), end_of(&ended.state)) else { return Ok(None) };
    let history = engine.adapter(summary.harness).history(&ended.thread).await.map_err(|e| e.to_string())?;
    let turns = match history {
        History::Turns(turns) | History::Fenced { turns, .. } => super::shaped(turns),
        History::Unkept { .. } => Vec::new(),
    };
    let turn = turns.into_iter().rev().find(|t| t.id == ended.turn).ok_or("its turn is not in the thread's history")?;
    let opened_by = turn.items.iter().find_map(|item| if let ItemBody::UserMessage { from, .. } = &item.body { Some(from.clone()) } else { None });
    let recipient = match (&ended.owed, opened_by.flatten()) {
        (Some(owed), _) => owed.clone(),
        // A report's turn reports nothing; a mark from any other thread than the assigner's is not taken at its word.
        (None, Some(from)) if from.report.is_none() => {
            core.assignments.settled(&from.thread).await;
            match core.store.assignment(&ended.thread).0 {
                Some(assigner) if assigner == from.thread => assigner,
                _ => return Ok(None),
            }
        }
        _ => return Ok(None),
    };
    // An assignment found from the thread's first message is closed where its assigner's history says so.
    if core.store.unconfirmed(&ended.thread) && core.store.assignment(&ended.thread).0.as_ref() == Some(&recipient) {
        if closed_by(engine, &recipient, &ended.thread).await? {
            core.store.closed(&ended.thread);
            return Ok(None);
        }
        core.store.confirmed(&ended.thread);
    }
    // Its last message that is not commentary, as a read takes its reply; else its last.
    let said = |commentary: bool| turn.items.iter().rev().find_map(|item| match &item.body {
        ItemBody::AgentMessage { text, phase } if commentary || *phase != Some(MessagePhase::Commentary) => Some(text.clone()),
        _ => None,
    });
    let reply = said(false).or_else(|| said(true));
    Ok(Some(Found { recipient, end, reply: reply.unwrap_or_default() }))
}

/// Whether `assigner` closed its assignment of `thread` by its own completed call.
async fn closed_by(engine: &Engine, assigner: &ThreadId, thread: &ThreadId) -> std::result::Result<bool, String> {
    let Some(summary) = engine.core().store.summary(assigner) else { return Ok(false) };
    let turns = match engine.adapter(summary.harness).history(assigner).await.map_err(|e| e.to_string())? {
        History::Turns(turns) | History::Fenced { turns, .. } => super::shaped(turns),
        History::Unkept { .. } => Vec::new(),
    };
    let close = |body: &ItemBody| matches!(body, ItemBody::ThreadTool { tool: ThreadTool::Close, thread: Some(t), status: ToolCallStatus::Completed, .. } if t == thread);
    Ok(turns.iter().flat_map(|t| &t.items).any(|item| close(&item.body)))
}

/// Delivers the report, unless either thread has gone or the assignment it reports on has closed meanwhile.
async fn post(engine: &Engine, ended: &Ended, found: Found) {
    let store = &engine.core().store;
    let (Some(thread), Some(recipient)) = (store.summary(&ended.thread), store.summary(&found.recipient)) else { return };
    let (assigner, closed) = store.assignment(&ended.thread);
    if closed && assigner.as_ref() == Some(&found.recipient) {
        return;
    }
    let from = MessageFrom { thread: ended.thread.clone(), title: thread.title, report: Some(found.end) };
    if let Err(error) = engine.deliver(&found.recipient, from, Delivery::Report(found.end), &found.reply).await {
        engine.core().not_delivered(recipient.harness, &found.recipient, &error);
    }
}

/// A report owed and not made, said in the turn: neither the turn nor the thread changes.
fn not_reported(core: &Core, ended: &Ended, why: &str) {
    let Some(summary) = core.store.summary(&ended.thread) else { return };
    let item = Item { id: ItemId(format!("report-{}", ended.turn.0)), body: ItemBody::Error { message: format!("This turn's reply was not reported back: {why}.") }, done: true };
    let _ = core.gate.sink(summary.harness, SinkMode::Standard).commit(vec![Update::Stream(StreamEvent::Item { thread: ended.thread.clone(), turn: ended.turn.clone(), item })]);
}
