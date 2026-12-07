//! ACP form elicitation (`elicitation/create`), asked of the person as a form.
use serde_json::{Value, json};

use super::TurnOutput;
use crate::Result;
use crate::elicitation::{self, Elicitation};

pub(super) async fn ask(elicitation: Elicitation, out: TurnOutput) -> Result<Value> {
    let answer = out.ask(elicitation.request()?).await?;
    Ok(elicitation::reply(&answer).unwrap_or_else(|| json!({"action":"cancel"})))
}
