//! Supplier implementations own their child, prompts, native history and wire messages.
use super::Selections;
use super::output::TurnOutput;
use crate::api::*;

#[async_trait::async_trait]
pub trait NativeSession: Send + Sync {
    fn alive(&self) -> bool;
    /// Resolves once the session's process has ended and been reaped.
    fn exited(&self) -> std::pin::Pin<Box<dyn Future<Output = ()> + Send>> {
        Box::pin(std::future::pending())
    }
    fn id(&self) -> &str;
    fn options(&self) -> Vec<HarnessOption>;
    /// Whether the supplier itself reported the level its options show.
    fn confirmed(&self) -> bool {
        true
    }
    fn take_history(&self) -> Vec<Turn>;
    async fn configure(&self, settings: Selections) -> Result<Vec<HarnessOption>>;
    async fn prompt(&self, input: String, settings: Selections, events: TurnOutput) -> Result<TurnState>;
    async fn interrupt(&self) -> Result<()>;
    async fn close(&self);
}
