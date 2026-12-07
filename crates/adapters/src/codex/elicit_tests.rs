use super::*;

/// Codex 0.174.0's approval of an MCP tool call, as it sends it.
fn tool_call(persist: Value) -> Value {
    json!({"threadId": "t", "turnId": "u", "serverName": "estimate", "mode": "form",
        "_meta": {"codex_approval_kind": "mcp_tool_call", "persist": persist, "tool_name": "check", "tool_params": {"total": 3}},
        "message": "Allow the estimate MCP server to run tool \"check\"?", "requestedSchema": {"type": "object", "properties": {}}})
}

#[test]
fn a_tool_call_approval_offers_every_answer_codex_does() {
    let asked = tool_call(json!(["session", "always"]));
    let ids = |request: Request| match request {
        Request::Choice { options, detail, .. } => (options.into_iter().map(|o| o.id).collect::<Vec<_>>(), detail),
        other => panic!("{other:?}"),
    };
    assert_eq!(ids(request(&asked).unwrap()), (vec!["accept".into(), "session".into(), "always".into(), "decline".into()], Some(r#"{"total":3}"#.into())));
    assert_eq!(ids(request(&tool_call(json!([]))).unwrap()).0, ["accept", "decline"], "only the lasting approvals Codex offers");
    let mut bare = tool_call(json!(["session"]));
    bare["_meta"]["tool_params"] = json!({});
    assert_eq!(ids(request(&bare).unwrap()), (vec!["accept".into(), "session".into(), "decline".into()], None));
}

#[test]
fn the_persons_choice_reaches_codex_as_it_is() {
    let asked = tool_call(json!(["session", "always"]));
    let accepted = json!({"action": "accept", "content": {}});
    let lasting = |persist: &str| json!({"action": "accept", "content": {}, "_meta": {"persist": persist}});
    let choice = |id: &str| Answer::Choice { id: id.into() };
    assert_eq!(reply(&asked, &choice("accept")), Some((accepted.clone(), false)));
    assert_eq!(reply(&asked, &Answer::Allow), Some((accepted, false)));
    assert_eq!(reply(&asked, &choice("session")), Some((lasting("session"), false)));
    assert_eq!(reply(&asked, &Answer::AllowForSession), Some((lasting("session"), false)));
    assert_eq!(reply(&asked, &choice("always")), Some((lasting("always"), false)));
    assert_eq!(reply(&asked, &choice("decline")), Some((json!({"action": "decline"}), false)));
    assert_eq!(reply(&asked, &Answer::Decline), Some((json!({"action": "decline"}), false)));
    assert_eq!(reply(&asked, &Answer::Cancel), Some((json!({"action": "cancel"}), true)), "Cancel stops the turn");
    let once = tool_call(json!([]));
    assert_eq!(reply(&once, &Answer::AllowForSession), None, "a lasting approval Codex does not offer");
    assert_eq!(reply(&once, &choice("always")), None);
    assert_eq!(reply(&asked, &Answer::Form { values: Default::default() }), None);
}

#[test]
fn a_url_codex_asks_the_person_to_open_reaches_them() {
    let asked = json!({"threadId": "t", "serverName": "s", "mode": "url", "elicitationId": "e", "message": "Sign in to the service", "url": "https://example.com/auth"});
    let shown = request(&asked).unwrap();
    assert_eq!(shown, Request::Url { title: "Sign in to the service".into(), url: "https://example.com/auth".into() });
    assert_eq!(reply(&asked, &Answer::Choice { id: "accept".into() }), Some((json!({"action": "accept"}), false)));
    assert_eq!(reply(&asked, &Answer::Allow), Some((json!({"action": "accept"}), false)));
    assert_eq!(reply(&asked, &Answer::Decline), Some((json!({"action": "decline"}), false)));
    assert_eq!(reply(&asked, &Answer::Cancel), Some((json!({"action": "cancel"}), true)));
    assert_eq!(reply(&asked, &Answer::Choice { id: "always".into() }), None);
    assert!(request(&json!({"mode": "url", "message": "m"})).is_none(), "a URL request with no URL");
    assert!(request(&json!({"mode": "url", "url": "https://example.com"})).is_none(), "nor with no message");
}

#[test]
fn a_form_of_every_field_type_codex_sends_reaches_the_person_and_its_answer_is_typed() {
    let asked = json!({"threadId": "t", "serverName": "s", "mode": "form", "message": "Settings",
        "requestedSchema": {"type": "object", "required": ["count", "ok"], "properties": {
            "count": {"type": "integer", "title": "Count"}, "ratio": {"type": "number"}, "ok": {"type": "boolean"},
            "name": {"type": "string"}, "size": {"type": "string", "enum": ["s", "l"]},
            "tags": {"type": "array", "items": {"anyOf": [{"const": "a", "title": "A"}]}}}}});
    let Request::Form { fields, .. } = request(&asked).unwrap() else { panic!("a form") };
    let inputs: Vec<_> = fields.iter().map(|f| (f.id.as_str(), f.input.clone())).collect();
    assert!(inputs.contains(&("count", FormInput::Number { integer: true, min: None, max: None })) && inputs.contains(&("ratio", FormInput::Number { integer: false, min: None, max: None })) && inputs.contains(&("ok", FormInput::Boolean)));
    let values = [
        ("count".to_string(), FormValue::Number { value: "3".into() }),
        ("ratio".to_string(), FormValue::Number { value: "0.25".into() }),
        ("ok".to_string(), FormValue::Boolean { value: true }),
        ("size".to_string(), FormValue::One { id: "l".into() }),
        ("tags".to_string(), FormValue::Many { ids: vec!["a".into()] }),
    ];
    let content = json!({"count": 3, "ratio": 0.25, "ok": true, "size": "l", "tags": ["a"]});
    assert_eq!(reply(&asked, &Answer::Form { values: values.clone().into() }), Some((json!({"action": "accept", "content": content}), false)));
    let mut fraction: std::collections::BTreeMap<_, _> = values.clone().into();
    fraction.insert("count".into(), FormValue::Number { value: "2.5".into() });
    assert_eq!(reply(&asked, &Answer::Form { values: fraction }), None, "an integer field takes a whole number");
    let mut words: std::collections::BTreeMap<_, _> = values.into();
    words.insert("ratio".into(), FormValue::Number { value: "a quarter".into() });
    assert_eq!(reply(&asked, &Answer::Form { values: words }), None, "a number field takes a number");
    assert_eq!(reply(&asked, &Answer::Decline), Some((json!({"action": "decline"}), false)));
    assert_eq!(reply(&asked, &Answer::Allow), None);
    assert!(request(&json!({"mode": "openai/userVerification", "message": "m"})).is_none(), "a kind the person cannot be shown");
}

/// A number goes to Codex as the person wrote it: no digit of it is lost or changed on the wire.
#[test]
fn a_number_reaches_codex_with_every_digit_the_person_wrote() {
    let asked = json!({"threadId": "t", "serverName": "s", "mode": "form", "message": "Ratio",
        "requestedSchema": {"type": "object", "properties": {"ratio": {"type": "number"}, "count": {"type": "integer"}}}});
    let values = [("ratio".to_string(), FormValue::Number { value: "1.1000000000000005".into() }), ("count".to_string(), FormValue::Number { value: "9007199254740993".into() })];
    let (sent, _) = reply(&asked, &Answer::Form { values: values.into() }).unwrap();
    let wire = sent.to_string();
    assert!(wire.contains(r#""ratio":1.1000000000000005"#) && wire.contains(r#""count":9007199254740993"#), "{wire}");
}

/// The interface's tests (`packages/ui`) show these requests as the engine makes them from Codex's.
#[test]
fn the_interface_is_tested_with_the_requests_the_engine_makes() {
    let url = json!({"threadId": "t", "serverName": "s", "mode": "url", "elicitationId": "e", "message": "Sign in to the service", "url": "https://example.com/auth"});
    let form = json!({"threadId": "t", "serverName": "s", "mode": "form", "message": "Settings", "requestedSchema": {"type": "object", "required": ["count"], "properties": {
        "count": {"type": "integer", "title": "Count", "minimum": 1, "maximum": 5},
        "name": {"type": "string", "title": "Name", "default": "Ann"},
        "notify": {"type": "boolean", "title": "Notify", "default": true},
        "ratio": {"type": "number", "title": "Ratio", "default": 0.25}}}});
    let made = json!({"url": request(&url).unwrap(), "form": request(&form).unwrap()});
    let kept: Value = serde_json::from_str(include_str!("elicit_requests.json")).unwrap();
    assert_eq!(kept, made, "elicit_requests.json is now:\n{made:#}");
}
