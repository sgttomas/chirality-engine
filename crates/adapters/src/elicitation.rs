//! An MCP form elicitation (`requestedSchema`), as Antigravity's ACP
//! `elicitation/create` and Codex's `mcpServer/elicitation/request` send it:
//! shown to the person as a form, and their answer given back as MCP's
//! `{action, content}`. A select returns the native schema const, and a
//! multi-select returns the array of consts. Optional fields can be absent.
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashSet};

use crate::api::{Answer, EngineError, FormField, FormInput, FormValue, HarnessChoice, Request, Result};
use crate::harness::output::valid_form;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Elicitation {
    mode: String,
    message: String,
    requested_schema: Schema,
}
#[derive(Deserialize)]
struct Schema {
    #[serde(rename = "type")]
    kind: String,
    #[serde(default)]
    required: Vec<String>,
    #[serde(default)]
    properties: BTreeMap<String, Property>,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Property {
    #[serde(rename = "type")]
    kind: String,
    title: Option<String>,
    description: Option<String>,
    #[serde(flatten)]
    choices: Choices,
    items: Option<Choices>,
    #[serde(default)]
    min_items: u32,
    max_items: Option<u32>,
    minimum: Option<f64>,
    maximum: Option<f64>,
    default: Option<Value>,
}
#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct Choices {
    #[serde(default)]
    one_of: Vec<Choice>,
    #[serde(default)]
    any_of: Vec<Choice>,
    #[serde(default, rename = "enum")]
    values: Vec<String>,
}
#[derive(Deserialize)]
struct Choice {
    #[serde(rename = "const")]
    value: String,
    title: String,
}

fn invalid(message: &str) -> EngineError {
    EngineError::Invalid { message: message.into() }
}

impl Choices {
    fn options(&self) -> Result<Vec<HarnessChoice>> {
        let mut ids = HashSet::new();
        self.one_of
            .iter()
            .chain(&self.any_of)
            .map(|c| (&c.value, &c.title))
            .chain(self.values.iter().map(|v| (v, v)))
            .map(|(id, label)| {
                if !ids.insert(id) {
                    return Err(invalid("The harness sent duplicate question choices"));
                }
                Ok(HarnessChoice { id: id.clone(), label: label.clone() })
            })
            .collect()
    }
}

/// The value a schema's `default` proposes for a field of `input`.
fn proposed(input: &FormInput, default: &Value) -> Option<FormValue> {
    Some(match (input, default) {
        (FormInput::Text, Value::String(value)) => FormValue::Text { value: value.clone() },
        (FormInput::One { .. }, Value::String(id)) => FormValue::One { id: id.clone() },
        (FormInput::Many { .. }, Value::Array(ids)) => FormValue::Many { ids: ids.iter().map(|v| v.as_str().map(String::from)).collect::<Option<_>>()? },
        (FormInput::Boolean, Value::Bool(value)) => FormValue::Boolean { value: *value },
        (FormInput::Number { .. }, Value::Number(n)) => FormValue::Number { value: n.to_string() },
        _ => return None,
    })
}

/// The JSON number the person wrote: a whole one exactly, any other as the
/// nearest `f64`, written back with no digits lost or added.
pub fn number(text: &str) -> Option<serde_json::Number> {
    match (text.parse::<i64>(), text.parse::<u64>()) {
        (Ok(whole), _) => Some(whole.into()),
        (_, Ok(whole)) => Some(whole.into()),
        _ => text.parse::<f64>().ok().and_then(serde_json::Number::from_f64),
    }
}

impl Elicitation {
    /// The form's fields, in the schema's order; a form with none asks only
    /// whether to go on.
    pub fn fields(&self) -> Result<Vec<FormField>> {
        if self.mode != "form" || self.requested_schema.kind != "object" {
            return Err(invalid("Unsupported harness question form"));
        }
        let schema = &self.requested_schema;
        if schema.required.iter().any(|id| !schema.properties.contains_key(id)) {
            return Err(invalid("The harness requires an unknown form field"));
        }
        let mut fields = Vec::new();
        for (id, property) in &schema.properties {
            let input = match property.kind.as_str() {
                "string" => {
                    let choices = property.choices.options()?;
                    if choices.is_empty() { FormInput::Text } else { FormInput::One { choices } }
                }
                "array" => {
                    let choices = property.items.as_ref().ok_or_else(|| invalid("Missing multi-select choices"))?.options()?;
                    if choices.is_empty() {
                        return Err(invalid("Unsupported free-text list in a harness question"));
                    }
                    FormInput::Many { choices, min: property.min_items, max: property.max_items }
                }
                "boolean" => FormInput::Boolean,
                "number" => FormInput::Number { integer: false, min: property.minimum, max: property.maximum },
                "integer" => FormInput::Number { integer: true, min: property.minimum, max: property.maximum },
                _ => return Err(invalid("Unsupported harness question field")),
            };
            let label = property.title.as_ref().or(property.description.as_ref()).unwrap_or(id).clone();
            let mut field = FormField { id: id.clone(), label, required: schema.required.contains(id), input, default: None };
            // A default the field could not take is not proposed.
            field.default = property.default.as_ref().and_then(|d| proposed(&field.input, d)).filter(|value| valid_form(std::slice::from_ref(&field), &[(id.clone(), value.clone())].into()));
            fields.push(field);
        }
        Ok(fields)
    }

    /// The request the person is shown.
    pub fn request(&self) -> Result<Request> {
        Ok(Request::Form { title: self.message.clone(), fields: self.fields()? })
    }

    /// MCP's answer to the form for `answer`, each value typed as the schema
    /// says; `None` for an answer that is not one to this form.
    pub fn reply(&self, answer: &Answer) -> Option<Value> {
        match answer {
            Answer::Form { values } => {
                let mut content = BTreeMap::new();
                for (id, value) in values {
                    let wire = match value {
                        FormValue::Text { value } => Value::String(value.clone()),
                        FormValue::One { id } => Value::String(id.clone()),
                        FormValue::Many { ids } => json!(ids),
                        FormValue::Boolean { value } => Value::Bool(*value),
                        FormValue::Number { value } => Value::Number(number(value)?),
                        FormValue::ManyWithText { .. } => return None,
                    };
                    content.insert(id.clone(), wire);
                }
                valid_form(&self.fields().ok()?, values).then(|| json!({"action": "accept", "content": content}))
            }
            Answer::Decline => Some(json!({"action": "decline"})),
            Answer::Cancel => Some(json!({"action": "cancel"})),
            Answer::Choice { .. } | Answer::Allow | Answer::AllowForSession | Answer::Answers { .. } => None,
        }
    }
}

#[cfg(test)]
#[path = "elicitation_tests.rs"]
mod tests;
