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
        json!({"type": "object", "properties": {"x": {"type": "number"}}}),
        json!({"type": "object", "properties": {"x": {"type": "array"}}}),
        json!({"type": "object", "properties": {"x": {"type": "array", "items": {}}}}),
        json!({"type": "object", "properties": {"x": {"type": "string", "enum": ["a", "a"]}}}),
    ] {
        assert!(form(schema.clone()).request().is_err(), "{schema}");
    }
}

#[test]
fn the_persons_answer_is_given_back_as_it_is() {
    let values = [
        ("a".to_string(), FormValue::Text { value: "Ann".into() }),
        ("b".to_string(), FormValue::One { id: "s".into() }),
        ("c".to_string(), FormValue::Many { ids: vec!["x".into(), "y".into()] }),
    ];
    let accepted = reply(&Answer::Form { values: values.into() }).unwrap();
    assert_eq!(accepted, json!({"action": "accept", "content": {"a": "Ann", "b": "s", "c": ["x", "y"]}}));
    assert_eq!(reply(&Answer::Form { values: Default::default() }), Some(json!({"action": "accept", "content": {}})));
    assert_eq!(reply(&Answer::Decline), Some(json!({"action": "decline"})));
    assert_eq!(reply(&Answer::Cancel), Some(json!({"action": "cancel"})));
    let mixed = [("c".to_string(), FormValue::ManyWithText { ids: vec!["x".into()], text: "z".into() })];
    assert_eq!(reply(&Answer::Form { values: mixed.into() }), None);
    for other in [Answer::Allow, Answer::AllowForSession, Answer::Choice { id: "a".into() }, Answer::Answers { answers: vec![] }] {
        assert_eq!(reply(&other), None, "{other:?}");
    }
}
