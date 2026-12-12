//! Local CLI transport adapted from Editroom Audio's MagicAgent. Read-only tools in Plan.
use super::{Draft, Event};
use serde_json::{Value, json};
use std::{
    io::{BufRead, BufReader, Read, Write},
    path::PathBuf,
    process::{Command, Stdio},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc::Sender,
    },
    time::Duration,
};
use tiny_http::{Header, Response, Server};
fn completed_usage(event: &Value) -> Option<super::TokenUsage> {
    // Claude's final result aggregates all requests, including tool rounds.
    // Its input_tokens excludes both cache reads and cache writes.
    if event["type"] == "result" {
        let u = event.get("usage")?;
        let fresh = u.get("input_tokens")?.as_u64()?;
        let read = u
            .get("cache_read_input_tokens")
            .map_or(Some(0), Value::as_u64)?;
        let written = u
            .get("cache_creation_input_tokens")
            .map_or(Some(0), Value::as_u64)?;
        let uncached = fresh.checked_add(written)?;
        return Some(super::TokenUsage {
            input_tokens: uncached.checked_add(read)?,
            cached_input_tokens: Some(read),
            cache_creation_input_tokens: Some(written),
            uncached_input_tokens: Some(uncached),
            output_tokens: u.get("output_tokens")?.as_u64()?,
            reasoning_output_tokens: None,
        });
    }
    if event["type"] != "turn.completed" {
        return None;
    }
    let mut usage: super::TokenUsage = serde_json::from_value(event.get("usage")?.clone()).ok()?;
    usage.uncached_input_tokens = usage
        .cached_input_tokens
        .and_then(|n| usage.input_tokens.checked_sub(n));
    Some(usage)
}

pub(super) fn cli(name: &str) -> Result<Command, String> {
    let home = std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" })
        .map(PathBuf::from)
        .unwrap_or_default();
    let paths = [
        home.join(".local/bin"),
        home.join(".cargo/bin"),
        "/opt/homebrew/bin".into(),
        "/usr/local/bin".into(),
    ];
    for dir in std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default()).chain(paths) {
        let p = dir.join(format!("{name}{}", std::env::consts::EXE_SUFFIX));
        if p.is_file() {
            return Ok(Command::new(p));
        }
        #[cfg(windows)]
        if name == "codex" {
            let js = dir.join("node_modules/@openai/codex/bin/codex.js");
            if js.is_file() {
                let mut cmd = Command::new("node.exe");
                cmd.arg(js);
                return Ok(cmd);
            }
        }
    }
    Err(format!("Install the {name} CLI and sign in, then retry."))
}
fn serve(
    server: Server,
    path: String,
    draft: Arc<Mutex<Draft>>,
    closed: Arc<AtomicBool>,
    tx: Sender<Event>,
    origin: std::time::Instant,
    audio_input: bool,
) {
    while !closed.load(Ordering::Acquire) {
        let Ok(Some(mut req)) = server.recv_timeout(Duration::from_millis(50)) else {
            continue;
        };
        if req.url() != path
            || req.method() != &tiny_http::Method::Post
            || req.headers().iter().any(|h| h.field.equiv("Origin"))
        {
            let _ = req.respond(Response::empty(404));
            continue;
        }
        let mut data = String::new();
        let msg = req
            .as_reader()
            .take(1_048_577)
            .read_to_string(&mut data)
            .ok()
            .filter(|n| *n <= 1_048_576)
            .and_then(|_| serde_json::from_str::<Value>(&data).ok());
        let Some(m) = msg else {
            let _ = req.respond(Response::empty(400));
            continue;
        };
        let Some(id) = m.get("id") else {
            let _ = req.respond(Response::empty(202));
            continue;
        };
        let result = match m["method"].as_str() {
            Some("initialize") => Ok(
                json!({"protocolVersion":m["params"]["protocolVersion"].as_str().unwrap_or("2025-03-26"),"serverInfo":{"name":"fframes","version":"1"},"capabilities":{"tools":{}}}),
            ),
            Some("ping") => Ok(json!({})),
            Some("tools/list") => {
                let mut tools = draft.lock().unwrap().catalog();
                tools.retain(|t| audio_input || t["name"] != "listen_to_mix");
                Ok(json!({"tools":tools}))
            }
            Some("tools/call") => {
                let n = m["params"]["name"].as_str().unwrap_or("");
                let mut draft = draft.lock().unwrap();
                let started = draft.settings.tool_timing.then(std::time::Instant::now);
                let mut audio = None;
                let r = if n == "listen_to_mix" && !audio_input {
                    Err("Choose a Codex model with audio input to listen".into())
                } else {
                    draft.call_cancellable(n, &m["params"]["arguments"], &closed)
                }
                .map(|mut v| {
                    if n == "listen_to_mix" {
                        audio = v.as_object_mut().and_then(|o| o.remove("audio"));
                    }
                    draft.cite_result(n, &mut v);
                    v
                });
                draft.record.push_timed(
                    n,
                    &m["params"]["arguments"],
                    &r,
                    started.map(|s| s.elapsed().as_millis() as u64),
                    started.map(|s| s.duration_since(origin).as_millis() as u64),
                );
                let error = r.is_err();
                let text = match r {
                    Ok(v) => v.to_string(),
                    Err(e) => e,
                };
                let _ = tx.send(Event::Activity(if error {
                    format!("{n} · failed · {}", super::activity::failure(&text))
                } else {
                    n.to_owned()
                }));
                let mut content = vec![json!({"type":"text","text":text})];
                content.extend(audio);
                Ok(json!({"content":content,"isError":error}))
            }
            _ => Err(json!({"code":-32601,"message":"Unknown method"})),
        };
        let reply = match result {
            Ok(v) => json!({"jsonrpc":"2.0","id":id,"result":v}),
            Err(e) => json!({"jsonrpc":"2.0","id":id,"error":e}),
        };
        let _ = req.respond(
            Response::from_string(reply.to_string())
                .with_header(Header::from_bytes("Content-Type", "application/json").unwrap()),
        );
    }
}
fn model_args(cmd: &mut Command, composer: &super::Composer) -> Result<(), String> {
    let codex = composer.provider == "codex";
    if !composer.model.is_empty() {
        cmd.args([
            if codex { "-m" } else { "--model" },
            composer.model.as_str(),
        ]);
    }
    if let Some(effort) = &composer.effort {
        if codex {
            cmd.args(["-c", &format!("model_reasoning_effort={effort:?}")]);
        } else {
            cmd.args(["--effort", effort]);
        }
    }
    if let Some(speed) = &composer.speed {
        if !codex || !matches!(speed.as_str(), "fast" | "ultrafast") {
            return Err("Unsupported speed for this provider".into());
        }
        cmd.args(["-c", &format!("service_tier={speed:?}")]);
    }
    Ok(())
}
pub fn run(
    composer: &super::Composer,
    input: Value,
    draft: Arc<Mutex<Draft>>,
    cancel: Arc<AtomicBool>,
    tx: Sender<Event>,
    origin: std::time::Instant,
) -> Result<(), String> {
    let p = composer.provider.as_str();
    if !matches!(p, "codex" | "claude") {
        return Err("Choose Codex or Claude".into());
    }
    let mut cmd = cli(p)?;
    let tmp = tempfile::tempdir().map_err(|e| e.to_string())?;
    let server = Server::http("127.0.0.1:0").map_err(|e| e.to_string())?;
    let path = format!("/{}", crate::projects::document::id());
    let url = format!("http://{}{}", server.server_addr(), path);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000);
    }
    cmd.current_dir(tmp.path())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if p == "codex" {
        cmd.args([
            "exec",
            "--json",
            "--ephemeral",
            "--skip-git-repo-check",
            "--ignore-user-config",
            "-s",
            "read-only",
            "-c",
            "features.shell_tool=false",
            "-c",
            "features.unified_exec=false",
            "-c",
            "mcp_servers.fframes.required=true",
            "-c",
            "mcp_servers.fframes.default_tools_approval_mode=\"approve\"",
            "-c",
            "approval_policy=\"never\"",
            "-c",
            &format!("mcp_servers.fframes.url={url:?}"),
        ]);
        model_args(&mut cmd, composer)?;
        cmd.arg("-");
    } else {
        cmd.args([
            "-p",
            "--output-format",
            "stream-json",
            "--verbose",
            "--no-session-persistence",
            "--strict-mcp-config",
            "--mcp-config",
            &json!({"mcpServers":{"fframes":{"type":"http","url":url}}}).to_string(),
            "--permission-mode",
            "dontAsk",
            "--tools",
            "",
            "--allowedTools",
            "mcp__fframes",
        ]);
        model_args(&mut cmd, composer)?;
    }
    let mut child = cmd.spawn().map_err(|e| e.to_string())?;
    let stdout = child.stdout.take().unwrap();
    let stderr = child.stderr.take().unwrap();
    let err = std::thread::spawn(move || {
        let mut tail = Vec::new();
        let mut reader = BufReader::new(stderr);
        let mut buf = [0; 4096];
        while let Ok(n) = reader.read(&mut buf) {
            if n == 0 {
                break;
            }
            tail.extend_from_slice(&buf[..n]);
            if tail.len() > 8192 {
                tail.drain(..tail.len() - 8192);
            }
        }
        String::from_utf8_lossy(&tail).into_owned()
    });
    let updates = tx.clone();
    let out = std::thread::spawn(move || {
        let mut answer = String::new();
        let mut failure = None;
        for line in BufReader::new(stdout).lines().map_while(Result::ok) {
            let Ok(v) = serde_json::from_str::<Value>(&line) else {
                continue;
            };
            let field = |k: &str| v[k].as_str().map(str::to_owned);
            let model =
                field("model").or_else(|| v["message"]["model"].as_str().map(str::to_owned));
            let effort = field("reasoning_effort").or_else(|| field("model_reasoning_effort"));
            let speed = field("speed").or_else(|| field("service_tier"));
            if model.is_some() || effort.is_some() || speed.is_some() {
                let _ = updates.send(Event::ProviderInfo(model, effort, speed));
            }
            if v["type"] == "result"
                && let Some(ms) = v["duration_api_ms"].as_u64()
            {
                let _ = updates.send(Event::ProviderApiMs(ms));
            }
            if let Some(usage) = completed_usage(&v) {
                let _ = updates.send(Event::Usage(usage));
            }
            let text = match v["type"].as_str() {
                Some("item.completed") if v["item"]["type"] == "agent_message" => {
                    v["item"]["text"].as_str().map(str::to_owned)
                }
                Some("assistant") => v["message"]["content"]
                    .as_array()
                    .map(|a| {
                        a.iter()
                            .filter_map(|v| v["text"].as_str())
                            .collect::<Vec<_>>()
                            .join("\n")
                    })
                    .filter(|s| !s.is_empty()),
                Some("result") if v["is_error"] != true => v["result"].as_str().map(str::to_owned),
                Some("result" | "error" | "turn.failed") => {
                    failure = Some(
                        v["result"]
                            .as_str()
                            .or(v["message"].as_str())
                            .or(v["error"]["message"].as_str())
                            .unwrap_or("Provider failed")
                            .to_owned(),
                    );
                    None
                }
                _ => None,
            };
            if let Some(s) = text {
                answer = s;
                let _ = updates.send(Event::Answer(answer.clone()));
            }
        }
        (answer, failure)
    });
    let stop = Arc::new(AtomicBool::new(false));
    let done = stop.clone();
    let audio_input = composer.supports_audio_input();
    std::thread::spawn(move || serve(server, path, draft, done, tx, origin, audio_input));
    let mut stdin = child.stdin.take().unwrap();
    std::thread::spawn(move || {
        let _ = stdin.write_all(input.to_string().as_bytes());
    });
    let status = loop {
        if cancel.load(Ordering::Acquire) {
            let _ = child.kill();
            let _ = child.wait();
            stop.store(true, Ordering::Release);
            return Err("Stopped".into());
        }
        match child.try_wait() {
            Ok(Some(s)) => break s,
            Ok(None) => std::thread::sleep(Duration::from_millis(40)),
            Err(e) => {
                stop.store(true, Ordering::Release);
                let _ = child.kill();
                return Err(e.to_string());
            }
        }
    };
    stop.store(true, Ordering::Release);
    let (answer, failure) = out.join().map_err(|_| "Provider output interrupted")?;
    let details = err.join().unwrap_or_default();
    let details = details
        .lines()
        .filter(|l| !l.contains("127.0.0.1") && !l.contains(" WARN "))
        .collect::<Vec<_>>()
        .join("\n");
    if !status.success() || failure.is_some() || answer.trim().is_empty() {
        return Err(format!(
            "{} · Check sign-in with {}.",
            failure.unwrap_or_else(|| if details.trim().is_empty() {
                format!("{p} returned no usable response ({status})")
            } else {
                details
            }),
            if p == "codex" {
                "codex login"
            } else {
                "claude auth login"
            }
        ));
    }
    Ok(())
}

#[cfg(test)]
#[test]
fn usage_comes_only_from_complete_provider_totals() {
    let mut event = json!({"type":"turn.completed","usage":{"input_tokens":120,"cached_input_tokens":100,"output_tokens":9,"future_field":true}});
    let usage = completed_usage(&event).unwrap();
    assert_eq!(usage.input_tokens, 120);
    assert_eq!(usage.cached_input_tokens, Some(100));
    assert_eq!(usage.uncached_input_tokens, Some(20));
    assert_eq!(usage.output_tokens, 9);
    assert_eq!(usage.reasoning_output_tokens, None);
    event["type"] = json!("item.completed");
    assert!(completed_usage(&event).is_none());
    event["type"] = json!("turn.completed");
    event["usage"] = json!({"input_tokens":0,"output_tokens":0});
    assert_eq!(completed_usage(&event).unwrap().cached_input_tokens, None);
    event["usage"] = json!({"input_tokens":-1,"output_tokens":10});
    assert!(completed_usage(&event).is_none());
    assert!(completed_usage(&json!({"type":"turn.completed"})).is_none());
}

#[cfg(test)]
mod model_tests {
    use super::*;
    use crate::agent::Composer;

    #[test]
    fn provider_flags_are_scoped_to_the_requested_model() {
        let args = |c: &Composer| {
            let mut cmd = Command::new("test");
            model_args(&mut cmd, c).unwrap();
            cmd.get_args()
                .map(|s| s.to_str().unwrap().to_owned())
                .collect::<Vec<_>>()
        };
        assert!(args(&Composer::default()).is_empty());
        let c = Composer {
            model: "sol".into(),
            effort: Some("low".into()),
            speed: Some("fast".into()),
            ..Default::default()
        };
        assert_eq!(
            args(&c),
            [
                "-m",
                "sol",
                "-c",
                r#"model_reasoning_effort="low""#,
                "-c",
                r#"service_tier="fast""#
            ]
        );
        let c = c
            .updated(
                Some("claude".into()),
                Some("opus".into()),
                Some("high".into()),
                None,
                None,
            )
            .unwrap();
        assert_eq!(args(&c), ["--model", "opus", "--effort", "high"]);
    }
}

#[test]
fn claude_uses_final_totals_without_double_counting_cache_writes() {
    let mut e = json!({"type":"assistant","usage":{"input_tokens":10,"cache_read_input_tokens":40,"cache_creation_input_tokens":20,"output_tokens":8}});
    assert!(completed_usage(&e).is_none());
    e["type"] = json!("result");
    let u = completed_usage(&e).unwrap();
    assert_eq!(
        (
            u.input_tokens,
            u.cached_input_tokens,
            u.uncached_input_tokens,
            u.cache_creation_input_tokens,
            u.output_tokens
        ),
        (70, Some(40), Some(30), Some(20), 8)
    );
    e["usage"]["input_tokens"] = json!(u64::MAX);
    assert!(completed_usage(&e).is_none());
}
