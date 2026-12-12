//! A session harness's selections: those a session runs with, those a
//! thread is opened with under its assigner's access, and the access each
//! thread's supplier reported in this run.

use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex, Weak};

use super::adapter::NativeSession;
use super::{Harnesses, Open, Slot, antigravity, claude};
use crate::api::*;
use crate::ceiling::{self, Level};

/// A supplier's own selections, by option id.
pub type Selections = BTreeMap<String, String>;

/// The settings a session runs with: its options' current selections, at an
/// access the engine does not know.
pub fn current_settings(options: &[HarnessOption]) -> TurnSettings {
    let mut values = options.iter().map(|o| (o.id.clone(), o.current.clone())).collect();
    forget_full_access(&mut values);
    TurnSettings { access: Access::Unknown, values }
}

/// Selects `saved` in a session just opened, in the runtime's menu order:
/// changing a model can introduce an effort selector or choices its initial
/// model did not offer. A selection the session does not offer is left; a
/// selection it refuses closes the session.
pub(crate) async fn restore(slot: &Slot, open: Open, mut saved: Selections) -> Result<Open> {
    forget_full_access(&mut saved);
    let mut options = open.session.options();
    loop {
        let choice = options.iter().find_map(|option| {
            let value = saved.get(&option.id)?;
            (option.current != *value && option.choices.iter().any(|c| &c.id == value)).then(|| (option.id.clone(), value.clone()))
        });
        let Some((id, value)) = choice else { return Ok(open) };
        saved.remove(&id);
        options = match slot.during(open.session.configure(BTreeMap::from([(id, value)]))).await {
            Ok(options) => options,
            Err(error) => {
                open.close().await;
                return Err(error);
            }
        };
    }
}

/// Reading a session never changes its launch. A person's choice can opt in
/// to the control, while an assignment must not take an opted-in draft.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Opening {
    Current,
    FullAccess,
    Assigned,
}

impl Opening {
    pub fn for_settings(harness: Harness, values: Option<&Selections>) -> Self {
        if harness == Harness::ClaudeCode && values.is_some_and(bypass) { Self::FullAccess } else { Self::Current }
    }

    pub fn reopen(self, session: &dyn NativeSession) -> bool {
        match self {
            Self::Current => false,
            Self::FullAccess => !session.allows_full_access(),
            Self::Assigned => session.allows_full_access(),
        }
    }
}

pub(super) fn bypass(values: &Selections) -> bool {
    values.get(claude::access::OPTION).is_some_and(|mode| mode == claude::access::BYPASS)
}

pub(super) fn shows_bypass(options: &[HarnessOption]) -> bool {
    options.iter().any(|o| o.id == claude::access::OPTION && o.current == claude::access::BYPASS)
}

/// A full-access selection is never a saved choice for a later turn.
pub(super) fn forget_full_access(values: &mut Selections) {
    if bypass(values) {
        values.remove(claude::access::OPTION);
    }
}

/// A harness's levels: the selection that holds one, those a thread is
/// started at, what each amounts to, and the one asked for at an access.
struct Levels {
    option: &'static str,
    offered: &'static [Level<&'static str>],
    access: fn(&str) -> Access,
    at: fn(Access) -> Option<&'static str>,
}

fn levels(harness: Harness) -> Levels {
    match harness {
        Harness::ClaudeCode => Levels { option: claude::access::OPTION, offered: &claude::access::OFFERED, access: claude::access::access, at: claude::access::mode_at },
        _ => Levels { option: antigravity::access::OPTION, offered: &antigravity::access::MODES, access: antigravity::access::access, at: antigravity::access::mode_at },
    }
}

/// The access a session's options amount to.
fn reported(harness: Harness, options: &[HarnessOption]) -> Access {
    let levels = levels(harness);
    options.iter().find(|o| o.id == levels.option).map_or(Access::Unknown, |o| (levels.access)(&o.current))
}

/// The access `session` runs at, as its supplier last reported it; `None`
/// where its supplier has reported none.
fn level(harness: Harness, session: &dyn NativeSession) -> Option<Access> {
    session.confirmed_options().map(|options| reported(harness, &options))
}

/// Whether a thread on `session` may start under `ceiling`: only once its
/// supplier has itself reported a level within it.
pub(super) fn check(harness: Harness, session: &dyn NativeSession, ceiling: &crate::ports::AssignmentCeiling) -> Result<()> {
    ceiling.check(harness)?;
    if level(harness, session).is_some_and(|access| access.within(ceiling.level)) {
        Ok(())
    } else {
        Err(EngineError::access_ceiling(harness, ceiling.level))
    }
}

/// `settings`' selections with the level a thread starts at under
/// `ceiling`. An access they ask for wins: its level, where it is within;
/// else the most within that access. Asking none, the level they select,
/// where it is within; else the most within `ceiling`. `None` where no
/// level is.
pub fn bounded(harness: Harness, settings: &TurnSettings, ceiling: Access) -> Option<Selections> {
    let levels = levels(harness);
    let (requested, ceiling) = match settings.access {
        Access::Unknown => (settings.value(levels.option).or_else(|| (levels.at)(Access::Unknown)), ceiling),
        asked => ((levels.at)(asked), asked.at_most(ceiling)),
    };
    let level = ceiling::start(levels.offered, requested, ceiling)?;
    let mut values = settings.values.clone();
    values.insert(levels.option.into(), level.into());
    Some(values)
}

/// The session each thread was last sent through in this run.
#[derive(Default)]
pub struct Seen(Mutex<HashMap<ThreadId, Weak<dyn NativeSession>>>);

impl Seen {
    fn session(&self, thread: &ThreadId) -> Option<Arc<dyn NativeSession>> {
        self.0.lock().unwrap().get(thread).and_then(Weak::upgrade).filter(|s| s.alive())
    }

    pub fn record(&self, thread: &ThreadId, session: &Arc<dyn NativeSession>) {
        self.0.lock().unwrap().insert(thread.clone(), Arc::downgrade(session));
    }
}

impl Harnesses {
    pub(super) fn assignment_ceiling(&self, call: &ToolCall) -> crate::ports::AssignmentCeiling {
        let Some(session) = self.seen.session(&call.thread) else { return Access::Unknown.into() };
        let level = level(crate::ports::owner(&call.thread), session.as_ref()).unwrap_or(Access::Unknown);
        if level != Access::FullAccess {
            return level.into();
        }
        let session = Arc::downgrade(&session);
        let (thread, turn, project) = (call.thread.clone(), call.turn.clone(), call.project.clone());
        let active = move || session.upgrade().is_some_and(|s| s.full_access(&thread, &turn, &project));
        crate::ports::AssignmentCeiling { level, active: Some(Box::new(active)) }
    }

    /// The access the thread's session runs at now, as its supplier last
    /// reported it: unknown before it has in this run, or once that session
    /// has gone or its supplier has ended; `None` for a thread this manager
    /// does not keep.
    pub fn access_of(&self, thread: &ThreadId) -> Option<Access> {
        self.store.native_summary(thread)?;
        let session = self.seen.session(thread);
        Some(session.and_then(|s| level(crate::ports::owner(thread), s.as_ref())).unwrap_or(Access::Unknown))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use Access::*;

    fn at(harness: Harness, access: Access, selected: Option<&str>, ceiling: Access) -> Option<String> {
        let option = levels(harness).option;
        let settings = TurnSettings { access, values: selected.map(|s| (option.to_string(), s.to_string())).into_iter().collect() };
        bounded(harness, &settings, ceiling).map(|values| values[option].clone())
    }

    #[test]
    fn an_access_asked_for_wins_within_the_ceiling_and_asking_none_keeps_the_assigners_selection() {
        // A Claude Code assigner at acceptEdits (Ask) asking for read only starts its thread read only.
        assert_eq!(at(Harness::ClaudeCode, ReadOnly, Some("acceptEdits"), Ask).as_deref(), Some("default"));
        assert_eq!(at(Harness::ClaudeCode, Unknown, Some("acceptEdits"), Ask).as_deref(), Some("acceptEdits"));
        assert_eq!(at(Harness::ClaudeCode, Unknown, None, Ask).as_deref(), Some("acceptEdits"));
        assert_eq!(at(Harness::ClaudeCode, FullAccess, Some("acceptEdits"), Ask).as_deref(), Some("acceptEdits"), "no higher than the ceiling");
        for (access, mode) in [(Unknown, None), (FullAccess, None), (Unknown, Some("bypassPermissions"))] {
            assert_eq!(at(Harness::ClaudeCode, access, mode, FullAccess).as_deref(), Some("acceptEdits"));
        }
        // Antigravity has no mode known to be read only: asked for one, nothing starts.
        assert_eq!(at(Harness::Antigravity, ReadOnly, Some("default"), FullAccess), None);
        assert_eq!(at(Harness::Antigravity, Unknown, Some("plan"), FullAccess).as_deref(), Some("plan"));
    }
}
