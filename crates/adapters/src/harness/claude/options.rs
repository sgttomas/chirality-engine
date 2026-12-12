//! Model aliases and effort choices come from the CLI's initialize reply.
use super::{access::BYPASS, invalid, wire::Connection};
use crate::{HarnessChoice, HarnessOption, Result};
use serde::Deserialize;
use serde_json::{Value, json};

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ListedModel {
    value: String,
    display_name: String,
    resolved_model: Option<String>,
    #[serde(default)]
    supported_effort_levels: Vec<String>,
    #[serde(default)]
    supports_auto_mode: bool,
}

#[derive(Clone)]
pub(super) struct Options {
    models: Vec<ListedModel>,
    model: String,
    effort: Option<String>,
    mode: String,
    /// Whether Claude Code reported `mode`, rather than leaving it to be assumed.
    confirmed: bool,
    standard: bool,
    bypass_selected: bool,
}

fn choice(id: &str, label: &str) -> HarnessChoice {
    HarnessChoice {
        id: id.into(),
        label: label.into(),
    }
}
impl Options {
    pub fn new(reply: Value, policy: crate::ToolPolicy) -> Result<Self> {
        #[derive(Deserialize)]
        struct Initialized {
            models: Vec<ListedModel>,
            current_permission_mode: Option<String>,
        }
        let init: Initialized = serde_json::from_value(reply).map_err(|_| invalid("Claude Code did not supply its model list."))?;
        if init.current_permission_mode.as_deref() == Some(BYPASS) {
            return Err(invalid("Claude Code started in full access without a selection."));
        }
        let model = init
            .models
            .iter()
            .find(|m| m.value == "default")
            .or(init.models.first())
            .ok_or_else(|| invalid("Claude Code has no available models."))?
            .value
            .clone();
        Ok(Self {
            models: init.models,
            model,
            effort: None,
            standard: policy == crate::ToolPolicy::Standard,
            bypass_selected: false,
            confirmed: init.current_permission_mode.is_some(),
            mode: init.current_permission_mode.unwrap_or_else(|| "default".into()),
        })
    }
    pub fn full_access(&self) -> bool {
        self.mode == BYPASS && self.confirmed()
    }
    pub fn confirmed(&self) -> bool {
        self.confirmed && (self.mode != BYPASS || self.bypass_selected)
    }
    pub fn observe(&mut self, frame: &super::wire::Frame) {
        if let Some(mode) = &frame.permission_mode {
            self.bypass_selected &= mode == BYPASS;
            self.mode.clone_from(mode);
            self.confirmed = true;
        }
        if let Some(model) = frame.model.as_deref() {
            let matches = |m: &ListedModel| m.value == model || m.resolved_model.as_deref() == Some(model);
            // Several aliases can name the same model. Keep the selected alias
            // when the CLI reports its resolved model ID.
            if !self.models.iter().any(|m| m.value == self.model && matches(m))
                && let Some(actual) = self.models.iter().find(|m| matches(m))
            {
                self.model.clone_from(&actual.value);
            }
        }
        if let Some(effort) = &frame.effort
            && self
                .models
                .iter()
                .any(|m| m.value == self.model && m.supported_effort_levels.contains(effort))
        {
            self.effort = Some(effort.clone());
        }
    }

    pub fn view(&self) -> Vec<HarnessOption> {
        let mut options = vec![HarnessOption {
            id: "model".into(),
            label: "Model".into(),
            current: self.model.clone(),
            choices: self.models.iter().map(|m| choice(&m.value, &m.display_name)).collect(),
        }];
        if let Some(m) = self.models.iter().find(|m| m.value == self.model)
            && !m.supported_effort_levels.is_empty()
        {
            let mut choices = vec![choice("default", "Model default")];
            choices.extend(m.supported_effort_levels.iter().map(|e| choice(e, e)));
            options.push(HarnessOption {
                id: "effort".into(),
                label: "Effort".into(),
                current: self.effort.clone().unwrap_or_else(|| "default".into()),
                choices,
            });
        }
        let mut modes = vec![
            choice("default", "Manual"),
            choice("plan", "Plan"),
            choice("acceptEdits", "Accept edits"),
            choice("dontAsk", "Don’t ask"),
        ];
        if self
            .models
            .iter()
            .find(|m| m.value == self.model)
            .is_some_and(|m| m.supports_auto_mode)
        {
            modes.push(choice("auto", "Auto"));
        }
        if self.standard && (self.mode != BYPASS || self.bypass_selected) {
            modes.push(choice(BYPASS, "Full access"));
        }
        if self.mode != BYPASS && !modes.iter().any(|m| m.id == self.mode) {
            modes.push(choice(&self.mode, &self.mode));
        }
        options.push(HarnessOption {
            id: "permissionMode".into(),
            label: "Permission mode".into(),
            current: self.mode.clone(),
            choices: modes,
        });
        options
    }

    pub async fn set(&mut self, conn: &Connection, key: &str, value: &str) -> Result<()> {
        let option = self
            .view()
            .into_iter()
            .find(|o| o.id == key)
            .ok_or_else(|| invalid(format!("Claude Code does not offer {key}.")))?;
        if !option.choices.iter().any(|c| c.id == value) {
            return Err(invalid(format!("Claude Code does not offer that {}.", option.label)));
        }
        if option.current == value && (key != "permissionMode" || value != BYPASS || self.confirmed()) {
            return Ok(());
        }
        match key {
            "model" => {
                conn.control(json!({"subtype":"set_model","model":value}), None).await?;
                self.model = value.into();
                if let Some(level) = &self.effort
                    && !self
                        .models
                        .iter()
                        .find(|m| m.value == value)
                        .is_some_and(|m| m.supported_effort_levels.contains(level))
                {
                    conn.control(json!({"subtype":"apply_flag_settings","settings":{"effortLevel":null}}), None)
                        .await?;
                    self.effort = None;
                }
            }
            "effort" => {
                let effort = (value != "default").then_some(value);
                conn.control(json!({"subtype":"apply_flag_settings","settings":{"effortLevel":effort}}), None)
                    .await?;
                self.effort = effort.map(str::to_owned);
            }
            "permissionMode" => {
                self.bypass_selected = false;
                self.confirmed = false;
                let answer = conn.control(json!({"subtype":"set_permission_mode","mode":value}), None).await?;
                self.mode = answer["mode"]
                    .as_str()
                    .ok_or_else(|| invalid("Claude Code did not confirm its permission mode."))?
                    .to_owned();
                self.bypass_selected = value == BYPASS && self.mode == BYPASS;
                self.confirmed = true;
                if value == BYPASS && self.mode != BYPASS {
                    return Err(invalid("Claude Code did not take the selected permission mode."));
                }
            }
            _ => return Err(invalid("Unknown Claude Code option.")),
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ToolPolicy;

    #[test]
    fn bypass_is_an_explicit_standard_choice_and_an_unsolicited_report_is_no_grant() {
        for policy in [ToolPolicy::ApplicationCatalog, ToolPolicy::Standard] {
            let init = json!({"models":[{"value":"default","displayName":"Default"}],"current_permission_mode":"default"});
            let mut options = Options::new(init, policy).unwrap();
            let menu = options.view();
            let mode = menu.iter().find(|o| o.id == "permissionMode").unwrap();
            assert_eq!(mode.current, "default");
            assert_eq!(mode.choices.iter().any(|c| c.id == BYPASS), policy == ToolPolicy::Standard);
            assert!(options.confirmed());
            let status = json!({"type":"system","subtype":"status","permissionMode":BYPASS});
            options.observe(&serde_json::from_value(status).unwrap());
            assert!(!options.confirmed());
            assert!(!options.view().iter().flat_map(|o| &o.choices).any(|c| c.id == BYPASS));
            let unexpected = json!({"models":[{"value":"default","displayName":"Default"}],"current_permission_mode":BYPASS});
            assert!(Options::new(unexpected, policy).is_err());
        }
    }
}
