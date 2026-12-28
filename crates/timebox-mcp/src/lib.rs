//! An MCP server for AI apps on the same computer. The AI app starts it itself (`TimeBox --mcp`) and
//! they talk over its input and output, so nothing listens on the network and there is no password.
//! It works on the task database directly, also while TimeBox is closed.
//!
//! What an AI can do here can be undone in TimeBox: it can't delete anything, send email or read the
//! text of emails.
mod tools;

use std::io::{BufRead, Write};

use serde_json::{json, Value};
use timebox_core::Store;

const VERSIONS: [&str; 3] = ["2025-06-18", "2025-03-26", "2024-11-05"];

const HOW: &str = "TimeBox is the person's to-do app. Use add_task when they ask you to remember or \
remind them of something, and also when your own work is stuck on them: then say in `ask` exactly what \
you need, and give `options` when a few short answers cover it. They answer in TimeBox, not here, and \
TimeBox can't wake you: call read_replies when a conversation starts, when they say they have answered, \
and on each run of a scheduled task. After acting on a reply, call update_task with what you did.";

/// Who is asking, as the person sees it.
struct Client {
    service: String,
    name: String,
}

impl Client {
    fn new(name: &str) -> Self {
        let service = name.trim().to_lowercase();
        if service.is_empty() || service.contains("claude") {
            return Self {
                service: "claude".into(),
                name: "Claude".into(),
            };
        }
        Self {
            service,
            name: name.trim().into(),
        }
    }
}

pub struct Server {
    store: Store,
    client: Client,
}

impl Server {
    pub fn new(store: Store) -> Self {
        Self {
            store,
            client: Client::new(""),
        }
    }

    pub fn store(&self) -> &Store {
        &self.store
    }

    /// Answers one line at a time until the AI app hangs up.
    pub fn run(mut self, input: impl BufRead, mut output: impl Write) -> std::io::Result<()> {
        for line in input.lines() {
            let line = line?;
            if line.trim().is_empty() {
                continue;
            }
            let answer = match serde_json::from_str(&line) {
                Ok(message) => self.answer(&message),
                Err(_) => Some(problem(&Value::Null, -32700, "that was not JSON")),
            };
            if let Some(answer) = answer {
                writeln!(output, "{answer}")?;
                output.flush()?;
            }
        }
        Ok(())
    }

    /// Answers one message. None when it does not ask for an answer.
    pub fn answer(&mut self, message: &Value) -> Option<Value> {
        // Without an id nobody waits for an answer.
        let id = message.get("id")?;
        let params = &message["params"];
        let result = match message["method"].as_str().unwrap_or_default() {
            "initialize" => {
                self.client =
                    Client::new(params["clientInfo"]["name"].as_str().unwrap_or_default());
                let wanted = params["protocolVersion"].as_str().unwrap_or_default();
                let version = VERSIONS.iter().find(|v| **v == wanted);
                json!({
                    "protocolVersion": version.unwrap_or(&VERSIONS[0]),
                    "capabilities": { "tools": {} },
                    "serverInfo": { "name": "timebox", "title": "TimeBox", "version": env!("CARGO_PKG_VERSION") },
                    "instructions": HOW,
                })
            }
            "ping" => json!({}),
            "tools/list" => json!({ "tools": tools::list() }),
            "tools/call" => {
                let name = params["name"].as_str().unwrap_or_default();
                let (text, failed) =
                    match tools::call(&self.store, &self.client, name, &params["arguments"]) {
                        Ok(v) => (v.to_string(), false),
                        Err(e) => (e, true),
                    };
                json!({ "content": [{ "type": "text", "text": text }], "isError": failed })
            }
            other => {
                return Some(problem(
                    id,
                    -32601,
                    &format!("TimeBox does not know {other}"),
                ))
            }
        };
        Some(json!({ "jsonrpc": "2.0", "id": id, "result": result }))
    }
}

fn problem(id: &Value, code: i64, message: &str) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } })
}

#[cfg(test)]
mod tests;
