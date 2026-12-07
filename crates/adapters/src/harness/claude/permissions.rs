//! Claude sends both authorizations and AskUserQuestion through can_use_tool.
use crate::harness::{invalid, output::TurnOutput};
use crate::{Answer, FormField, FormInput, FormValue, HarnessChoice, Request, Result};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashSet};

#[derive(Deserialize)]
struct Tool {
    tool_name: String,
    display_name: Option<String>,
    title: Option<String>,
    decision_reason: Option<String>,
    blocked_path: Option<String>,
    #[serde(default)]
    requires_user_interaction: bool,
    input: Value,
    description: Option<String>,
}

#[derive(Deserialize)]
struct Questions {
    questions: Vec<Question>,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Question {
    question: String,
    options: Vec<OptionLabel>,
    #[serde(default)]
    multi_select: bool,
}
#[derive(Deserialize)]
struct OptionLabel {
    label: String,
    description: Option<String>,
}

fn fields(input: &Value) -> Result<Vec<FormField>> {
    let prompt: Questions = serde_json::from_value(input.clone()).map_err(invalid)?;
    if prompt.questions.is_empty() {
        return Err(invalid("Claude Code sent an empty question."));
    }
    let mut ids = HashSet::new();
    prompt
        .questions
        .into_iter()
        .map(|q| {
            if q.question.is_empty() || !ids.insert(q.question.clone()) {
                return Err(invalid("Claude Code sent an ambiguous question."));
            }
            let mut labels = HashSet::new();
            let mut choices = Vec::new();
            for o in q.options {
                if o.label.is_empty() || !labels.insert(o.label.clone()) {
                    return Err(invalid("Claude Code sent ambiguous answer choices."));
                }
                let label = match o.description {
                    Some(detail) if !detail.is_empty() && detail != o.label => format!("{} — {detail}", o.label),
                    _ => o.label.clone(),
                };
                choices.push(HarnessChoice { id: o.label, label });
            }
            let input = if choices.is_empty() {
                FormInput::Text
            } else if q.multi_select {
                FormInput::ManyOrText { choices }
            } else {
                FormInput::OneOrText { choices }
            };
            Ok(FormField {
                id: q.question.clone(),
                label: q.question,
                required: true,
                input,
                default: None,
            })
        })
        .collect()
}

/// An answer to one of Claude Code's questions, as it takes it: text.
fn answer_text(value: FormValue) -> String {
    match value {
        FormValue::Text { value } | FormValue::Number { value } => value,
        FormValue::One { id } => id,
        FormValue::Many { ids } => ids.join(", "),
        FormValue::ManyWithText { mut ids, text } => {
            ids.push(text);
            ids.join(", ")
        }
        FormValue::Boolean { value } => value.to_string(),
    }
}

fn denied() -> Value {
    json!({"behavior":"deny","message":"Declined by the person."})
}

pub(super) async fn reply(request: &Value, out: TurnOutput) -> Result<Value> {
    let mut tool: Tool = serde_json::from_value(request.clone()).map_err(invalid)?;
    if !tool.input.is_object() || tool.tool_name.is_empty() {
        return Err(invalid("Claude Code sent an invalid tool request."));
    }

    if tool.tool_name == "AskUserQuestion" {
        let fields = fields(&tool.input)?;
        let answer = out
            .ask(Request::Form {
                title: "Claude Code has a question".into(),
                fields,
            })
            .await?;
        let Answer::Form { values } = answer else {
            return Ok(denied());
        };
        let answers: BTreeMap<_, _> = values
            .into_iter()
            .map(|(question, value)| (question, answer_text(value)))
            .collect();
        tool.input["answers"] = json!(answers);
    } else {
        if tool.requires_user_interaction {
            return Ok(json!({"behavior":"deny","message":"This request requires the native Claude Code interaction."}));
        }
        // Always show the actual tool name and input. The model's description
        // alone cannot identify which operation the person is authorizing.
        let name = match tool.display_name {
            Some(display) if display != tool.tool_name && !display.is_empty() => format!("{display} ({})", tool.tool_name),
            _ => tool.tool_name,
        };
        let title = tool.title.filter(|t| !t.is_empty()).unwrap_or_else(|| format!("Allow {name}?"));
        let raw = serde_json::to_string_pretty(&tool.input).map_err(invalid)?;
        let mut detail = vec![name];
        detail.extend(tool.description.filter(|d| !d.is_empty()));
        detail.extend(tool.decision_reason.filter(|d| !d.is_empty()));
        detail.extend(tool.blocked_path.filter(|d| !d.is_empty()));
        detail.push(raw);
        let detail = detail.join("\n");
        let options = vec![
            HarnessChoice {
                id: "allow".into(),
                label: "Allow".into(),
            },
            HarnessChoice {
                id: "deny".into(),
                label: "Deny".into(),
            },
        ];
        let answer = out
            .ask(Request::Choice {
                title,
                detail: Some(detail),
                options,
            })
            .await?;
        if !matches!(answer, Answer::Choice { id } if id == "allow") {
            return Ok(denied());
        }
    }
    // No permission-rule updates: allow applies to this call alone.
    Ok(json!({"behavior":"allow","updatedInput":tool.input}))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_answer_reaches_claude_code_as_text() {
        let texts = [
            FormValue::Text { value: "Teal".into() },
            FormValue::One { id: "Red".into() },
            FormValue::Many { ids: vec!["Red".into(), "Blue".into()] },
            FormValue::ManyWithText { ids: vec!["Red".into()], text: "Teal".into() },
            FormValue::Boolean { value: true },
            FormValue::Number { value: "2.5".into() },
        ]
        .map(answer_text);
        assert_eq!(texts, ["Teal", "Red", "Red, Blue", "Red, Teal", "true", "2.5"]);
    }
}
