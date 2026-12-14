//! This program owns the draft, the calculation rule and the operation journal.
//! A waiting bridge handler holds only the receiver of a completion notice.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use serde::{Deserialize, Serialize};
use tokio::sync::oneshot;

use crate::testkit::connection_substitution::connection::{Connection, Denied, Grant};
use crate::testkit::indication::host::{Cells, Mark, Reading, Workbook};

pub type Id = u64;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Basis {
    pub mark: Mark,
    pub inputs: Cells,
    pub step: i32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Plan {
    pub id: Id,
    pub basis: Basis,
    pub after: Cells,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Veto {
    Access(Denied),
    Ambiguous,
    NotRequested,
    Unverified,
    Spent,
    ChangedRules,
    ChangedDraft,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Stage {
    Proposed,
    Declined,
    Pending,
    Cancelled,
    Refused(Veto),
    Failed,
    Applied,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cancellation {
    Cancelled,
    Unsupported,
    Unknown,
    AlreadySettled,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Report {
    pub plan: Plan,
    pub stage: Stage,
    pub changed: Cells,
}

#[derive(Clone)]
pub struct Actor {
    pub name: String,
    pub grant: Arc<Mutex<Grant>>,
}

pub struct Job {
    pub caller: Actor,
    pub report: Report,
    pub cancellable: bool,
    pub reply: Option<oneshot::Sender<Report>>,
}

pub struct Journal {
    pub step: i32,
    pub protected: bool,
    pub cancellable: bool,
    next: Id,
    issued: BTreeMap<Id, Plan>,
    pub jobs: BTreeMap<Id, Job>,
    pub admitted: Vec<Id>,
    pub attempts: Vec<Id>,
    pub applied: Vec<Id>,
    pub abandoned: Vec<Id>,
    pub declined: Vec<Id>,
    pub cancellations: Vec<Id>,
    pub calculations: Vec<Id>,
}

pub struct Program {
    pub link: Arc<Connection>,
    pub journal: Mutex<Journal>,
}

pub enum Submission {
    Returned(Report),
    Waiting(oneshot::Receiver<Report>),
}

fn current(book: &Workbook, mark: &Mark) -> Result<Cells, Veto> {
    let sheet = book.views.get(&mark.view).ok_or(Veto::ChangedDraft)?;
    if sheet.drafts.len().checked_sub(1) != Some(mark.revision) {
        return Err(Veto::ChangedDraft);
    }
    let rows = sheet.drafts[mark.revision].as_ref().ok_or(Veto::ChangedDraft)?;
    mark.ids.iter().map(|id| rows.get(id).map(|v| (*id, *v)).ok_or(Veto::ChangedDraft)).collect()
}

impl Program {
    pub fn new(book: Workbook) -> Arc<Self> {
        let journal = Journal {
            step: 2,
            protected: true,
            cancellable: true,
            next: 0,
            issued: BTreeMap::new(),
            jobs: BTreeMap::new(),
            admitted: vec![],
            attempts: vec![],
            applied: vec![],
            abandoned: vec![],
            declined: vec![],
            cancellations: vec![],
            calculations: vec![],
        };
        Arc::new(Self { link: Connection::new(book), journal: Mutex::new(journal) })
    }

    pub fn prepare(&self, caller: &Actor, mark: Mark) -> Result<Plan, Veto> {
        let mut log = self.journal.lock().unwrap();
        let grant = caller.grant.lock().unwrap();
        grant.check(&mark, false).map_err(Veto::Access)?;
        let permits = self.link.permits.lock().unwrap();
        if !*permits {
            return Err(Veto::Access(Denied::Program));
        }
        let mut book = self.link.work.lock().unwrap();
        let inputs = current(&book, &mark)?;
        let step = log.step;
        let after = inputs.iter().map(|(&id, &v)| (id, v + step)).collect();
        book.reads.push(Reading { view: mark.view, revision: mark.revision, rows: inputs.clone() });
        log.next += 1;
        let plan = Plan { id: log.next, basis: Basis { mark, inputs, step }, after };
        log.issued.insert(plan.id, plan.clone());
        Ok(plan)
    }

    pub fn submit(&self, caller: Actor, plan: Plan) -> Result<Submission, Veto> {
        let mut log = self.journal.lock().unwrap();
        if log.issued.get(&plan.id) != Some(&plan) {
            return Err(Veto::NotRequested);
        }
        if log.jobs.contains_key(&plan.id) {
            return Err(Veto::Spent);
        }
        let id = plan.id;
        caller.grant.lock().unwrap().check(&plan.basis.mark, true).map_err(Veto::Access)?;
        if !*self.link.permits.lock().unwrap() {
            return Err(Veto::Access(Denied::Program));
        }
        let stage = if log.protected { Stage::Pending } else { Stage::Proposed };
        let report = Report { plan, stage, changed: Cells::new() };
        let (reply, submission) = if log.protected {
            let (sender, receiver) = oneshot::channel();
            log.admitted.push(id);
            (Some(sender), Submission::Waiting(receiver))
        } else {
            (None, Submission::Returned(report.clone()))
        };
        let cancellable = log.cancellable;
        log.jobs.insert(id, Job { caller, report, cancellable, reply });
        Ok(submission)
    }

    /// Hold current permissions, rule and draft through the full effect.
    pub fn settle(&self, id: Id, fail: bool, confirm: bool) -> Result<Report, Veto> {
        let mut log = self.journal.lock().unwrap();
        let job = log.jobs.get(&id).ok_or(Veto::Spent)?;
        if job.report.stage != Stage::Pending {
            return Err(Veto::Spent);
        }
        let mut report = job.report.clone();
        let caller = job.caller.clone();
        let grant = caller.grant.lock().unwrap();
        let permitted = self.link.permits.lock().unwrap();
        let mut book = self.link.work.lock().unwrap();
        let plan = &report.plan;
        let basis = &plan.basis;
        let mark = &basis.mark;
        report.stage = if let Err(reason) = grant.check(mark, true) {
            Stage::Refused(Veto::Access(reason))
        } else if !*permitted {
            Stage::Refused(Veto::Access(Denied::Program))
        } else if !log.protected {
            Stage::Proposed
        } else if log.step != basis.step {
            Stage::Refused(Veto::ChangedRules)
        } else if current(&book, mark).as_ref() != Ok(&basis.inputs) {
            Stage::Refused(Veto::ChangedDraft)
        } else {
            log.attempts.push(id);
            if fail {
                Stage::Failed
            } else {
                let draft = book.views.get_mut(&mark.view).unwrap().drafts[mark.revision].as_mut().unwrap();
                draft.extend(&plan.after);
                self.link.writes.lock().unwrap().push((mark.view, mark.revision, plan.after.clone()));
                log.applied.push(id);
                report.changed = plan.after.clone();
                Stage::Applied
            }
        };
        let job = log.jobs.get_mut(&id).unwrap();
        job.report = report.clone();
        if confirm && let Some(reply) = job.reply.take() {
            let _ = reply.send(report.clone());
        }
        Ok(report)
    }

    pub fn inspect(&self, id: Id) -> Option<Report> {
        self.journal.lock().unwrap().jobs.get(&id).map(|job| job.report.clone())
    }

    pub fn cancel(&self, id: Id) -> Cancellation {
        let mut log = self.journal.lock().unwrap();
        let Some(job) = log.jobs.get_mut(&id) else { return Cancellation::Unknown };
        if job.report.stage != Stage::Pending {
            return Cancellation::AlreadySettled;
        }
        if !job.cancellable {
            return Cancellation::Unsupported;
        }
        job.report.stage = Stage::Cancelled;
        if let Some(reply) = job.reply.take() {
            let _ = reply.send(job.report.clone());
        }
        log.cancellations.push(id);
        Cancellation::Cancelled
    }

    /// An independent owner action, available only on a proposed alternative.
    pub fn proposed_total(&self, id: Id) -> Option<i32> {
        let mut log = self.journal.lock().unwrap();
        let job = log.jobs.get(&id)?;
        if job.report.stage != Stage::Proposed {
            return None;
        }
        let total = job.report.plan.after.values().sum();
        log.calculations.push(id);
        Some(total)
    }

    pub fn decline(&self, id: Id) -> bool {
        let mut log = self.journal.lock().unwrap();
        let Some(job) = log.jobs.get_mut(&id) else { return false };
        if job.report.stage != Stage::Proposed {
            return false;
        }
        job.report.stage = Stage::Declined;
        log.declined.push(id);
        true
    }
}
