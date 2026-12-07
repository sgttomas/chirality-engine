//! A Codex turn's settings, read from and told as the settings every harness
//! shares: Codex's model and reasoning level are its selections `model` and
//! `effort`, offered as options from the models Codex lists.

use std::collections::BTreeMap;

use crate::api::*;

const MODEL: &str = "model";
const EFFORT: &str = "effort";

/// What a Codex turn runs with.
#[derive(Clone, Debug, PartialEq)]
pub struct CodexSettings {
    /// Empty for Codex's own default.
    pub model: String,
    pub effort: Option<Effort>,
    pub access: Access,
}

impl CodexSettings {
    /// The selections `settings` makes, and its access.
    pub fn of(settings: &TurnSettings) -> CodexSettings {
        CodexSettings { model: settings.value(MODEL).unwrap_or_default().into(), effort: settings.value(EFFORT).map(|e| Effort(e.into())), access: settings.access }
    }

    /// The settings as every harness tells them.
    pub fn told(&self) -> TurnSettings {
        let mut values = BTreeMap::from([(MODEL.to_string(), self.model.clone())]);
        values.extend(self.effort.as_ref().map(|e| (EFFORT.to_string(), e.0.clone())));
        TurnSettings { access: self.access, values }
    }
}

/// Codex's models, and the chosen model's reasoning levels, as options: the
/// model `chosen` names where Codex lists it, else its default; the level
/// `chosen` names where that model takes it, else the model's default.
pub(crate) fn options(models: &[Model], chosen: Option<&TurnSettings>) -> Vec<HarnessOption> {
    let named = |id: &str| chosen.and_then(|c| c.value(id));
    let Some(model) = models.iter().find(|m| named(MODEL) == Some(m.id.as_str())).or_else(|| models.iter().find(|m| m.is_default)).or(models.first()) else {
        return Vec::new();
    };
    let choice = |id: &str, label: &str| HarnessChoice { id: id.into(), label: label.into() };
    let mut options = vec![HarnessOption { id: MODEL.into(), label: "Model".into(), current: model.id.clone(), choices: models.iter().map(|m| choice(&m.id, &m.name)).collect() }];
    let effort = model.efforts.iter().find(|e| named(EFFORT) == Some(e.0.as_str())).or(model.default_effort.as_ref()).or(model.efforts.first());
    if let Some(effort) = effort {
        let choices = model.efforts.iter().map(|e| choice(&e.0, &e.0)).collect();
        options.push(HarnessOption { id: EFFORT.into(), label: "Reasoning".into(), current: effort.0.clone(), choices });
    }
    options
}

#[cfg(test)]
mod tests {
    use super::*;

    fn model(id: &str, efforts: &[&str], is_default: bool) -> Model {
        let efforts: Vec<Effort> = efforts.iter().map(|e| Effort(e.to_string())).collect();
        Model { id: id.into(), name: id.to_uppercase(), default_effort: efforts.last().cloned(), efforts, is_default }
    }

    fn chosen(values: &[(&str, &str)]) -> TurnSettings {
        TurnSettings { access: Access::Ask, values: values.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect() }
    }

    #[test]
    fn settings_are_read_from_and_told_as_the_shared_selections() {
        let codex = CodexSettings { model: "m".into(), effort: Some(Effort("high".into())), access: Access::FullAccess };
        assert_eq!(CodexSettings::of(&codex.told()), codex);
        let told = CodexSettings { effort: None, ..codex }.told();
        assert_eq!((told.value(MODEL), told.value(EFFORT)), (Some("m"), None));
        assert_eq!(CodexSettings::of(&chosen(&[])), CodexSettings { model: String::new(), effort: None, access: Access::Ask }, "no model is Codex's default");
    }

    #[test]
    fn options_offer_the_listed_models_and_the_chosen_models_levels() {
        let models = [model("a", &["low"], false), model("b", &["low", "high"], true), model("c", &[], false)];
        let current = |options: Vec<HarnessOption>| options.into_iter().map(|o| (o.id, o.current, o.choices.len())).collect::<Vec<_>>();
        let pair = |id: &str, current: &str, n| (id.to_string(), current.to_string(), n);
        assert_eq!(current(options(&models, None)), [pair(MODEL, "b", 3), pair(EFFORT, "high", 2)], "the default model at its default level");
        assert_eq!(current(options(&models, Some(&chosen(&[(MODEL, "a"), (EFFORT, "high")])))), [pair(MODEL, "a", 3), pair(EFFORT, "low", 1)], "a level the model does not take gives its default");
        assert_eq!(current(options(&models, Some(&chosen(&[(MODEL, "b"), (EFFORT, "low")])))), [pair(MODEL, "b", 3), pair(EFFORT, "low", 2)]);
        assert_eq!(current(options(&models, Some(&chosen(&[(MODEL, "c")])))), [pair(MODEL, "c", 3)], "a model with no levels offers none");
        assert_eq!(current(options(&models[..1], Some(&chosen(&[(MODEL, "gone")])))), [pair(MODEL, "a", 1), pair(EFFORT, "low", 1)], "with no default, the first");
        let no_default = Model { default_effort: None, ..model("d", &["low", "high"], false) };
        assert_eq!(current(options(&[no_default], None)), [pair(MODEL, "d", 1), pair(EFFORT, "low", 2)], "with no default level, the first");
        assert!(options(&[], None).is_empty(), "none before Codex lists its models");
        assert_eq!(options(&models, None)[0].choices[1], HarnessChoice { id: "b".into(), label: "B".into() });
    }
}
