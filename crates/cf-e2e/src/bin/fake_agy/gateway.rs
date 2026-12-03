//! The stand-in in gateway mode: it asks the endpoint `AGY_LLM_GATEWAY_URL` names in OpenAI's
//! chat-completions stream, runs the `run_command` the answer calls, and retries a failed request
//! three times, a notice a failure, as agy does with its waits cut short. The rows and hooks of a
//! turn that ends on an error are a guess at agy's, which the live cases are there to see: the
//! stand-in only drives what is around them.

use std::io::{BufRead, BufReader};
use std::thread;
use std::time::Duration;

use serde_json::{json, Value};

use super::{Agy, REST};

/// How many requests a turn makes before it gives up.
const ATTEMPTS: u32 = 3;

enum Reply {
    Words(String),
    Call(String),
}

enum Failure {
    /// The stream ended with the answer not whole.
    Cut,
    Other(String),
}

fn ask(url: &str, messages: &[Value]) -> Result<Reply, Failure> {
    let body = json!({
        "model": "stand-in", "stream": true, "messages": messages,
        "tools": [{ "type": "function", "function": { "name": "run_command", "parameters": {
            "type": "object", "properties": { "CommandLine": { "type": "string" } },
            "required": ["CommandLine"] } } }],
    });
    let response = ureq::post(format!("{url}/chat/completions"))
        .header("Content-Type", "application/json")
        .send(body.to_string())
        .map_err(|why| Failure::Other(why.to_string()))?;
    let mut words = String::new();
    let mut command = None;
    for line in BufReader::new(response.into_body().into_reader()).lines() {
        let line = line.map_err(|_| Failure::Cut)?;
        let Some(data) = line.strip_prefix("data: ") else {
            continue;
        };
        if data == "[DONE]" {
            return Ok(command.map_or(Reply::Words(words), Reply::Call));
        }
        let event: Value = serde_json::from_str(data).map_err(|_| Failure::Cut)?;
        let delta = &event["choices"][0]["delta"];
        words.push_str(delta["content"].as_str().unwrap_or_default());
        if let Some(arguments) = delta["tool_calls"][0]["function"]["arguments"].as_str() {
            let arguments: Value = serde_json::from_str(arguments).unwrap_or(Value::Null);
            command = arguments["CommandLine"].as_str().map(str::to_owned);
        }
    }
    Err(Failure::Cut)
}

/// One turn on `said`, whose `USER_INPUT` the stand-in wrote already.
pub(super) fn turn(agy: &mut Agy, url: &str, said: &str) {
    let mut messages = vec![json!({ "role": "user", "content": said })];
    let mut failed = 0;
    loop {
        match ask(url, &messages) {
            Ok(Reply::Words(words)) => {
                agy.step(
                    "PLANNER_RESPONSE",
                    "MODEL",
                    json!({ "content": words, "model": agy.model }),
                );
                agy.stop("");
                agy.draw(REST, &format!("  {words}"));
                return;
            }
            Ok(Reply::Call(command)) => {
                let output = agy.run_command(&command);
                messages.push(json!({ "role": "tool", "content": output }));
            }
            Err(failure) => {
                failed += 1;
                let why = match failure {
                    Failure::Cut => {
                        let why = "stream reading error: the answer was cut".to_owned();
                        agy.step(
                            "PLANNER_RESPONSE",
                            "MODEL",
                            json!({ "status": "ERROR", "content": "", "error": why }),
                        );
                        why
                    }
                    Failure::Other(why) => why,
                };
                if failed > ATTEMPTS {
                    agy.stop(&why);
                    agy.draw(REST, &format!("  Error: {why}"));
                    return;
                }
                agy.step(
                    "ERROR_MESSAGE",
                    "SYSTEM",
                    json!({ "error": format!("API error (attempt {failed}): {why}") }),
                );
                thread::sleep(Duration::from_millis(300 * u64::from(failed)));
            }
        }
    }
}
