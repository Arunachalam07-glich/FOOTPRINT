//! End-to-end tests for the agent named-pipe server.

use serde_json::{json, Value};
use std::fs::{File, OpenOptions};
use std::io::{BufRead, BufReader, Write};
use std::process::{Child, Command, Stdio};
use std::sync::Mutex;
use std::time::{Duration, Instant};

static PIPE_TEST_LOCK: Mutex<()> = Mutex::new(());

fn agent_exe() -> &'static str {
    env!("CARGO_BIN_EXE_footprint-agent")
}

fn spawn_agent() -> Child {
    Command::new(agent_exe())
        .arg("--stop-on-disconnect")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("spawn agent")
}

struct Client {
    writer: File,
    reader: BufReader<File>,
}

impl Client {
    fn connect(timeout: Duration) -> Option<Client> {
        let deadline = Instant::now() + timeout;
        let path = r"\\.\pipe\footprint-agent-v1";
        loop {
            if let Ok(w) = OpenOptions::new().read(true).write(true).open(path) {
                if let Ok(r) = w.try_clone() {
                    return Some(Client {
                        writer: w,
                        reader: BufReader::new(r),
                    });
                }
            }
            if Instant::now() >= deadline {
                return None;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }

    fn send(&mut self, value: &Value) {
        let mut line = serde_json::to_vec(value).unwrap();
        line.push(b'\n');
        self.writer.write_all(&line).unwrap();
        self.writer.flush().unwrap();
    }

    fn recv(&mut self) -> Value {
        let mut line = String::new();
        self.reader.read_line(&mut line).expect("read line");
        assert!(!line.is_empty(), "pipe closed before a message arrived");
        serde_json::from_str(&line).expect("valid JSON line")
    }

    fn request(&mut self, id: u64, cmd: &str, params: Value) -> Value {
        self.send(&json!({"v": 1, "id": id, "cmd": cmd, "params": params}));
        loop {
            let msg = self.recv();
            if msg.get("id").and_then(Value::as_u64) == Some(id) {
                return msg;
            }
        }
    }
}

fn wait_exit(child: &mut Child, timeout: Duration) -> bool {
    let deadline = Instant::now() + timeout;
    loop {
        if let Ok(Some(_)) = child.try_wait() {
            return true;
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            return false;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

#[test]
#[allow(unused_assignments)]
fn pipe_roundtrip_and_graceful_exit() {
    let _guard = PIPE_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    // Skip if an interactive agent is already running on this machine.
    if OpenOptions::new()
        .read(true)
        .write(true)
        .open(r"\\.\pipe\footprint-agent-v1")
        .is_ok()
    {
        eprintln!("skipping pipe test: an agent is already running");
        return;
    }

    let mut child = spawn_agent();
    let mut client = match Client::connect(Duration::from_secs(15)) {
        Some(c) => c,
        None => {
            let _ = child.kill();
            panic!("agent did not open its named pipe");
        }
    };

    eprintln!("connected");
    // hello
    let hello = client.request(1, "hello", json!({}));
    eprintln!("hello ok");
    assert_eq!(hello["ok"], true, "hello response: {}", hello);
    assert_eq!(hello["result"]["protocolVersion"], 1);
    assert_eq!(hello["result"]["agent"], "footprint-agent");

    // unknown command → structured error with the same request id
    let bad = client.request(2, "nope", json!({}));
    assert_eq!(bad["ok"], false);
    assert_eq!(bad["error"]["code"], "unknown_command");
    eprintln!("bad command ok");

    // overview state becomes ready
    let deadline = Instant::now() + Duration::from_secs(15);
    let mut overview = Value::Null;
    let mut id = 3;
    loop {
        overview = client.request(id, "get_overview", json!({}));
        id += 1;
        if overview["ok"] == true || Instant::now() >= deadline {
            break;
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    assert_eq!(overview["ok"], true, "overview response: {}", overview);
    eprintln!("overview ok");
    assert!(
        overview["result"]["memory"]["totalBytes"]
            .as_u64()
            .unwrap_or(0)
            > 0
    );
    assert!(overview["result"]["history"]["samples"].is_array());

    // subscription pushes state events
    let sub = client.request(id, "subscribe", json!({}));
    id += 1;
    assert_eq!(sub["ok"], true);
    eprintln!("subscribed");
    let mut got_event = false;
    let deadline = Instant::now() + Duration::from_secs(12);
    while Instant::now() < deadline {
        let msg = client.recv();
        if msg.get("event").and_then(Value::as_str) == Some("state") {
            assert!(msg["data"]["seq"].as_u64().unwrap_or(0) > 0);
            got_event = true;
            break;
        }
    }
    assert!(got_event, "no state event pushed after subscribe");
    eprintln!("event ok");

    // monitoring can be paused and resumed
    let paused = client.request(id, "set_monitoring", json!({"enabled": false}));
    id += 1;
    assert_eq!(paused["ok"], true);
    assert_eq!(paused["result"]["monitoringEnabled"], false);
    let resumed = client.request(id, "set_monitoring", json!({"enabled": true}));
    assert_eq!(resumed["ok"], true);
    assert_eq!(resumed["result"]["monitoringEnabled"], true);
    eprintln!("monitoring toggle ok");

    // missing parameter → structured validation error
    let invalid = client.request(999, "set_monitoring", json!({}));
    assert_eq!(invalid["ok"], false);
    assert_eq!(invalid["error"]["code"], "invalid_params");

    // Dropping the last client stops a --stop-on-disconnect agent after the grace period.
    drop(client);
    eprintln!("client dropped");
    assert!(
        wait_exit(&mut child, Duration::from_secs(10)),
        "agent did not exit after the last client disconnected"
    );
}

#[test]
fn second_agent_detects_running_instance() {
    let _guard = PIPE_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    if OpenOptions::new()
        .read(true)
        .write(true)
        .open(r"\\.\pipe\footprint-agent-v1")
        .is_ok()
    {
        eprintln!("skipping duplicate-agent test: an agent is already running");
        return;
    }
    let mut first = spawn_agent();
    let client = Client::connect(Duration::from_secs(15));
    assert!(client.is_some(), "first agent did not open its named pipe");
    // Second agent should exit quickly with code 0 ("agent already running").
    let mut second = spawn_agent();
    assert!(
        wait_exit(&mut second, Duration::from_secs(10)),
        "second agent did not exit"
    );
    drop(client);
    let _ = wait_exit(&mut first, Duration::from_secs(10));
}
