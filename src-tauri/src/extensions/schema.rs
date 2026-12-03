//! The protocol schema (`extensions/schema/protocol.schema.json`) compiled into
//! the binary. Every message an extension sends, and every manifest, is checked
//! against it.

use parking_lot::Mutex;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::{Arc, OnceLock};

pub const SCHEMA_JSON: &str = include_str!("../../../extensions/schema/protocol.schema.json");

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    HostToExtension,
    ExtensionToHost,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Request,
    Notification,
}

#[derive(Debug, Clone)]
pub struct MethodSpec {
    pub direction: Direction,
    pub kind: Kind,
    pub params: String,
    pub result: Option<String>,
    pub capability: Option<String>,
}

pub struct Schema {
    root: Value,
    pub methods: HashMap<String, MethodSpec>,
    pub protocol_version: u64,
    validators: Mutex<HashMap<String, Arc<jsonschema::Validator>>>,
}

pub fn schema() -> &'static Schema {
    static S: OnceLock<Schema> = OnceLock::new();
    S.get_or_init(|| {
        let root: Value =
            serde_json::from_str(SCHEMA_JSON).expect("protocol.schema.json is valid JSON");
        let mut methods = HashMap::new();
        for (name, m) in root["x-methods"].as_object().expect("x-methods") {
            let s = |k: &str| m.get(k).and_then(Value::as_str).map(str::to_owned);
            methods.insert(
                name.clone(),
                MethodSpec {
                    direction: if s("direction").as_deref() == Some("host->extension") {
                        Direction::HostToExtension
                    } else {
                        Direction::ExtensionToHost
                    },
                    kind: if s("kind").as_deref() == Some("request") {
                        Kind::Request
                    } else {
                        Kind::Notification
                    },
                    params: s("params").expect("params def"),
                    result: s("result"),
                    capability: s("capability"),
                },
            );
        }
        let protocol_version = root["x-protocolVersion"].as_u64().unwrap_or(1);
        Schema {
            root,
            methods,
            protocol_version,
            validators: Mutex::new(HashMap::new()),
        }
    })
}

impl Schema {
    fn validator(&self, def: &str) -> Arc<jsonschema::Validator> {
        if let Some(v) = self.validators.lock().get(def) {
            return v.clone();
        }
        let doc = json!({
            "$schema": "https://json-schema.org/draft/2020-12/schema",
            "$defs": self.root["$defs"],
            "$ref": format!("#/$defs/{def}"),
        });
        let v = Arc::new(
            jsonschema::validator_for(&doc).unwrap_or_else(|e| panic!("schema def {def}: {e}")),
        );
        self.validators.lock().insert(def.to_owned(), v.clone());
        v
    }

    /// Validate `value` against `$defs/<def>`. Errors are human-readable,
    /// prefixed with the JSON pointer of the offending value.
    pub fn validate(&self, def: &str, value: &Value) -> Result<(), Vec<String>> {
        // `View` is a oneOf; its generic error ("not valid under any schema")
        // is useless, so validate against the concrete view type when we can.
        if let Some(view) = value.get("view")
            && let Some(concrete) = view_def(view)
        {
            let mut errs = collect(&self.validator(concrete), view, "/view");
            if errs.is_empty() {
                let mut rest = value.clone();
                rest["view"] = json!({"type": "detail", "markdown": ""});
                errs = collect(&self.validator(def), &rest, "");
            }
            return if errs.is_empty() { Ok(()) } else { Err(errs) };
        }
        let errs = collect(&self.validator(def), value, "");
        if errs.is_empty() { Ok(()) } else { Err(errs) }
    }
}

fn view_def(view: &Value) -> Option<&'static str> {
    match view.get("type")?.as_str()? {
        "list" => Some("ListView"),
        "detail" => Some("DetailView"),
        "form" => Some("FormView"),
        _ => None,
    }
}

fn collect(v: &jsonschema::Validator, value: &Value, prefix: &str) -> Vec<String> {
    v.iter_errors(value)
        .take(8)
        .map(|e| {
            let path = format!("{prefix}{}", e.instance_path());
            let path = if path.is_empty() {
                "/".to_owned()
            } else {
                path
            };
            format!("at {path}: {e}")
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn schema_compiles_and_lists_methods() {
        let s = schema();
        assert!(s.methods.contains_key("ui/render"));
        for m in s.methods.values() {
            s.validator(&m.params);
            if let Some(r) = &m.result {
                s.validator(r);
            }
        }
        s.validator("Manifest");
        s.validator("Message");
    }

    #[test]
    fn view_errors_point_at_the_field() {
        let s = schema();
        let bad = json!({"view": {"type": "list", "items": [{"id": "a", "titel": "x"}]}});
        let errs = s.validate("UiRenderParams", &bad).unwrap_err();
        assert!(errs.iter().any(|e| e.contains("/view/items/0")), "{errs:?}");
        let good = json!({"view": {"type": "list", "items": [{"id": "a", "title": "x",
            "actions": [{"id": "copy", "title": "Copy", "shortcut": {"key": "c", "modifiers": ["cmd"]}}]}]}});
        s.validate("UiRenderParams", &good).unwrap();
    }
}
