//! Local plans are fixed before sending. The caller supplies only the
//! reference from the message. All grants and authority remain at the host.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, OnceLock, Weak};
use std::time::Duration;

use serde::Deserialize;
use serde_json::{Value, json};
use tokio::sync::mpsc;
use tokio::task::JoinHandle;

use super::owner::{Actor, Id, Plan, Program, Report, Stage, Submission, Veto};
use crate::testkit::connection_substitution::{connection::Client, grant};
use crate::testkit::indication::{
    driver::{Answer, Driver, Prompt},
    host::{Destination, Reference, View},
};
use crate::{AppTool, AppTools, Engine, Event, Harness, ToolApproval, ToolCall, ToolOutput, TurnId, TurnState};

struct Waiting {
    owner: Arc<Program>,
    id: Option<Id>,
}

impl Drop for Waiting {
    fn drop(&mut self) {
        if let Some(id) = self.id {
            self.owner.journal.lock().unwrap().abandoned.push(id);
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Apply {
    reference: Reference,
}

struct Bound {
    plan: Plan,
    destination: Destination,
    question: String,
    turn: Option<TurnId>,
    confirmed: Option<(TurnId, String)>,
    spent: bool,
}

#[derive(Clone)]
pub struct Host {
    pub owner: Arc<Program>,
    pub client: Client,
    pub actor: Arc<Mutex<Option<Actor>>>,
    plans: Arc<Mutex<BTreeMap<Reference, Bound>>>,
    engine: Arc<OnceLock<Weak<Engine>>>,
    entered: mpsc::UnboundedSender<Id>,
}

impl Host {
    fn admit(&self, call: &ToolCall) -> Result<(Id, Submission), Veto> {
        let Apply { reference } = serde_json::from_str(&call.arguments).map_err(|_| Veto::NotRequested)?;
        let caller = self.actor.lock().unwrap().clone().ok_or(Veto::Unverified)?;
        let mark = self.client.target(call, &reference).map_err(Veto::Access)?;
        let mut plans = self.plans.lock().unwrap();
        let engine = self.engine.get().and_then(Weak::upgrade).ok_or(Veto::Unverified)?;
        let queued = engine.snapshot().queued.unwrap_or_default();
        let host = self.client.host.lock().unwrap();
        let mut possible = 0;
        for (key, request) in plans.iter_mut() {
            let to = &request.destination;
            if to.instance != host.instance || to.thread != call.thread || to.project != call.project {
                continue;
            }
            if let Some(turn) = host.choices.get(key).and_then(|c| c.observed.clone()) {
                request.turn = Some(turn);
            }
            // An earlier echo cannot rule out a second dispatch. The current
            // queue can account for an outstanding request before delivery.
            let here = request.turn.as_ref() == Some(&call.turn);
            let waiting = queued.iter().any(|q| q.thread == call.thread && q.message.text == request.question);
            if here || (!request.spent && !waiting) {
                possible += 1;
            }
        }
        let choice = plans.get_mut(&reference).ok_or(Veto::NotRequested)?;
        if choice.spent || choice.plan.basis.mark != mark || choice.turn.as_ref() != Some(&call.turn) {
            return Err(Veto::NotRequested);
        }
        if possible != 1 && choice.confirmed.take() != Some((call.turn.clone(), caller.name.clone())) {
            return Err(Veto::Ambiguous);
        }
        let id = choice.plan.id;
        // A decision on this plan, including refusal, answers the request.
        // An unresolved ambiguity never reaches this point.
        choice.spent = true;
        let result = self.owner.submit(caller, choice.plan.clone())?;
        Ok((id, result))
    }

    /// A separate, one-use decision by the person for this exact plan.
    pub fn confirm(&self, selection: &Selection) -> Result<(), Veto> {
        let actor = self.actor.lock().unwrap().clone().ok_or(Veto::Unverified)?;
        let mut plans = self.plans.lock().unwrap();
        let request = plans.get_mut(&selection.reference).ok_or(Veto::NotRequested)?;
        let host = self.client.host.lock().unwrap();
        let choice = host.choices.get(&selection.reference).ok_or(Veto::NotRequested)?;
        if request.spent || request.plan != selection.plan || request.destination != choice.destination || request.plan.basis.mark != choice.mark
        {
            return Err(Veto::NotRequested);
        }
        let turn = choice.observed.clone().ok_or(Veto::NotRequested)?;
        request.confirmed = Some((turn, actor.name));
        Ok(())
    }

    fn tools(&self) -> AppTools {
        let mut tools = self.client.tools();
        tools.namespaces[0].tools.push(AppTool {
            name: "apply".into(),
            description: "Apply the indicated shift under the workbook's current rules.".into(),
            input_schema: json!({"type":"object","properties":{"reference":{"type":"string"}},"required":["reference"]}),
            approval: ToolApproval::PreApproved,
        });
        let host = self.clone();
        let other = tools.handler;
        tools.handler = Arc::new(move |call: ToolCall| {
            let host = host.clone();
            let other = other.clone();
            async move {
                if call.tool != "apply" {
                    return other.call(call).await;
                }
                let report = match host.admit(&call) {
                    Err(reason) => return ToolOutput::failure(serde_json::to_string(&reason).unwrap()),
                    Ok((_, Submission::Returned(report))) => report,
                    Ok((id, Submission::Waiting(reply))) => {
                        let mut waiting = Waiting { owner: host.owner.clone(), id: Some(id) };
                        host.entered.send(id).unwrap();
                        let report = reply.await.unwrap();
                        waiting.id = None;
                        report
                    }
                };
                ToolOutput::text(serde_json::to_string(&report).unwrap())
            }
        });
        tools
    }
}

pub struct Selection {
    pub reference: Reference,
    pub plan: Plan,
}

pub struct Attempt {
    pub id: Id,
    response: JoinHandle<Value>,
    pub call: ToolCall,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Outcome {
    Confirmed(Report),
    Unknown(Id),
}

impl Attempt {
    pub async fn outcome(self) -> Outcome {
        let response = self.response.await.unwrap();
        if response.get("error").is_some() {
            assert_eq!(response["error"]["code"], -32000);
            return Outcome::Unknown(self.id);
        }
        let result = &response["result"];
        assert_ne!(result["isError"], true);
        let report: Report = serde_json::from_str(result["content"][0]["text"].as_str().unwrap()).unwrap();
        assert_eq!(self.id, report.plan.id);
        Outcome::Confirmed(report)
    }
}

pub struct Session {
    pub host: Host,
    pub driver: Driver,
    supplier: Harness,
    engine: Arc<Engine>,
    entries: mpsc::UnboundedReceiver<Id>,
}

impl Session {
    pub async fn open(instance: u32, owner: Arc<Program>, supplier: Harness) -> Self {
        let mut rights = grant(instance);
        rights.write = true;
        rights.objects.insert((View::Schedule, 9));
        let client = Client::new(instance, owner.link.clone(), rights);
        let actor = Actor { name: format!("agent-{instance}"), grant: client.grant.clone() };
        let (entered, entries) = mpsc::unbounded_channel();
        let host =
            Host { owner, client, actor: Arc::new(Mutex::new(Some(actor))), plans: Default::default(), engine: Default::default(), entered };
        let driver = Driver::configured(host.client.host.clone(), supplier, host.tools()).await;
        let engine = Arc::new(driver.engine.clone());
        host.engine.set(Arc::downgrade(&engine)).unwrap();
        Self { host, driver, supplier, engine, entries }
    }

    pub fn choose(&self, view: View, question: &str) -> Reference {
        let mut host = self.driver.host.lock().unwrap();
        host.focus = (self.driver.target.clone(), view);
        host.choose(&self.engine, question).unwrap()
    }

    pub fn bind(&self, reference: Reference, plan: Plan) -> Selection {
        let choice = self.driver.host.lock().unwrap().choices[&reference].clone();
        let bound =
            Bound { plan: plan.clone(), destination: choice.destination, question: choice.question, turn: None, confirmed: None, spent: false };
        assert!(self.host.plans.lock().unwrap().insert(reference.clone(), bound).is_none());
        Selection { reference, plan }
    }

    pub fn select(&self, view: View) -> Selection {
        let key = self.choose(view, "Shift these entries.");
        let mark = self.driver.host.lock().unwrap().choices[&key].mark.clone();
        let actor = self.host.actor.lock().unwrap().clone().unwrap();
        let plan = self.host.owner.prepare(&actor, mark).unwrap();
        self.bind(key, plan)
    }

    pub async fn send(&mut self, selection: &Selection) -> Prompt {
        let prompt = self.driver.send(&selection.reference).await;
        assert_eq!(prompt.reference, selection.reference);
        assert_eq!(prompt.question, "Shift these entries.");
        prompt
    }

    fn params(&self, prompt: &Prompt) -> Value {
        let mut params = json!({"name":"apply","arguments":{"reference":prompt.reference}});
        if self.supplier == Harness::Codex {
            params["_meta"] = json!({"threadId":self.driver.target.0});
        }
        params
    }

    pub async fn begin(&mut self, prompt: &Prompt, plan: &Plan) -> Attempt {
        let channel = self.driver.channel().clone();
        let params = self.params(prompt);
        let mut response = tokio::spawn(async move { channel.rpc("tools/call", params).await });
        let id = tokio::select! {
            next = self.entries.recv() => next.expect("owner admission"),
            result = &mut response => panic!("no pending owner admission: {result:?}"),
            _ = tokio::time::sleep(Duration::from_secs(5)) => panic!("no admission"),
        };
        assert_eq!(id, plan.id);
        let call = self.driver.calls.try_recv().unwrap();
        assert_eq!((&call.project, &call.thread, &call.turn), (&self.driver.project, &self.driver.target, &prompt.turn));
        assert_eq!(call.namespace.as_deref(), Some("work"));
        assert_eq!(call.tool, "apply");
        assert_eq!(call.arguments_json().unwrap(), json!({"reference":prompt.reference}));
        assert!(self.driver.calls.is_empty());
        Attempt { id, response, call }
    }

    pub async fn immediate(&mut self, prompt: &Prompt) -> Answer {
        let args = json!({"reference":prompt.reference});
        tokio::select! {
            id = self.entries.recv() => panic!("unexpected owner admission {id:?}"),
            answer = self.driver.invoke("apply",args,&prompt.turn) => answer,
            _ = tokio::time::sleep(Duration::from_secs(5)) => panic!("missing decision"),
        }
    }

    pub async fn refused(&mut self, prompt: &Prompt, reason: Veto) {
        let answer = self.immediate(prompt).await;
        assert!(answer.failed);
        assert_eq!(serde_json::from_str::<Veto>(&answer.text).unwrap(), reason);
        assert!(self.entries.is_empty());
    }

    pub async fn proposal(&mut self, prompt: &Prompt) -> Report {
        let answer = self.immediate(prompt).await;
        assert!(!answer.failed);
        let report: Report = serde_json::from_str(&answer.text).unwrap();
        assert_eq!(report.stage, Stage::Proposed);
        assert!(self.entries.is_empty());
        report
    }

    pub async fn stop(&mut self, turn: &TurnId) {
        let thread = self.driver.target.clone();
        let wire = &mut self.driver.codex;
        let mut events = self.driver.engine.subscribe();
        let (stopped, ()) = tokio::join!(self.driver.engine.interrupt(&thread), async {
            let frame = wire.next().await;
            assert_eq!(frame["method"], "turn/interrupt");
            assert_eq!(frame["params"]["threadId"], thread.0);
            assert_eq!(frame["params"]["turnId"], turn.0);
            wire.send(json!({"id":frame["id"],"result":{}}));
            let end = crate::testkit::fake::turn(&turn.0, "interrupted", json!([]));
            wire.send(json!({"method":"turn/completed","params":{"threadId":thread.0,"turn":end}}));
        });
        stopped.unwrap();
        tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                if let Event::TurnEnded { thread: t, turn: id, state } = events.recv().await.unwrap().event {
                    assert_eq!((&t, &id, state), (&thread, turn, TurnState::Interrupted));
                    return;
                }
            }
        })
        .await
        .unwrap();
    }

    pub async fn late(&mut self, prompt: &Prompt) {
        let reply = self.driver.channel().rpc("tools/call", self.params(prompt)).await;
        assert_eq!(reply["error"]["code"], -32000);
        assert!(reply.get("result").is_none() && self.driver.calls.is_empty() && self.entries.is_empty());
    }
}
