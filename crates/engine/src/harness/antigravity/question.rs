//! ACP form elicitation. A select returns the native schema const, and a
//! multi-select returns the array of consts. Optional fields can be absent.
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashSet};

use super::{TurnOutput, invalid};
use crate::{Answer, FormField, FormInput, FormValue, HarnessChoice, Request, Result};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Elicitation {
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
                    return Err(invalid("Antigravity sent duplicate question choices"));
                }
                Ok(HarnessChoice {
                    id: id.clone(),
                    label: label.clone(),
                })
            })
            .collect()
    }
}

impl Elicitation {
    fn fields(&self) -> Result<Vec<FormField>> {
        if self.mode != "form" || self.requested_schema.kind != "object" {
            return Err(invalid("Unsupported Antigravity question form"));
        }
        let schema = &self.requested_schema;
        if schema.required.iter().any(|id| !schema.properties.contains_key(id)) {
            return Err(invalid("Antigravity requires an unknown form field"));
        }
        let mut fields = Vec::new();
        for (id, property) in &schema.properties {
            let input = match property.kind.as_str() {
                "string" => {
                    let choices = property.choices.options()?;
                    if choices.is_empty() {
                        FormInput::Text
                    } else {
                        FormInput::One { choices }
                    }
                }
                "array" => {
                    let choices = property
                        .items
                        .as_ref()
                        .ok_or_else(|| invalid("Missing Antigravity multi-select choices"))?
                        .options()?;
                    if choices.is_empty() {
                        return Err(invalid("Unsupported free-text list in Antigravity question"));
                    }
                    FormInput::Many {
                        choices,
                        min: property.min_items,
                        max: property.max_items,
                    }
                }
                _ => return Err(invalid("Unsupported Antigravity question field")),
            };
            let label = property.title.as_ref().or(property.description.as_ref()).unwrap_or(id).clone();
            fields.push(FormField {
                id: id.clone(),
                label,
                required: schema.required.contains(id),
                input,
            });
        }
        if fields.is_empty() {
            return Err(invalid("Antigravity sent an empty question"));
        }
        Ok(fields)
    }

    pub async fn ask(self, out: TurnOutput) -> Result<Value> {
        let fields = self.fields()?;
        match out
            .ask(Request::Form {
                title: self.message,
                fields,
            })
            .await?
        {
            Answer::Form { values } => {
                let mut content = BTreeMap::new();
                for (id, value) in values {
                    let wire = match value {
                        FormValue::Text { value } => Value::String(value),
                        FormValue::One { id } => Value::String(id),
                        FormValue::Many { ids } => json!(ids),
                        FormValue::ManyWithText { .. } => return Err(invalid("Antigravity expects custom text in its own field.")),
                    };
                    content.insert(id, wire);
                }
                Ok(json!({"action":"accept","content":content}))
            }
            Answer::Decline => Ok(json!({"action":"decline"})),
            _ => Ok(json!({"action":"cancel"})),
        }
    }
}
