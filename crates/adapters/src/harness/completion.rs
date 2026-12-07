//! A turn may change native settings (for example, leaving plan mode). The final
//! selection is told together with the terminal status, and the core's routing index keeps it.
use std::sync::Arc;

use super::{NativeSession, TurnOutput, current_settings};
use crate::mcp::{Bridge, TurnLease};
use crate::{ProjectId, Result, ThreadId, TurnId, TurnState};

pub struct Completion {
    output: Option<TurnOutput>,
    tools: Option<TurnLease>,
    session: Arc<dyn NativeSession>,
    id: ThreadId,
}

impl Completion {
    pub fn new(output: TurnOutput, session: Arc<dyn NativeSession>, id: ThreadId) -> Self {
        Self {
            output: Some(output),
            tools: None,
            session,
            id,
        }
    }

    pub fn admit_tools(&mut self, tools: &Bridge, turn: &TurnId, project: ProjectId) -> Result<()> {
        self.tools = Some(tools.begin(self.id.clone(), turn.clone(), project)?);
        Ok(())
    }

    pub fn end(&mut self, result: Result<TurnState>) {
        // Revoke before publishing a terminal state, including on worker abort.
        drop(self.tools.take());
        let Some(output) = self.output.take() else { return };
        let state = match result {
            Ok(TurnState::Running) => TurnState::Failed {
                message: "The harness ended without a final turn state.".into(),
            },
            Ok(state) => state,
            Err(error) => TurnState::Failed { message: error.to_string() },
        };
        // A second send or configuration still sees a running turn until finish tells the change.
        output.finish(state, current_settings(&self.session.options()));
    }
}

impl Drop for Completion {
    fn drop(&mut self) {
        // An in-flight turn may already have changed permission mode when Quit aborts its task.
        self.end(Ok(TurnState::Interrupted));
    }
}
