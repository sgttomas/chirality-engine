//! A turn may change native settings (for example, leaving plan mode). Publish the final
//! selection together with the terminal status, after saving it for the next process.
use std::sync::Arc;

use super::{
    NativeSession, TurnOutput, current_settings,
    index::{Index, Record},
};
use crate::{Result, ThreadId, TurnState};

pub(super) struct Completion {
    output: Option<TurnOutput>,
    session: Arc<dyn NativeSession>,
    index: Arc<Index>,
    record: Record,
    id: ThreadId,
}

impl Completion {
    pub fn new(output: TurnOutput, session: Arc<dyn NativeSession>, index: Arc<Index>, record: Record, id: ThreadId) -> Self {
        Self {
            output: Some(output),
            session,
            index,
            record,
            id,
        }
    }

    pub fn end(&mut self, result: Result<TurnState>) {
        let Some(output) = self.output.take() else { return };
        let mut state = match result {
            Ok(TurnState::Running) => TurnState::Failed {
                message: "The harness ended without a final turn state.".into(),
            },
            Ok(state) => state,
            Err(error) => TurnState::Failed { message: error.to_string() },
        };
        let settings = current_settings(&self.session.options());
        // A second send or configuration still sees a running turn until finish publishes the change.
        if self.record.settings != settings {
            self.record.settings = settings.clone();
            self.record.updated_at = crate::store::now();
            if let Err(error) = self.index.put(&self.id, self.record.clone()) {
                let outcome = match state {
                    TurnState::Completed => "The turn completed".into(),
                    TurnState::Interrupted => "The turn stopped".into(),
                    TurnState::Failed { message } => message,
                    TurnState::Running => unreachable!(),
                };
                state = TurnState::Failed {
                    message: format!("{outcome}. Could not save the harness settings: {error}"),
                };
            }
        }
        output.finish(state, settings);
    }
}

impl Drop for Completion {
    fn drop(&mut self) {
        // An in-flight turn may already have changed permission mode when Quit aborts its task.
        self.end(Ok(TurnState::Interrupted));
    }
}
