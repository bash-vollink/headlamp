//! A minimal client for OpenAI-compatible APIs: `GET {base}/models` and
//! `POST {base}/chat/completions` (streaming SSE, or a plain JSON reply from
//! servers that ignore `stream`). Nothing vendor-specific.

use serde_json::{Value, json};
use std::io::{BufRead, BufReader};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

#[derive(Debug, Clone)]
pub struct Endpoint {
    /// e.g. "https://api.example.com/v1" (no trailing slash needed).
    pub base_url: String,
    pub api_key: String,
    pub headers: Vec<(String, String)>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AiError {
    /// 401/403: the key is missing, wrong or lacks access.
    BadKey(String),
    /// 404 that mentions the model, or a model error from the server.
    ModelNotFound(String),
    /// 404 on the endpoint itself: the base URL is probably wrong.
    BadUrl(String),
    /// DNS, TLS, refused connection, timeout.
    Network(String),
    /// Anything else the server said.
    Server(u16, String),
    /// The response wasn't what an OpenAI-compatible API returns.
    Protocol(String),
    Cancelled,
}

impl std::fmt::Display for AiError {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        match self {
            AiError::BadKey(m) => write!(
                f,
                "The API key was rejected ({m}). Check the key in the provider settings."
            ),
            AiError::ModelNotFound(m) => write!(
                f,
                "Model not found: {m}. Pick another model (⌘M) or fix the provider's default model."
            ),
            AiError::BadUrl(u) => write!(
                f,
                "Nothing at {u}. Check the base URL; it usually ends in /v1."
            ),
            AiError::Network(m) => write!(f, "Couldn't reach the server: {m}"),
            AiError::Server(code, m) => write!(f, "The server returned {code}: {m}"),
            AiError::Protocol(m) => write!(f, "Unexpected response: {m}"),
            AiError::Cancelled => write!(f, "Stopped"),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Message {
    pub role: String,
    pub content: String,
}

fn url(base: &str, path: &str) -> String {
    format!("{}/{}", base.trim().trim_end_matches('/'), path)
}

fn agent(read_timeout: Duration) -> ureq::Agent {
    ureq::Agent::config_builder()
        .http_status_as_error(false)
        .timeout_connect(Some(Duration::from_secs(10)))
        .timeout_recv_response(Some(Duration::from_secs(60)))
        .timeout_recv_body(Some(read_timeout))
        .user_agent("Headlamp")
        .build()
        .into()
}

/// The `error.message` of an OpenAI-style error body, or the body itself (trimmed).
fn error_message(body: &str) -> String {
    serde_json::from_str::<Value>(body)
        .ok()
        .and_then(|v| {
            v.pointer("/error/message")
                .or_else(|| v.get("message"))
                .or_else(|| v.get("detail"))
                .or_else(|| v.get("error"))
                .and_then(|m| m.as_str().map(str::to_owned))
        })
        .unwrap_or_else(|| {
            let t = body.trim();
            if t.starts_with('<') {
                "an HTML page".into()
            } else {
                t.chars().take(200).collect()
            }
        })
}

fn classify(status: u16, body: &str, endpoint_url: &str) -> AiError {
    let msg = error_message(body);
    let lower = msg.to_lowercase();
    match status {
        401 | 403 => AiError::BadKey(if msg.is_empty() {
            format!("HTTP {status}")
        } else {
            msg
        }),
        404 if lower.contains("model") => AiError::ModelNotFound(msg),
        404 => AiError::BadUrl(endpoint_url.to_owned()),
        400 | 422
            if lower.contains("model")
                && (lower.contains("not found")
                    || lower.contains("does not exist")
                    || lower.contains("invalid model")
                    || lower.contains("unknown model")) =>
        {
            AiError::ModelNotFound(msg)
        }
        _ => AiError::Server(status, msg),
    }
}

fn net_error(e: ureq::Error) -> AiError {
    AiError::Network(match e {
        ureq::Error::Timeout(_) => "timed out".into(),
        ureq::Error::HostNotFound => "host not found".into(),
        ureq::Error::ConnectionFailed => "connection refused".into(),
        ureq::Error::BadUri(u) => format!("bad URL {u}"),
        other => other.to_string(),
    })
}

fn request(
    ep: &Endpoint,
    req: ureq::RequestBuilder<ureq::typestate::WithBody>,
) -> ureq::RequestBuilder<ureq::typestate::WithBody> {
    let mut req = req;
    if !ep.api_key.is_empty() {
        req = req.header("Authorization", &format!("Bearer {}", ep.api_key));
    }
    for (k, v) in &ep.headers {
        req = req.header(k, v);
    }
    req
}

/// Model ids from `GET {base}/models`, sorted.
pub fn list_models(ep: &Endpoint) -> Result<Vec<String>, AiError> {
    let u = url(&ep.base_url, "models");
    let mut req = agent(Duration::from_secs(30)).get(&u);
    if !ep.api_key.is_empty() {
        req = req.header("Authorization", &format!("Bearer {}", ep.api_key));
    }
    for (k, v) in &ep.headers {
        req = req.header(k, v);
    }
    let mut resp = req.call().map_err(net_error)?;
    let status = resp.status().as_u16();
    let body = resp.body_mut().read_to_string().map_err(net_error)?;
    if status != 200 {
        return Err(classify(status, &body, &u));
    }
    let v: Value = serde_json::from_str(&body)
        .map_err(|_| AiError::Protocol("models list isn't JSON".into()))?;
    let list = v
        .get("data")
        .or_else(|| v.get("models"))
        .and_then(Value::as_array)
        .ok_or_else(|| AiError::Protocol("no \"data\" array in the models list".into()))?;
    let mut ids: Vec<String> = list
        .iter()
        .filter_map(|m| {
            m.get("id")
                .or_else(|| m.get("name"))
                .and_then(Value::as_str)
                .map(str::to_owned)
        })
        .collect();
    ids.sort();
    ids.dedup();
    Ok(ids)
}

pub struct ChatRequest<'a> {
    pub model: &'a str,
    pub messages: &'a [Message],
    pub temperature: Option<f32>,
}

/// Stream a chat completion. `on_delta` gets each text fragment as it arrives.
/// Returns the whole reply. Checks `cancel` between chunks.
pub fn chat(
    ep: &Endpoint,
    req: &ChatRequest,
    cancel: &Arc<AtomicBool>,
    mut on_delta: impl FnMut(&str),
) -> Result<String, AiError> {
    let u = url(&ep.base_url, "chat/completions");
    let mut body = json!({
        "model": req.model,
        "messages": req.messages.iter().map(|m| json!({ "role": m.role, "content": m.content })).collect::<Vec<_>>(),
        "stream": true,
    });
    if let Some(t) = req.temperature {
        body["temperature"] = json!(t);
    }
    let r = request(
        ep,
        agent(Duration::from_secs(600))
            .post(&u)
            .header("Accept", "text/event-stream"),
    );
    let mut resp = r.send_json(&body).map_err(net_error)?;
    if cancel.load(Ordering::Relaxed) {
        return Err(AiError::Cancelled);
    }
    let status = resp.status().as_u16();
    let is_sse = resp
        .headers()
        .get("content-type")
        .and_then(|v| v.to_str().ok())
        .is_some_and(|ct| ct.contains("event-stream"));
    if status != 200 {
        let text = resp.body_mut().read_to_string().unwrap_or_default();
        return Err(classify(status, &text, &u));
    }
    if !is_sse {
        // Server ignored `stream`: a single JSON completion.
        let text = resp.body_mut().read_to_string().map_err(net_error)?;
        let v: Value = serde_json::from_str(&text)
            .map_err(|_| AiError::Protocol("reply isn't JSON or an event stream".into()))?;
        if let Some(e) = v.get("error") {
            return Err(AiError::Server(
                status,
                e.get("message")
                    .and_then(Value::as_str)
                    .unwrap_or("error")
                    .to_owned(),
            ));
        }
        let content = v
            .pointer("/choices/0/message/content")
            .and_then(Value::as_str)
            .ok_or_else(|| AiError::Protocol("no choices[0].message.content".into()))?
            .to_owned();
        on_delta(&content);
        return Ok(content);
    }
    let reader = BufReader::new(resp.into_body().into_reader());
    let mut full = String::new();
    for line in reader.lines() {
        if cancel.load(Ordering::Relaxed) {
            return Err(AiError::Cancelled);
        }
        let line = line.map_err(|e| AiError::Network(e.to_string()))?;
        let Some(data) = line.strip_prefix("data:") else {
            continue;
        };
        let data = data.trim();
        if data == "[DONE]" {
            break;
        }
        if data.is_empty() {
            continue;
        }
        let Ok(v) = serde_json::from_str::<Value>(data) else {
            continue;
        };
        if let Some(e) = v.get("error") {
            let msg = e
                .get("message")
                .and_then(Value::as_str)
                .unwrap_or("error")
                .to_owned();
            return Err(classify(
                400,
                &json!({ "error": { "message": msg } }).to_string(),
                &u,
            ));
        }
        let delta = v
            .pointer("/choices/0/delta/content")
            .or_else(|| v.pointer("/choices/0/message/content"))
            .and_then(Value::as_str)
            .unwrap_or("");
        if !delta.is_empty() {
            full.push_str(delta);
            on_delta(delta);
        }
    }
    Ok(full)
}

#[cfg(test)]
pub mod mock {
    //! A tiny OpenAI-compatible server for tests (one thread per connection).
    use std::io::{BufRead, BufReader, Read, Write};
    use std::net::TcpListener;

    pub fn start(streaming: bool) -> String {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = l.local_addr().unwrap();
        std::thread::spawn(move || {
            for conn in l.incoming().flatten() {
                std::thread::spawn(move || handle(conn, streaming));
            }
        });
        format!("http://{addr}/v1")
    }

    fn handle(mut s: std::net::TcpStream, streaming: bool) {
        let mut r = BufReader::new(s.try_clone().unwrap());
        let mut line = String::new();
        r.read_line(&mut line).unwrap();
        let path = line.split_whitespace().nth(1).unwrap_or("").to_owned();
        let (mut len, mut auth) = (0usize, String::new());
        loop {
            let mut h = String::new();
            r.read_line(&mut h).unwrap();
            if h.trim().is_empty() {
                break;
            }
            let (k, v) = h.split_once(':').unwrap_or(("", ""));
            match k.to_ascii_lowercase().as_str() {
                "content-length" => len = v.trim().parse().unwrap_or(0),
                "authorization" => auth = v.trim().to_owned(),
                "x-extra" if v.trim() != "yes" => auth = "Bearer bad".into(),
                _ => {}
            }
        }
        let mut body = vec![0; len];
        r.read_exact(&mut body).unwrap();
        let body = String::from_utf8_lossy(&body).to_string();
        let send = |s: &mut std::net::TcpStream, status: &str, ct: &str, b: &str| {
            let _ = write!(
                s,
                "HTTP/1.1 {status}\r\nContent-Type: {ct}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{b}",
                b.len()
            );
        };
        if auth != "Bearer good" {
            return send(
                &mut s,
                "401 Unauthorized",
                "application/json",
                r#"{"error":{"message":"Invalid API key"}}"#,
            );
        }
        match path.as_str() {
            "/v1/models" => send(
                &mut s,
                "200 OK",
                "application/json",
                r#"{"object":"list","data":[{"id":"mock-b"},{"id":"mock-a"}]}"#,
            ),
            "/v1/chat/completions" if body.contains("\"missing\"") => send(
                &mut s,
                "404 Not Found",
                "application/json",
                r#"{"error":{"message":"The model `missing` does not exist"}}"#,
            ),
            "/v1/chat/completions" if !streaming => send(
                &mut s,
                "200 OK",
                "application/json",
                r#"{"choices":[{"message":{"role":"assistant","content":"Hello there!"}}]}"#,
            ),
            "/v1/chat/completions" => {
                let _ = write!(
                    s,
                    "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n"
                );
                for part in ["Hel", "lo ", "there!"] {
                    let chunk =
                        serde_json::json!({ "choices": [{ "delta": { "content": part } }] });
                    let _ = write!(s, "data: {chunk}\n\n");
                    let _ = s.flush();
                    std::thread::sleep(std::time::Duration::from_millis(20));
                }
                let _ = write!(s, "data: [DONE]\n\n");
            }
            _ => send(
                &mut s,
                "404 Not Found",
                "text/html",
                "<html>not found</html>",
            ),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ep(base: &str, key: &str) -> Endpoint {
        Endpoint {
            base_url: base.into(),
            api_key: key.into(),
            headers: vec![("X-Extra".into(), "yes".into())],
        }
    }

    fn ask(e: &Endpoint, model: &str) -> (Result<String, AiError>, Vec<String>) {
        let msgs = [Message {
            role: "user".into(),
            content: "hi".into(),
        }];
        let mut parts = Vec::new();
        let r = chat(
            e,
            &ChatRequest {
                model,
                messages: &msgs,
                temperature: Some(0.2),
            },
            &Arc::new(AtomicBool::new(false)),
            |d| parts.push(d.to_owned()),
        );
        (r, parts)
    }

    #[test]
    fn streams_deltas() {
        let base = mock::start(true);
        let (r, parts) = ask(&ep(&base, "good"), "mock-a");
        assert_eq!(r.unwrap(), "Hello there!");
        assert_eq!(parts, ["Hel", "lo ", "there!"]);
    }

    #[test]
    fn handles_servers_that_ignore_stream() {
        let base = mock::start(false);
        let (r, parts) = ask(&ep(&base, "good"), "mock-a");
        assert_eq!(r.unwrap(), "Hello there!");
        assert_eq!(parts, ["Hello there!"]);
    }

    #[test]
    fn lists_models_sorted() {
        let base = mock::start(true);
        assert_eq!(
            list_models(&ep(&base, "good")).unwrap(),
            ["mock-a", "mock-b"]
        );
        // Trailing slash on the base URL is fine.
        assert!(list_models(&ep(&format!("{base}/"), "good")).is_ok());
    }

    #[test]
    fn clear_errors() {
        let base = mock::start(true);
        assert!(matches!(
            ask(&ep(&base, "nope"), "mock-a").0,
            Err(AiError::BadKey(_))
        ));
        assert!(matches!(
            list_models(&ep(&base, "nope")),
            Err(AiError::BadKey(_))
        ));
        assert!(matches!(
            ask(&ep(&base, "good"), "missing").0,
            Err(AiError::ModelNotFound(_))
        ));
        let wrong = base.trim_end_matches("/v1").to_owned() + "/api";
        assert!(matches!(
            ask(&ep(&wrong, "good"), "mock-a").0,
            Err(AiError::BadUrl(_))
        ));
        // Extra headers are sent (the mock rejects a missing X-Extra).
        let mut no_hdr = ep(&base, "good");
        no_hdr.headers[0].1 = "no".into();
        assert!(matches!(list_models(&no_hdr), Err(AiError::BadKey(_))));
        assert!(matches!(
            list_models(&ep("http://127.0.0.1:1/v1", "good")),
            Err(AiError::Network(_))
        ));
    }

    #[test]
    fn cancel_stops_the_stream() {
        let base = mock::start(true);
        let cancel = Arc::new(AtomicBool::new(false));
        let msgs = [Message {
            role: "user".into(),
            content: "hi".into(),
        }];
        let c2 = cancel.clone();
        let r = chat(
            &ep(&base, "good"),
            &ChatRequest {
                model: "m",
                messages: &msgs,
                temperature: None,
            },
            &cancel,
            |_| c2.store(true, Ordering::Relaxed),
        );
        assert_eq!(r, Err(AiError::Cancelled));
    }

    #[test]
    fn error_messages_are_extracted() {
        assert_eq!(error_message(r#"{"error":{"message":"nope"}}"#), "nope");
        assert_eq!(error_message("<html>x</html>"), "an HTML page");
        assert_eq!(
            classify(400, r#"{"error":{"message":"Unknown model: foo"}}"#, "u"),
            AiError::ModelNotFound("Unknown model: foo".into())
        );
    }
}
