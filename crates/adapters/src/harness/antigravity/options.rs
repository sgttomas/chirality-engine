use serde::Deserialize;
use serde_json::{Value, json};

use super::invalid;
use crate::{HarnessChoice, HarnessOption, Result};

#[derive(Clone)]
pub(super) struct OptionSpec {
    pub view: HarnessOption,
    method: &'static str,
    boolean: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Config {
    id: String,
    name: String,
    current_value: Value,
    #[serde(rename = "type")]
    kind: String,
    #[serde(default)]
    options: Vec<Entry>,
}
#[derive(Deserialize)]
#[serde(untagged)]
enum Entry {
    Option(EntryValue),
    Group { options: Vec<EntryValue> },
}
#[derive(Deserialize)]
struct EntryValue {
    name: String,
    value: String,
}
impl From<EntryValue> for HarnessChoice {
    fn from(entry: EntryValue) -> Self {
        Self {
            id: entry.value,
            label: entry.name,
        }
    }
}

impl OptionSpec {
    pub fn request(&self, session: &str, value: &str) -> Result<(&'static str, Value)> {
        if !self.view.choices.iter().any(|v| v.id == value) {
            return Err(invalid(format!("{} is no longer available for {}.", value, self.view.label)));
        }
        let params = match self.method {
            "session/set_mode" => json!({"sessionId":session,"modeId":value}),
            "session/set_model" => json!({"sessionId":session,"modelId":value}),
            _ if self.boolean => {
                json!({"sessionId":session,"configId":self.view.id,"type":"boolean","value":value=="true"})
            }
            _ => json!({"sessionId":session,"configId":self.view.id,"value":value}),
        };
        Ok((self.method, params))
    }
}

pub(super) fn read(result: &Value) -> Result<Vec<OptionSpec>> {
    let mut parsed = Vec::new();
    if let Some(list) = result["configOptions"].as_array() {
        for value in list {
            if !matches!(value["type"].as_str(), Some("select" | "boolean")) {
                continue;
            }
            let c: Config = serde_json::from_value(value.clone()).map_err(|e| invalid(format!("Invalid ACP configuration: {e}")))?;
            let boolean = c.kind == "boolean";
            let (current, choices) = if boolean {
                let current = c
                    .current_value
                    .as_bool()
                    .ok_or_else(|| invalid("Invalid ACP boolean setting"))?
                    .to_string();
                (
                    current,
                    vec![
                        HarnessChoice {
                            id: "true".into(),
                            label: "On".into(),
                        },
                        HarnessChoice {
                            id: "false".into(),
                            label: "Off".into(),
                        },
                    ],
                )
            } else {
                let current = c.current_value.as_str().ok_or_else(|| invalid("Invalid ACP selection"))?.to_owned();
                let mut choices = Vec::new();
                for entry in c.options {
                    match entry {
                        Entry::Option(o) => choices.push(o.into()),
                        Entry::Group { options } => choices.extend(options.into_iter().map(HarnessChoice::from)),
                    }
                }
                (current, choices)
            };
            parsed.push(OptionSpec {
                view: HarnessOption {
                    id: c.id,
                    label: c.name,
                    current,
                    choices,
                },
                method: "session/set_config_option",
                boolean,
            });
        }
    }
    for (id, label, section, list, current, key, method) in [
        (
            "model",
            "Model",
            "models",
            "availableModels",
            "currentModelId",
            "modelId",
            "session/set_model",
        ),
        ("mode", "Mode", "modes", "availableModes", "currentModeId", "id", "session/set_mode"),
    ] {
        if parsed.iter().any(|o| o.view.id == id) {
            continue;
        }
        let data = &result[section];
        let Some(current) = data[current].as_str() else {
            continue;
        };
        let choices = data[list]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|v| {
                Some(HarnessChoice {
                    id: v[key].as_str()?.into(),
                    label: v["name"].as_str()?.into(),
                })
            })
            .collect();
        parsed.push(OptionSpec {
            view: HarnessOption {
                id: id.into(),
                label: label.into(),
                current: current.into(),
                choices,
            },
            method,
            boolean: false,
        });
    }
    Ok(parsed)
}
