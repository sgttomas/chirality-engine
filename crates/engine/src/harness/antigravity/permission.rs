//! Antigravity sends both authorizations and fixed-choice user interactions
//! through session/request_permission. Only an offered option ID goes back.
use super::{TurnOutput, invalid};
use crate::{Answer, HarnessChoice, Question, Request, Result};
use serde::Deserialize;
use serde_json::Value;
use std::collections::HashSet;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Permission {
    tool_call: Tool,
    options: Vec<Choice>,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Tool {
    tool_call_id: String,
    title: Option<String>,
    raw_input: Option<Value>,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Choice {
    option_id: String,
    name: String,
    #[serde(rename = "_meta")]
    meta: Option<Value>,
}

impl Permission {
    fn label(&self, o: &Choice) -> String {
        let label = if o.name.trim().is_empty() { &o.option_id } else { &o.name };
        let warning = o
            .meta
            .as_ref()
            .and_then(|m| m.get("agy.security.warning"))
            .and_then(|v| v["message"].as_str().or_else(|| v["title"].as_str()));
        match warning {
            Some(w) if !w.is_empty() => format!("{label} ({w})"),
            _ => label.clone(),
        }
    }

    pub async fn ask(self, out: TurnOutput) -> Result<Option<String>> {
        let mut ids = HashSet::new();
        if self.options.is_empty() || self.options.iter().any(|o| o.option_id.is_empty() || !ids.insert(&o.option_id)) {
            return Err(invalid("Antigravity sent invalid permission choices"));
        }
        let title = self.tool_call.title.as_deref().unwrap_or(&self.tool_call.tool_call_id);
        let choices: Vec<_> = self
            .options
            .iter()
            .map(|o| HarnessChoice {
                id: o.option_id.clone(),
                label: self.label(o),
            })
            .collect();
        if self.tool_call.tool_call_id.starts_with("interaction_") {
            // Question widgets return their displayed selection. Include IDs
            // for ambiguous labels so every choice still round trips exactly.
            let labels: Vec<String> = choices.iter().map(|c| c.label.clone()).collect();
            let unique = labels.iter().collect::<HashSet<_>>().len() == labels.len();
            let options = if unique {
                labels
            } else {
                choices.iter().map(|c| format!("{} ({})", c.label, c.id)).collect()
            };
            let q = Question {
                id: self.tool_call.tool_call_id.clone(),
                header: None,
                text: title.into(),
                options: options.clone(),
                free_text: false,
            };
            match out.ask(Request::Question { questions: vec![q] }).await? {
                Answer::Answers { answers } => Ok(answers.first().and_then(|(id, s)| {
                    if id != &self.tool_call.tool_call_id {
                        return None;
                    }
                    options.iter().position(|o| o == s).map(|i| choices[i].id.clone())
                })),
                _ => Ok(None),
            }
        } else {
            let detail = self.tool_call.raw_input.filter(|v| !v.is_null()).map(|v| v.to_string());
            match out
                .ask(Request::Choice {
                    title: title.into(),
                    detail,
                    options: choices,
                })
                .await?
            {
                Answer::Choice { id } if ids.contains(&id) => Ok(Some(id)),
                _ => Ok(None),
            }
        }
    }
}
