use super::*;

fn form(schema: Value) -> Elicitation {
    serde_json::from_value(json!({"mode": "form", "message": "Pick.", "requestedSchema": schema})).unwrap()
}

#[test]
fn each_schema_field_is_a_form_field_in_order() {
    let schema = json!({"type": "object", "required": ["a", "c"], "properties": {
        "a": {"type": "string", "title": "Name"},
        "b": {"type": "string", "description": "Size", "oneOf": [{"const": "s", "title": "Small"}], "enum": ["l"]},
        "c": {"type": "array", "items": {"anyOf": [{"const": "x", "title": "X"}]}, "minItems": 1, "maxItems": 2},
        "d": {"type": "string"},
    }});
    let fields = form(schema).fields().unwrap();
    let choice = |id: &str, label: &str| HarnessChoice { id: id.into(), label: label.into() };
    assert_eq!(fields, vec![
        FormField { id: "a".into(), label: "Name".into(), required: true, input: FormInput::Text },
        FormField { id: "b".into(), label: "Size".into(), required: false, input: FormInput::One { choices: vec![choice("s", "Small"), choice("l", "l")] } },
        FormField { id: "c".into(), label: "c".into(), required: true, input: FormInput::Many { choices: vec![choice("x", "X")], min: 1, max: Some(2) } },
        FormField { id: "d".into(), label: "d".into(), required: false, input: FormInput::Text },
    ]);
}

#[test]
fn a_form_with_no_fields_asks_only_whether_to_go_on() {
    let asked = form(json!({"type": "object", "properties": {}}));
    assert_eq!(asked.request().unwrap(), Request::Form { title: "Pick.".into(), fields: vec![] });
    let typed = form(json!({"type": "object", "properties": {"n": {"type": "integer"}, "r": {"type": "number"}, "y": {"type": "boolean"}}}));
    let inputs: Vec<_> = typed.fields().unwrap().into_iter().map(|f| f.input).collect();
    assert_eq!(inputs, [FormInput::Number { integer: true }, FormInput::Number { integer: false }, FormInput::Boolean]);
    let bare: Elicitation = serde_json::from_value(json!({"mode": "form", "message": "Go?", "requestedSchema": {"type": "object"}})).unwrap();
    assert!(bare.fields().unwrap().is_empty());
}

#[test]
fn forms_the_person_cannot_be_shown_are_refused() {
    let url: Elicitation = serde_json::from_value(json!({"mode": "url", "message": "m", "requestedSchema": {"type": "object"}})).unwrap();
    assert!(url.fields().is_err());
    for schema in [
        json!({"type": "string"}),
        json!({"type": "object", "required": ["x"], "properties": {}}),
        json!({"type": "object", "properties": {"x": {"type": "null"}}}),
        json!({"type": "object", "properties": {"x": {"type": "array"}}}),
        json!({"type": "object", "properties": {"x": {"type": "array", "items": {}}}}),
        json!({"type": "object", "properties": {"x": {"type": "string", "enum": ["a", "a"]}}}),
    ] {
        assert!(form(schema.clone()).request().is_err(), "{schema}");
    }
}

#[test]
fn the_persons_answer_is_given_back_as_it_is() {
    let asked = form(json!({"type": "object", "required": ["a"], "properties": {
        "a": {"type": "string"}, "b": {"type": "string", "enum": ["s"]}, "c": {"type": "array", "items": {"enum": ["x", "y"]}},
        "d": {"type": "boolean"}, "e": {"type": "integer"}, "f": {"type": "number"}}}));
    let values = [
        ("a".to_string(), FormValue::Text { value: "Ann".into() }),
        ("b".to_string(), FormValue::One { id: "s".into() }),
        ("c".to_string(), FormValue::Many { ids: vec!["x".into(), "y".into()] }),
        ("d".to_string(), FormValue::Boolean { value: false }),
        ("e".to_string(), FormValue::Number { value: "-4".into() }),
        ("f".to_string(), FormValue::Number { value: "1.5e2".into() }),
    ];
    let accepted = asked.reply(&Answer::Form { values: values.into() }).unwrap();
    assert_eq!(accepted, json!({"action": "accept", "content": {"a": "Ann", "b": "s", "c": ["x", "y"], "d": false, "e": -4, "f": 150.0}}));
    let only = [("a".to_string(), FormValue::Text { value: "Ann".into() })];
    assert_eq!(asked.reply(&Answer::Form { values: only.into() }), Some(json!({"action": "accept", "content": {"a": "Ann"}})));
    assert_eq!(asked.reply(&Answer::Form { values: Default::default() }), None, "a required field left out");
    let large = [("a".to_string(), FormValue::Text { value: "Ann".into() }), ("e".to_string(), FormValue::Number { value: "18446744073709551615".into() })];
    assert_eq!(asked.reply(&Answer::Form { values: large.into() }), Some(json!({"action": "accept", "content": {"a": "Ann", "e": 18446744073709551615u64}})), "the largest whole number");
    assert_eq!(asked.reply(&Answer::Decline), Some(json!({"action": "decline"})));
    assert_eq!(asked.reply(&Answer::Cancel), Some(json!({"action": "cancel"})));
    let mixed = [("a".to_string(), FormValue::Text { value: "Ann".into() }), ("c".to_string(), FormValue::ManyWithText { ids: vec!["x".into()], text: "z".into() })];
    assert_eq!(asked.reply(&Answer::Form { values: mixed.into() }), None);
    let unknown = [("a".to_string(), FormValue::Text { value: "Ann".into() }), ("z".to_string(), FormValue::Boolean { value: true })];
    assert_eq!(asked.reply(&Answer::Form { values: unknown.into() }), None, "a field the form does not have");
    for other in [Answer::Allow, Answer::AllowForSession, Answer::Choice { id: "a".into() }, Answer::Answers { answers: vec![] }] {
        assert_eq!(asked.reply(&other), None, "{other:?}");
    }
    let url: Elicitation = serde_json::from_value(json!({"mode": "url", "message": "m", "requestedSchema": {"type": "object"}})).unwrap();
    assert_eq!(url.reply(&Answer::Form { values: Default::default() }), None, "no form to answer");
}
