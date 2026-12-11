use std::{
    env,
    io::{self, BufRead, Write},
    process::Command,
};

use crate::diagnostics;
use serde_json::{Value, json};

pub fn serve() -> io::Result<()> {
    let stdin = io::stdin();
    let mut stdout = io::stdout().lock();
    for line in stdin.lock().lines() {
        let line = line?;
        let Ok(request) = serde_json::from_str::<Value>(&line) else {
            continue;
        };
        let Some(id) = request.get("id") else {
            continue;
        };
        let response = match request["method"].as_str() {
            Some("initialize") => json!({
                "protocolVersion": "2025-03-26",
                "capabilities": {"tools": {}},
                "serverInfo": {"name": "angelos", "version": env!("CARGO_PKG_VERSION")}
            }),
            Some("ping") => json!({}),
            Some("tools/list") => json!({"tools": [
                {"name":"list_agents","description":"List other Angelos agents by profile name.","inputSchema":{"type":"object","properties":{}}},
                {"name":"send_to_agent","description":"Send a task to another Angelos agent using its configured Codex account and wait for its response.","inputSchema":{
                    "type":"object",
                    "properties":{"agent":{"type":"string"},"message":{"type":"string"}},
                    "required":["agent","message"]
                }}
            ]}),
            Some("tools/call") => match audited_invoke(id, &request["params"]) {
                Ok(text) => json!({"content":[{"type":"text","text":text}]}),
                Err(error) => {
                    json!({"isError":true,"content":[{"type":"text","text":error.to_string()}]})
                }
            },
            _ => {
                writeln!(
                    stdout,
                    "{}",
                    json!({"jsonrpc":"2.0","id":id,"error":{"code":-32601,"message":"Method not found"}})
                )?;
                stdout.flush()?;
                continue;
            }
        };
        writeln!(
            stdout,
            "{}",
            json!({"jsonrpc":"2.0","id":id,"result":response})
        )?;
        stdout.flush()?;
    }
    Ok(())
}

fn audited_invoke(id: &Value, params: &Value) -> io::Result<String> {
    let trace = uuid::Uuid::new_v4().to_string();
    diagnostics::correlated(trace.clone(), || {
        let started = std::time::Instant::now();
        diagnostics::event(
            "mcp.request",
            json!({
                "rpc_id": id,
                "tool": params["name"],
                "sender": env::var_os("ANGELOS_AGENT").as_deref().map(std::path::Path::new).map(diagnostics::profile),
                "recipient": params["arguments"]["agent"].as_str(),
                "message_bytes": params["arguments"]["message"].as_str().map(str::len),
            }),
        );
        let result = invoke(params, &trace);
        diagnostics::event(
            "mcp.result",
            json!({
                "rpc_id": id, "ok": result.is_ok(), "elapsed_ms": started.elapsed().as_millis(),
                "result_bytes": result.as_ref().ok().map(String::len),
                "error_kind": result.as_ref().err().map(|error| format!("{:?}", error.kind())),
            }),
        );
        result
    })
}

fn invoke(params: &Value, trace: &str) -> io::Result<String> {
    let mut command = Command::new(env::current_exe()?);
    command.arg("agent").env(diagnostics::TRACE_ENV, trace);
    match params["name"].as_str() {
        Some("list_agents") => {
            command.arg("list");
        }
        Some("send_to_agent") => {
            let args = &params["arguments"];
            let agent = args["agent"]
                .as_str()
                .ok_or_else(|| io::Error::other("Missing agent"))?;
            let message = args["message"]
                .as_str()
                .ok_or_else(|| io::Error::other("Missing message"))?;
            command.args(["send", agent, message]);
        }
        _ => return Err(io::Error::other("Unknown tool")),
    }
    let output = command.output()?;
    if !output.status.success() {
        return Err(io::Error::other(
            String::from_utf8_lossy(&output.stderr).trim().to_owned(),
        ));
    }
    Ok(String::from_utf8_lossy(&output.stdout).trim().to_owned())
}
