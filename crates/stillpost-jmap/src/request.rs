use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::CORE;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("invalid JSON: {0}")]
    Json(#[from] serde_json::Error),
    #[error("the response has no result for method call {0}")]
    MissingResponse(String),
    #[error("method call {id} failed: {kind}")]
    Method {
        id: String,
        kind: String,
        description: Option<String>,
    },
}

/// Identifies one method call within a request, to read its result or refer to it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CallId(String);

impl CallId {
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// A result reference (RFC 8620, section 3.7) to `path` in this call's result.
    /// Pass it as an argument whose name starts with `#`, such as `"#ids"`.
    pub fn reference(&self, method: &str, path: &str) -> Value {
        json!({ "resultOf": self.0, "name": method, "path": path })
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Invocation(String, Value, String);

/// A JMAP API request: the capabilities it uses and its method calls, in order.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Request {
    using: Vec<String>,
    method_calls: Vec<Invocation>,
}

impl Default for Request {
    fn default() -> Self {
        Self::new()
    }
}

impl Request {
    pub fn new() -> Self {
        Self {
            using: vec![CORE.to_owned()],
            method_calls: Vec::new(),
        }
    }

    pub fn using(&mut self, capability: &str) {
        if !self.using.iter().any(|c| c == capability) {
            self.using.push(capability.to_owned());
        }
    }

    pub fn call(&mut self, method: &str, arguments: Value) -> CallId {
        let id = CallId(format!("c{}", self.method_calls.len()));
        self.method_calls
            .push(Invocation(method.to_owned(), arguments, id.0.clone()));
        id
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string(self).expect("a request always serializes")
    }
}

/// A JMAP API response.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Response {
    method_responses: Vec<Invocation>,
    pub session_state: String,
}

#[derive(Deserialize)]
struct MethodError {
    #[serde(rename = "type")]
    kind: String,
    description: Option<String>,
}

impl Response {
    pub fn parse(json: &str) -> Result<Self, Error> {
        Ok(serde_json::from_str(json)?)
    }

    /// The result of one method call, or the method-level error the server returned for it.
    pub fn get<T: DeserializeOwned>(&self, call: &CallId) -> Result<T, Error> {
        let Invocation(name, arguments, _) = self
            .method_responses
            .iter()
            .find(|Invocation(_, _, id)| *id == call.0)
            .ok_or_else(|| Error::MissingResponse(call.0.clone()))?;

        if name == "error" {
            let error = MethodError::deserialize(arguments)?;
            return Err(Error::Method {
                id: call.0.clone(),
                kind: error.kind,
                description: error.description,
            });
        }
        Ok(T::deserialize(arguments)?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_calls_in_order_and_lists_each_capability_once() {
        let mut request = Request::new();
        let first = request.call("Core/echo", json!({ "hello": true }));
        let second = request.call("Core/echo", json!({}));
        request.using(CORE);
        request.using("urn:example:custom");

        assert_eq!((first.as_str(), second.as_str()), ("c0", "c1"));
        assert_eq!(
            serde_json::from_str::<Value>(&request.to_json()).unwrap(),
            json!({
                "using": [CORE, "urn:example:custom"],
                "methodCalls": [
                    ["Core/echo", { "hello": true }, "c0"],
                    ["Core/echo", {}, "c1"]
                ]
            })
        );
    }

    #[test]
    fn reports_a_method_error_and_a_missing_result() {
        let mut request = Request::new();
        let failed = request.call("Mailbox/get", json!({ "accountId": "nope" }));
        let missing = request.call("Mailbox/get", json!({}));
        let response = Response::parse(
            r#"{
                "methodResponses": [
                    ["error", { "type": "accountNotFound", "description": "no such account" }, "c0"]
                ],
                "sessionState": "75128aab4b1b"
            }"#,
        )
        .unwrap();

        let Err(Error::Method {
            kind, description, ..
        }) = response.get::<Value>(&failed)
        else {
            panic!("expected a method error");
        };
        assert_eq!(kind, "accountNotFound");
        assert_eq!(description.as_deref(), Some("no such account"));

        let Err(Error::MissingResponse(id)) = response.get::<Value>(&missing) else {
            panic!("expected a missing result");
        };
        assert_eq!(id, "c1");
    }
}
