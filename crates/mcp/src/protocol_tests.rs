use super::*;

impl RpcError {
    pub(crate) fn refusal(&self) -> Option<Refusal> {
        self.refusal
    }
}

#[test]
fn a_response_is_encoded_to_exactly_its_length_or_refused() {
    let value = json!({"text": "x".repeat(100)});
    let exact = serde_json::to_vec(&value).unwrap().len();
    let bytes = encode(&value, exact).unwrap();
    assert_eq!((bytes.len(), bytes.capacity()), (exact, exact), "one buffer of its length");
    assert!(encode(&value, exact - 1).is_err());
    let mut measure = Measure { len: 0, limit: 4 };
    assert!(measure.write(b"abcd").is_ok() && measure.flush().is_ok());
    assert!(measure.write(b"e").is_err());
}
