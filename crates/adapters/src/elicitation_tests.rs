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
        FormField { id: "a".into(), label: "Name".into(), required: true, input: FormInput::Text, default: None },
        FormField { id: "b".into(), label: "Size".into(), required: false, input: FormInput::One { choices: vec![choice("s", "Small"), choice("l", "l")] }, default: None },
        FormField { id: "c".into(), label: "c".into(), required: true, input: FormInput::Many { choices: vec![choice("x", "X")], min: 1, max: Some(2) }, default: None },
        FormField { id: "d".into(), label: "d".into(), required: false, input: FormInput::Text, default: None },
    ]);
}

#[test]
fn a_form_with_no_fields_asks_only_whether_to_go_on() {
    let asked = form(json!({"type": "object", "properties": {}}));
    assert_eq!(asked.request().unwrap(), Request::Form { title: "Pick.".into(), fields: vec![] });
    let typed = form(json!({"type": "object", "properties": {"n": {"type": "integer"}, "r": {"type": "number"}, "y": {"type": "boolean"}}}));
    let inputs: Vec<_> = typed.fields().unwrap().into_iter().map(|f| f.input).collect();
    assert_eq!(inputs, [FormInput::Number { integer: true, min: None, max: None }, FormInput::Number { integer: false, min: None, max: None }, FormInput::Boolean]);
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

#[test]
fn a_number_outside_its_bounds_is_refused() {
    let asked = form(json!({"type": "object", "required": ["n"], "properties": {"n": {"type": "integer", "minimum": 1, "maximum": 5}, "r": {"type": "number", "minimum": 0.5}}}));
    let inputs: Vec<_> = asked.fields().unwrap().into_iter().map(|f| f.input).collect();
    assert_eq!(inputs, [FormInput::Number { integer: true, min: Some(1.0), max: Some(5.0) }, FormInput::Number { integer: false, min: Some(0.5), max: None }]);
    let answer = |n: &str, r: Option<&str>| {
        let mut values = vec![("n".to_string(), FormValue::Number { value: n.into() })];
        values.extend(r.map(|r| ("r".to_string(), FormValue::Number { value: r.into() })));
        asked.reply(&Answer::Form { values: values.into_iter().collect() })
    };
    assert_eq!(answer("5", None), Some(json!({"action": "accept", "content": {"n": 5}})));
    assert_eq!(answer("1", Some("0.5")), Some(json!({"action": "accept", "content": {"n": 1, "r": 0.5}})));
    assert_eq!(answer("6", None), None, "above the maximum");
    assert_eq!(answer("0", None), None, "below the minimum");
    assert_eq!(answer("3", Some("0.25")), None, "below a number's minimum");
    assert_eq!(answer("3.0", None), None, "not a whole number");
    assert_eq!(answer("1e400", None), None, "not a number JSON can carry");
}

#[test]
fn a_default_the_field_can_take_is_proposed() {
    let asked = form(json!({"type": "object", "properties": {
        "name": {"type": "string", "default": "Ann"}, "ok": {"type": "boolean", "default": true}, "n": {"type": "integer", "minimum": 1, "default": 3},
        "r": {"type": "number", "default": 0.25}, "size": {"type": "string", "enum": ["s", "l"], "default": "l"},
        "tags": {"type": "array", "items": {"enum": ["a", "b"]}, "default": ["b"]},
        "low": {"type": "integer", "minimum": 1, "default": 0}, "odd": {"type": "string", "enum": ["s"], "default": "x"},
        "wrong": {"type": "boolean", "default": "yes"}, "none": {"type": "string"}}}));
    let defaults: std::collections::BTreeMap<_, _> = asked.fields().unwrap().into_iter().map(|f| (f.id, f.default)).collect();
    let expected = [
        ("low", None),
        ("n", Some(FormValue::Number { value: "3".into() })),
        ("name", Some(FormValue::Text { value: "Ann".into() })),
        ("none", None),
        ("odd", None),
        ("ok", Some(FormValue::Boolean { value: true })),
        ("r", Some(FormValue::Number { value: "0.25".into() })),
        ("size", Some(FormValue::One { id: "l".into() })),
        ("tags", Some(FormValue::Many { ids: vec!["b".into()] })),
        ("wrong", None),
    ];
    assert_eq!(defaults, expected.into_iter().map(|(id, v)| (id.to_string(), v)).collect());
}
