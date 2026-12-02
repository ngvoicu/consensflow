//! A model endpoint of the run's own, on the loopback, which agy is pointed at by its enterprise
//! gateway variables (`AGY_LLM_GATEWAY_URL`, wire protocol `openai`; T-1939 drove agy so): no
//! model is asked, no quota is spent, and a refusal or a cut is made on purpose. What each request
//! is answered with is said by the marker of the case in its last user message, and, after
//! [`Endpoint::heal`], every request is answered well.

use std::io::{ErrorKind, Read, Write};
use std::net::{Ipv4Addr, Shutdown, SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::Duration;

use serde_json::{json, Value};

use super::watch::Timeline;

/// The one model the endpoint lists and answers as: its own, so it costs nothing.
pub const MODEL: &str = "gpt-oss-120b-medium";

/// A request answered with 503, then one cut mid-answer, then answers.
pub const FLAKY: &str = "CF_AGY_FLAKY";
/// A tool call, then an answer with no words.
pub const NO_WORDS: &str = "CF_AGY_NO_WORDS";
/// An answer held back, so that a line can be typed while the turn is at work.
pub const TYPED: &str = "CF_AGY_TYPED";
/// A tool call, after which nothing listens at the endpoint.
pub const REFUSE_TOOL: &str = "CF_AGY_REFUSE_TOOL";
/// Every answer cut mid-stream.
pub const CUT: &str = "CF_AGY_CUT";
/// Nothing listens: armed by [`Endpoint::refuse_after_next`] and not by its own request.
pub const REFUSE: &str = "CF_AGY_REFUSE";

const MARKERS: [&str; 6] = [FLAKY, NO_WORDS, TYPED, REFUSE_TOOL, CUT, REFUSE];

/// How long [`TYPED`]'s first answer is held back.
const HELD: Duration = Duration::from_secs(20);

#[derive(Default)]
struct Script {
    /// How many requests of each marker came.
    seen: std::collections::BTreeMap<&'static str, usize>,
    /// Every request is answered well.
    healed: bool,
    /// Stop listening once the next request with no marker is answered.
    refuse_next: bool,
    /// Nothing is to listen.
    closed: bool,
}

pub struct Endpoint {
    port: u16,
    script: Arc<Mutex<Script>>,
    stop: Arc<AtomicBool>,
    server: Option<thread::JoinHandle<()>>,
    timeline: Timeline,
}

fn bind(port: u16) -> std::io::Result<TcpListener> {
    let listener = TcpListener::bind(SocketAddr::from((Ipv4Addr::LOCALHOST, port)))?;
    listener.set_nonblocking(true)?;
    Ok(listener)
}

impl Endpoint {
    pub fn start(timeline: Timeline) -> std::io::Result<Self> {
        let listener = bind(0)?;
        let port = listener.local_addr()?.port();
        let script = Arc::new(Mutex::new(Script::default()));
        let stop = Arc::new(AtomicBool::new(false));
        let server = {
            let (script, stop, timeline) = (script.clone(), stop.clone(), timeline.clone());
            thread::spawn(move || serve(Some(listener), port, &script, &stop, &timeline))
        };
        Ok(Self {
            port,
            script,
            stop,
            server: Some(server),
            timeline,
        })
    }

    /// The variables that point agy at this endpoint, its model listed under `model`.
    pub fn variables(&self, model: &str) -> [(&'static str, String); 4] {
        [
            (
                "AGY_LLM_GATEWAY_URL",
                format!("http://127.0.0.1:{}/v1", self.port),
            ),
            // No key of anyone's: the endpoint reads none.
            ("AGY_LLM_GATEWAY_API_KEY", "fixture-dummy".to_owned()),
            ("AGY_LLM_GATEWAY_MODELS", model.to_owned()),
            ("AGY_LLM_GATEWAY_WIRE_PROTOCOL", "openai".to_owned()),
        ]
    }

    fn script(&self) -> std::sync::MutexGuard<'_, Script> {
        self.script.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// How many requests came whose last user message holds `marker`.
    pub fn requests(&self, marker: &str) -> usize {
        self.script().seen.get(marker).copied().unwrap_or(0)
    }

    /// From now on nothing listens once the next request that is no case's (the window's opening
    /// exchange) is answered.
    pub fn refuse_after_next(&self) {
        let mut script = self.script();
        script.healed = false;
        script.refuse_next = true;
    }

    /// Listens again and answers every request well.
    pub fn heal(&self) {
        let mut script = self.script();
        script.healed = true;
        script.closed = false;
        script.refuse_next = false;
        self.timeline.note("endpoint", "healed");
    }

    /// Behaves by its markers again.
    pub fn arm(&self) {
        let mut script = self.script();
        script.healed = false;
        script.closed = false;
        script.refuse_next = false;
    }
}

impl Drop for Endpoint {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(server) = self.server.take() {
            let _ = server.join();
        }
    }
}

fn serve(
    mut listener: Option<TcpListener>,
    port: u16,
    script: &Arc<Mutex<Script>>,
    stop: &AtomicBool,
    timeline: &Timeline,
) {
    let closed = Arc::new(AtomicBool::new(false));
    while !stop.load(Ordering::SeqCst) {
        let wanted_closed = script.lock().unwrap_or_else(PoisonError::into_inner).closed;
        if wanted_closed && listener.is_some() {
            listener = None;
            timeline.note("endpoint", "nothing listens now");
        } else if !wanted_closed && listener.is_none() {
            match bind(port) {
                Ok(bound) => {
                    listener = Some(bound);
                    timeline.note("endpoint", "listening again");
                }
                Err(why) => timeline.note("endpoint", &format!("could not listen again: {why}")),
            }
        }
        closed.store(listener.is_none(), Ordering::SeqCst);
        match listener.as_ref().map(TcpListener::accept) {
            Some(Ok((stream, _))) => {
                let (script, timeline, closed) = (script.clone(), timeline.clone(), closed.clone());
                thread::spawn(move || {
                    if let Err(why) = answer(stream, &script, &closed, &timeline) {
                        timeline.note("endpoint", &format!("a request ended: {why}"));
                    }
                });
            }
            Some(Err(why)) if why.kind() != ErrorKind::WouldBlock => {
                timeline.note("endpoint", &format!("accept: {why}"));
                thread::sleep(Duration::from_millis(20));
            }
            _ => thread::sleep(Duration::from_millis(20)),
        }
    }
}

/// A request: its first line and body.
struct Request {
    line: String,
    body: Vec<u8>,
}

fn read_request(stream: &mut TcpStream) -> std::io::Result<Request> {
    let mut head = Vec::new();
    let mut byte = [0_u8; 1];
    while !head.ends_with(b"\r\n\r\n") {
        stream.read_exact(&mut byte)?;
        head.push(byte[0]);
        if head.len() > 64 * 1024 {
            return Err(std::io::Error::other("a head with no end"));
        }
    }
    let head = String::from_utf8_lossy(&head).into_owned();
    let length = head
        .lines()
        .filter_map(|line| line.split_once(':'))
        .find(|(name, _)| name.eq_ignore_ascii_case("content-length"))
        .and_then(|(_, value)| value.trim().parse::<usize>().ok());
    let chunked = head
        .to_ascii_lowercase()
        .contains("transfer-encoding: chunked");
    let mut body = Vec::new();
    if let Some(length) = length {
        body.resize(length, 0);
        stream.read_exact(&mut body)?;
    } else if chunked {
        loop {
            let mut size = Vec::new();
            while !size.ends_with(b"\r\n") {
                stream.read_exact(&mut byte)?;
                size.push(byte[0]);
            }
            let size = usize::from_str_radix(String::from_utf8_lossy(&size).trim(), 16)
                .map_err(std::io::Error::other)?;
            let mut chunk = vec![0; size + 2];
            stream.read_exact(&mut chunk)?;
            if size == 0 {
                break;
            }
            body.extend_from_slice(&chunk[..size]);
        }
    }
    Ok(Request {
        line: head.lines().next().unwrap_or_default().to_owned(),
        body,
    })
}

/// The text of a message's content, a string or a list of parts.
fn text_of(content: &Value) -> String {
    match content {
        Value::String(text) => text.clone(),
        Value::Array(parts) => parts
            .iter()
            .filter_map(|part| part["text"].as_str())
            .collect::<Vec<_>>()
            .join("\n"),
        _ => String::new(),
    }
}

/// The case the request's last user message that names one is of, and whether a tool's result
/// came after that message.
fn case_of(body: &Value) -> (Option<&'static str>, bool) {
    let messages = body["messages"].as_array().cloned().unwrap_or_default();
    for (at, message) in messages.iter().enumerate().rev() {
        if message["role"] != "user" {
            continue;
        }
        let text = text_of(&message["content"]);
        if let Some(marker) = MARKERS
            .iter()
            .find(|marker| text.split_whitespace().any(|word| word == **marker))
        {
            let answered = messages[at..].iter().any(|later| later["role"] == "tool");
            return (Some(marker), answered);
        }
    }
    (None, false)
}

/// A call of the request's `run_command` tool, every argument it requires filled.
fn tool_call(body: &Value) -> Option<(String, String)> {
    let tool = body["tools"]
        .as_array()?
        .iter()
        .map(|tool| &tool["function"])
        .find(|function| function["name"] == "run_command")?;
    let parameters = &tool["parameters"];
    let mut arguments = serde_json::Map::new();
    for name in parameters["required"].as_array().into_iter().flatten() {
        let Some(name) = name.as_str() else {
            continue;
        };
        let kind = parameters["properties"][name]["type"]
            .as_str()
            .unwrap_or("string")
            .to_ascii_lowercase();
        let value = match kind.as_str() {
            "boolean" => json!(true),
            "integer" | "number" => json!(5000),
            "array" => json!([]),
            "object" => json!({}),
            _ if name == "Cwd" => json!("/private/tmp"),
            _ => json!("cf test"),
        };
        arguments.insert(name.to_owned(), value);
    }
    arguments.insert("CommandLine".to_owned(), json!("echo CF_TOOL_RAN"));
    Some((
        "run_command".to_owned(),
        Value::Object(arguments).to_string(),
    ))
}

enum Reply {
    Words(String),
    Call(String, String),
    /// Some words, and the connection reset before the answer ends.
    Cut,
    Unavailable,
}

fn chunk(stream: &mut TcpStream, event: &str) -> std::io::Result<()> {
    let data = format!("data: {event}\n\n");
    write!(stream, "{:x}\r\n{data}\r\n", data.len())?;
    stream.flush()
}

fn delta(delta: Value, finish: Value) -> String {
    json!({
        "id": "chatcmpl_cf", "object": "chat.completion.chunk", "created": 0, "model": "cf",
        "choices": [{ "index": 0, "delta": delta, "finish_reason": finish }],
    })
    .to_string()
}

fn json_response(stream: &mut TcpStream, status: &str, body: &Value) -> std::io::Result<()> {
    let body = body.to_string();
    write!(
        stream,
        "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )?;
    stream.flush()
}

fn answer(
    mut stream: TcpStream,
    script: &Mutex<Script>,
    closed: &AtomicBool,
    timeline: &Timeline,
) -> std::io::Result<()> {
    stream.set_nonblocking(false)?;
    stream.set_read_timeout(Some(Duration::from_secs(30)))?;
    let request = read_request(&mut stream)?;
    let body: Value = serde_json::from_slice(&request.body).unwrap_or(Value::Null);
    if !request.line.starts_with("POST ") || !request.line.contains("chat/completions") {
        timeline.note("endpoint", &request.line);
        return if request.line.contains("models") {
            json_response(
                &mut stream,
                "200 OK",
                &json!({ "object": "list", "data": [{ "id": MODEL, "object": "model", "owned_by": "cf" }] }),
            )
        } else {
            json_response(
                &mut stream,
                "404 Not Found",
                &json!({ "error": "no such path" }),
            )
        };
    }
    let (marker, after_tool) = case_of(&body);
    let (reply, number, hold, stop_listening) = {
        let mut script = script.lock().unwrap_or_else(PoisonError::into_inner);
        let number = marker.map_or(0, |marker| {
            let seen = script.seen.entry(marker).or_insert(0);
            *seen += 1;
            *seen
        });
        let healed = script.healed;
        let mut hold = None;
        let mut stop_listening = false;
        let reply = match marker {
            _ if healed => Reply::Words("RECOVERED".to_owned()),
            None => {
                stop_listening = std::mem::take(&mut script.refuse_next);
                Reply::Words("ok".to_owned())
            }
            Some(FLAKY) => match number {
                1 => Reply::Unavailable,
                2 => Reply::Cut,
                _ => Reply::Words("FLAKY_OK".to_owned()),
            },
            Some(NO_WORDS) if after_tool => Reply::Words(String::new()),
            Some(NO_WORDS) => call_or_words(&body),
            Some(TYPED) if number == 1 => {
                hold = Some(HELD);
                Reply::Words("TYPED_OK".to_owned())
            }
            Some(TYPED) => Reply::Words("TYPED_AFTER_OK".to_owned()),
            Some(REFUSE_TOOL) => {
                stop_listening = true;
                call_or_words(&body)
            }
            Some(CUT) => Reply::Cut,
            Some(_) => Reply::Words("ok".to_owned()),
        };
        if stop_listening {
            script.closed = true;
        }
        (reply, number, hold, stop_listening)
    };
    timeline.note(
        "endpoint",
        &format!(
            "request {} #{number}{}: {}",
            marker.unwrap_or("(no case)"),
            if after_tool {
                " after a tool's result"
            } else {
                ""
            },
            match &reply {
                Reply::Words(words) => format!("words {words:?}"),
                Reply::Call(name, arguments) => format!("a call {name} {arguments}"),
                Reply::Cut => "cut".to_owned(),
                Reply::Unavailable => "503".to_owned(),
            }
        ),
    );
    timeline.request(marker.unwrap_or("none"), &body);
    if stop_listening {
        // The next connection must be refused, so the listener is gone before the answer ends.
        for _ in 0..100 {
            if closed.load(Ordering::SeqCst) {
                break;
            }
            thread::sleep(Duration::from_millis(10));
        }
    }
    if matches!(reply, Reply::Unavailable) {
        return json_response(
            &mut stream,
            "503 Service Unavailable",
            &json!({ "error": { "message": "the test endpoint is unavailable", "type": "server_error" } }),
        );
    }
    stream.write_all(
        b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n",
    )?;
    stream.flush()?;
    if let Some(hold) = hold {
        thread::sleep(hold);
    }
    match reply {
        Reply::Words(words) => {
            chunk(
                &mut stream,
                &delta(
                    json!({ "role": "assistant", "content": words }),
                    Value::Null,
                ),
            )?;
            chunk(&mut stream, &delta(json!({}), json!("stop")))?;
        }
        Reply::Call(name, arguments) => {
            let call = json!([{ "index": 0, "id": format!("call_{number}"), "type": "function",
                "function": { "name": name, "arguments": arguments } }]);
            chunk(
                &mut stream,
                &delta(
                    json!({ "role": "assistant", "tool_calls": call }),
                    Value::Null,
                ),
            )?;
            chunk(&mut stream, &delta(json!({}), json!("tool_calls")))?;
        }
        Reply::Cut => {
            chunk(
                &mut stream,
                &delta(
                    json!({ "role": "assistant", "content": "Partial answer" }),
                    Value::Null,
                ),
            )?;
            thread::sleep(Duration::from_millis(300));
            // No end of the chunked answer: the client sees a stream cut.
            return stream.shutdown(Shutdown::Both);
        }
        Reply::Unavailable => {}
    }
    chunk(&mut stream, "[DONE]")?;
    stream.write_all(b"0\r\n\r\n")?;
    stream.flush()
}

fn call_or_words(body: &Value) -> Reply {
    match tool_call(body) {
        Some((name, arguments)) => Reply::Call(name, arguments),
        None => Reply::Words("NO_RUN_COMMAND_TOOL".to_owned()),
    }
}
