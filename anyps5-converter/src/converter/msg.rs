use serde_json::{json, Value};
use std::fmt;

#[derive(Debug, Clone, PartialEq)]
pub struct Msg(pub Value);

pub fn t(key: &str) -> Msg {
    Msg(json!({ "$t": key }))
}

pub fn tp(key: &str, params: Value) -> Msg {
    Msg(json!({ "$t": key, "p": params }))
}

pub fn plain(text: impl Into<String>) -> Msg {
    Msg(Value::String(text.into()))
}

impl Msg {
    pub fn prefixed(self, name: &str) -> Msg {
        tp("errorPrefixed", json!({ "name": name, "message": self.0 }))
    }

    pub fn key(&self) -> Option<&str> {
        self.0.get("$t").and_then(Value::as_str)
    }
}

impl fmt::Display for Msg {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.0 {
            Value::String(text) => f.write_str(text),
            other => write!(f, "{other}"),
        }
    }
}

impl From<std::io::Error> for Msg {
    fn from(error: std::io::Error) -> Self {
        plain(error.to_string())
    }
}

impl From<zip::result::ZipError> for Msg {
    fn from(error: zip::result::ZipError) -> Self {
        plain(error.to_string())
    }
}

pub type Result<T> = std::result::Result<T, Msg>;
