//! How a scenario's step reaches the engine's public API, the same operations
//! on every harness: Codex's settings are chosen from its models, a session
//! harness's from its options. Nothing here is a scenario's: it is the one
//! place the suite knows harnesses apart.

use std::collections::BTreeMap;

use crate::Engine;
use crate::api::*;
use crate::testkit::CodexSettings;

use super::scenario::{Configure, Reply};

/// The settings a scenario's thread runs with, on any harness: Codex's
/// chosen with each turn, a session harness's chosen once for its session.
/// Every harness starts with the same access.
#[derive(Clone, Debug)]
pub enum Settings {
    Codex(TurnSettings),
    Native(TurnSettings),
}

/// The access every scenario's thread starts with.
pub const ACCESS: Access = Access::Ask;

impl Settings {
    /// What a message is sent with: a session harness's selections are its session's already.
    pub fn sent(&self) -> TurnSettings {
        match self {
            Settings::Codex(settings) => settings.clone(),
            Settings::Native(settings) => TurnSettings { access: settings.access, values: BTreeMap::new() },
        }
    }
}

/// The models Codex lists, from its state in the snapshot.
fn codex_models(engine: &Engine) -> Vec<Model> {
    engine.snapshot().harnesses.into_iter().find(|h| h.harness == Harness::Codex).expect("Codex is in the snapshot").models
}

/// Codex's settings for a turn: its default model, unless another is chosen.
pub fn codex_default(engine: &Engine) -> TurnSettings {
    let models = codex_models(engine);
    let model = models.iter().find(|m| m.is_default).or(models.first()).expect("Codex lists its models");
    CodexSettings { model: model.id.clone(), effort: model.default_effort.clone(), access: ACCESS }.told()
}

pub fn default_settings(harness: Harness, engine: &Engine) -> Settings {
    match harness {
        Harness::Codex => Settings::Codex(codex_default(engine)),
        _ => Settings::Native(TurnSettings { access: ACCESS, values: BTreeMap::new() }),
    }
}

/// The options offered before any choice, and once `configure` has made its choices.
pub struct Configured {
    pub settings: Settings,
    pub offered: Option<Vec<HarnessOption>>,
    pub chosen: Option<Vec<HarnessOption>>,
}

fn another<'a>(current: &str, choices: &'a [HarnessChoice]) -> Option<&'a HarnessChoice> {
    choices.iter().find(|c| c.id != current)
}

/// An option besides the model with a choice to make, not one that changes what the harness may do.
fn setting(options: &[HarnessOption]) -> Option<&HarnessOption> {
    options.iter().find(|o| o.id != "model" && o.choices.len() > 1 && !o.id.to_lowercase().contains("permission") && !o.id.to_lowercase().contains("mode"))
}

pub async fn configure(harness: Harness, engine: &Engine, project: &ProjectId, how: &Configure) -> Configured {
    if harness == Harness::Codex {
        let Configure::Another(names) = how else { panic!("Codex is configured by its models, not named options") };
        let models = codex_models(engine);
        let mut model = models.iter().find(|m| m.is_default).expect("a default model").clone();
        if names.iter().any(|n| n == "model") {
            model = models.iter().find(|m| m.id != model.id && m.efforts.len() > 1).expect("another model").clone();
        }
        let mut effort = model.default_effort.clone();
        if names.iter().any(|n| n == "setting") {
            effort = model.efforts.iter().find(|e| Some(*e) != model.default_effort.as_ref()).cloned();
        }
        let settings = CodexSettings { model: model.id, effort, access: ACCESS }.told();
        return Configured { settings: Settings::Codex(settings), offered: None, chosen: None };
    }
    let offered = engine.harness_options(project, harness, None, None).await.expect("the harness offers its options");
    let mut values = BTreeMap::new();
    let mut options = offered.clone();
    let steps: Vec<(String, Option<String>)> = match how {
        Configure::Another(names) => names.iter().map(|n| (n.clone(), None)).collect(),
        // The model first: its choice can change what the others offer.
        Configure::Set(set) => {
            let mut steps: Vec<_> = set.iter().map(|(k, v)| (k.clone(), Some(v.clone()))).collect();
            steps.sort_by_key(|(k, _)| k != "model");
            steps
        }
    };
    for (name, value) in steps {
        let option = match name.as_str() {
            "setting" if value.is_none() => setting(&options),
            id => options.iter().find(|o| o.id == id),
        };
        let option = option.unwrap_or_else(|| panic!("{harness:?} offers no {name} option: {options:?}"));
        let value = value.unwrap_or_else(|| another(&option.current, &option.choices).expect("another choice").id.clone());
        values.insert(option.id.clone(), value.clone());
        options = engine.harness_options(project, harness, None, Some(TurnSettings { access: Access::Unknown, values: values.clone() })).await.expect("the choice is taken");
        let now = options.iter().find(|o| values.contains_key(&o.id) && o.current != values[&o.id]);
        assert!(now.is_none(), "{harness:?} did not take {values:?}: {options:?}");
    }
    Configured { settings: Settings::Native(TurnSettings { access: ACCESS, values }), offered: Some(offered), chosen: Some(options) }
}

/// Starts a thread on `harness` through the one start every harness takes, with its access.
pub async fn start(harness: Harness, engine: &Engine, project: &ProjectId, message: Message, settings: &Settings) -> Result<ThreadId> {
    let (Settings::Codex(settings) | Settings::Native(settings)) = settings;
    assert_eq!(settings.access, ACCESS, "every harness starts with an access level");
    engine.start_thread(project, harness, message, settings.clone()).await
}

/// Sends to a thread through the one send every harness takes.
pub async fn send(engine: &Engine, thread: &ThreadId, message: Message, settings: &Settings) -> Result<()> {
    engine.send(thread, message, settings.sent()).await
}

/// Whether the thread kept the settings it was given.
pub fn kept(summary: &ThreadSummary, settings: &Settings) -> bool {
    match settings {
        Settings::Codex(settings) => summary.settings.as_ref() == Some(settings),
        Settings::Native(settings) => summary.settings.as_ref().is_some_and(|kept| settings.values.iter().all(|(k, v)| kept.values.get(k) == Some(v))),
    }
}

/// Whether `request` asks the person to allow something the harness is to do.
pub fn is_approval(request: &Request) -> bool {
    matches!(request, Request::Choice { .. } | Request::Command { .. } | Request::FileChange { .. } | Request::Permissions { .. })
}

/// The answer that allows it once.
pub fn allow(request: &Request) -> Answer {
    match request {
        Request::Choice { options, .. } => {
            let once = options.iter().find(|o| o.id == "allow" || o.label == "Allow" || o.id.starts_with("allow_once")).or(options.first()).expect("a choice");
            Answer::Choice { id: once.id.clone() }
        }
        _ => Answer::Allow,
    }
}

/// Whether a choice labelled `label` offers `wanted`: a harness may add the choice's description.
pub fn offers(label: &str, wanted: &str) -> bool {
    label == wanted || label.strip_prefix(wanted).is_some_and(|rest| rest.starts_with(" — "))
}

/// The question's text and offered labels, as `request` asks them.
pub fn questions(request: &Request) -> Vec<(String, Vec<String>)> {
    match request {
        Request::Question { questions } => questions.iter().map(|q| (q.text.clone(), q.options.clone())).collect(),
        Request::Form { fields, .. } => fields
            .iter()
            .filter_map(|f| match &f.input {
                FormInput::One { choices } | FormInput::Many { choices, .. } | FormInput::OneOrText { choices } | FormInput::ManyOrText { choices } => Some((f.label.clone(), choices.iter().map(|c| c.label.clone()).collect())),
                FormInput::Text | FormInput::Boolean | FormInput::Number { .. } => None,
            })
            .collect(),
        _ => Vec::new(),
    }
}

/// The answer giving each reply to its question.
pub fn answer(request: &Request, replies: &[Reply]) -> Answer {
    match request {
        Request::Question { questions } => Answer::Answers {
            answers: replies
                .iter()
                .map(|r| {
                    let q = questions.iter().find(|q| q.text == r.question).unwrap_or_else(|| panic!("no question {}", r.question));
                    (q.id.clone(), r.choose.first().cloned().or(r.text.clone()).unwrap_or_default())
                })
                .collect(),
        },
        Request::Form { fields, .. } => {
            let mut values = BTreeMap::new();
            for reply in replies {
                let at = fields.iter().position(|f| f.label == reply.question).unwrap_or_else(|| panic!("no question {}", reply.question));
                let field = &fields[at];
                let ids = |choices: &[HarnessChoice]| reply.choose.iter().map(|label| choices.iter().find(|c| offers(&c.label, label)).expect("an offered choice").id.clone()).collect::<Vec<_>>();
                let (value, text_taken) = match &field.input {
                    FormInput::One { choices } | FormInput::OneOrText { choices } if !reply.choose.is_empty() => (Some(FormValue::One { id: ids(choices).remove(0) }), false),
                    FormInput::OneOrText { .. } => (reply.text.clone().map(|value| FormValue::Text { value }), true),
                    FormInput::Many { choices, .. } if !reply.choose.is_empty() => (Some(FormValue::Many { ids: ids(choices) }), false),
                    FormInput::ManyOrText { choices } => match &reply.text {
                        Some(text) => (Some(FormValue::ManyWithText { ids: ids(choices), text: text.clone() }), true),
                        None => (Some(FormValue::Many { ids: ids(choices) }), false),
                    },
                    _ => (None, false),
                };
                if let Some(value) = value {
                    values.insert(field.id.clone(), value);
                }
                // A question whose own answer is a separate field: the text field that follows it.
                if let (Some(text), false) = (&reply.text, text_taken) {
                    let other = fields[at + 1..].iter().find(|f| f.input == FormInput::Text).expect("a field for the person's own answer");
                    values.insert(other.id.clone(), FormValue::Text { value: text.clone() });
                }
            }
            Answer::Form { values }
        }
        other => panic!("not a question: {other:?}"),
    }
}

/// The harness started in place of `harness` for a thread that cannot start: the next one.
pub fn elsewhere(harness: Harness) -> Harness {
    let all = Harness::ALL;
    all[(all.iter().position(|h| *h == harness).unwrap() + 1) % all.len()]
}

/// Starts a thread on `other`, which cannot start: whether it failed.
pub async fn fails_elsewhere(engine: &Engine, project: &ProjectId, other: Harness, message: Message) -> bool {
    engine.start_thread(project, other, message, TurnSettings { access: ACCESS, values: BTreeMap::new() }).await.is_err()
}
