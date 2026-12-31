//! FOOTPRINT monitoring agent.
//!
//! Owns the read-only monitoring session (scheduler, guard engine, metadata
//! cache, batched SQLite writes) and exposes it to native frontends over a
//! local named pipe. The agent never changes Windows configuration or other
//! applications.

pub mod monitor;

use footprint_ipc::{
    encode_line, param_bool, parse_request_detailed, ErrorBody, Event, Request, Response,
    MAX_REQUEST_BYTES, MAX_RESPONSE_BYTES, PROTOCOL_VERSION,
};
use monitor::{SharedState, WorkerCommand};
use serde_json::{json, Value};
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{channel, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub const AGENT_VERSION: &str = env!("CARGO_PKG_VERSION");
/// Remember recent request ids per connection to reject duplicate or replayed ids.
const REQUEST_WINDOW: usize = 32;

#[derive(Default)]
pub struct AgentOptions {
    /// Exit shortly after the last frontend disconnects (used when background
    /// monitoring is disabled in the frontend preferences).
    pub stop_on_disconnect: bool,
    /// Optional automatic stop after this many seconds (benchmarking).
    pub duration_secs: Option<u64>,
}

struct ConnectionContext {
    shared: Arc<Mutex<SharedState>>,
    commands: Sender<WorkerCommand>,
    clients: Arc<AtomicUsize>,
    last_empty: Arc<Mutex<Option<Instant>>>,
}

fn build_hello(state: &Option<Value>) -> Value {
    let computer = state
        .as_ref()
        .and_then(|s| s.get("computerName"))
        .and_then(Value::as_str)
        .map(str::to_string)
        .unwrap_or_else(|| std::env::var("COMPUTERNAME").unwrap_or_else(|_| "This PC".to_string()));
    json!({
        "agent": "footprint-agent",
        "protocolVersion": PROTOCOL_VERSION,
        "agentVersion": AGENT_VERSION,
        "pid": std::process::id(),
        "computerName": computer,
        "capabilities": ["overview", "scan_now", "set_monitoring", "subscribe"],
    })
}

fn handle_request(req: &Request, ctx: &ConnectionContext) -> (Response, Option<bool>) {
    // `Some(true)` = subscribe, `Some(false)` = unsubscribe, `None` = unchanged.
    match req.cmd.as_str() {
        "hello" => {
            let state = ctx.shared.lock().ok().and_then(|g| g.state.clone());
            (Response::ok(req.id, build_hello(&state)), None)
        }
        "get_overview" => {
            let state = ctx.shared.lock().ok().and_then(|g| g.state.clone());
            match state {
                Some(value) => (Response::ok(req.id, value), None),
                None => (
                    Response::err(
                        req.id,
                        ErrorBody::new("not_ready", "monitoring state is not ready yet"),
                    ),
                    None,
                ),
            }
        }
        "subscribe" => (
            Response::ok(req.id, json!({ "subscribed": true })),
            Some(true),
        ),
        "unsubscribe" => (
            Response::ok(req.id, json!({ "subscribed": false })),
            Some(false),
        ),
        "scan_now" => {
            let (tx, rx) = channel();
            if ctx
                .commands
                .send(WorkerCommand::ScanNow { reply: tx })
                .is_err()
            {
                return (
                    Response::err(
                        req.id,
                        ErrorBody::new("internal", "monitoring worker is not available"),
                    ),
                    None,
                );
            }
            match rx.recv_timeout(Duration::from_secs(90)) {
                Ok(Ok(value)) => (Response::ok(req.id, value), None),
                Ok(Err(e)) => (
                    Response::err(req.id, ErrorBody::new("scan_failed", e)),
                    None,
                ),
                Err(_) => (
                    Response::err(
                        req.id,
                        ErrorBody::new("timeout", "scan did not finish in time"),
                    ),
                    None,
                ),
            }
        }
        "set_monitoring" => {
            let Some(enabled) = param_bool(&req.params, "enabled") else {
                return (
                    Response::err(
                        req.id,
                        ErrorBody::new("invalid_params", "expected boolean parameter 'enabled'"),
                    ),
                    None,
                );
            };
            let (tx, rx) = channel();
            if ctx
                .commands
                .send(WorkerCommand::SetMonitoring { enabled, reply: tx })
                .is_err()
            {
                return (
                    Response::err(
                        req.id,
                        ErrorBody::new("internal", "monitoring worker is not available"),
                    ),
                    None,
                );
            }
            match rx.recv_timeout(Duration::from_secs(10)) {
                Ok(Ok(value)) => (Response::ok(req.id, value), None),
                Ok(Err(e)) => (
                    Response::err(req.id, ErrorBody::new("invalid_request", e)),
                    None,
                ),
                Err(_) => (
                    Response::err(
                        req.id,
                        ErrorBody::new("timeout", "monitoring worker did not respond"),
                    ),
                    None,
                ),
            }
        }
        other => (
            Response::err(
                req.id,
                ErrorBody::new("unknown_command", format!("unknown command '{}'", other)),
            ),
            None,
        ),
    }
}

fn handle_connection(
    mut conn: footprint_ipc::transport::PipeConnection,
    ctx: Arc<ConnectionContext>,
) {
    let mut subscribed = false;
    let mut last_seq: u64 = 0;
    let mut last_push = Instant::now() - Duration::from_secs(1);
    let mut seen: VecDeque<u64> = VecDeque::new();

    loop {
        // Read everything currently available without blocking.
        loop {
            match conn.bytes_available() {
                Ok(0) => break,
                Ok(_) => match conn.read_once() {
                    Ok(0) => break,
                    Ok(_) => continue,
                    Err(_) => break,
                },
                Err(_) => {
                    // Broken pipe or other read error: client is gone.
                    conn_disconnected(&ctx);
                    return;
                }
            }
        }
        if conn.is_disconnected() {
            conn_disconnected(&ctx);
            return;
        }

        // Process complete request lines.
        loop {
            match conn.lines.next_line(MAX_REQUEST_BYTES) {
                Ok(Some(line)) => {
                    if line.iter().all(|b| b.is_ascii_whitespace()) {
                        continue;
                    }
                    let req = match parse_request_detailed(&line) {
                        Ok(r) => r,
                        Err((req_id, err)) => {
                            let _ = conn.send_bytes(
                                &encode_line(&Response::err(req_id, err), MAX_RESPONSE_BYTES)
                                    .unwrap_or_default(),
                            );
                            continue;
                        }
                    };
                    if seen.contains(&req.id) {
                        let err = Response::err(
                            req.id,
                            ErrorBody::new("duplicate_request", "request id was already used"),
                        );
                        let _ = conn
                            .send_bytes(&encode_line(&err, MAX_RESPONSE_BYTES).unwrap_or_default());
                        continue;
                    }
                    seen.push_back(req.id);
                    while seen.len() > REQUEST_WINDOW {
                        seen.pop_front();
                    }
                    let (resp, sub) = handle_request(&req, &ctx);
                    if let Some(flag) = sub {
                        subscribed = flag;
                        if subscribed {
                            last_seq = 0;
                        }
                    }
                    if conn
                        .send_bytes(&encode_line(&resp, MAX_RESPONSE_BYTES).unwrap_or_default())
                        .is_err()
                    {
                        conn_disconnected(&ctx);
                        return;
                    }
                }
                Ok(None) => break,
                Err(err) => {
                    let _ = conn.send_bytes(
                        &encode_line(&Response::err(0, err), MAX_RESPONSE_BYTES)
                            .unwrap_or_default(),
                    );
                    conn_disconnected(&ctx);
                    return;
                }
            }
        }

        // Push state updates to subscribed clients (at most about 3 per second).
        if subscribed && last_push.elapsed() >= Duration::from_millis(350) {
            let snapshot = ctx.shared.lock().ok().and_then(|g| {
                if g.seq != last_seq {
                    g.state.clone().map(|s| (g.seq, s))
                } else {
                    None
                }
            });
            if let Some((seq, value)) = snapshot {
                last_seq = seq;
                last_push = Instant::now();
                let event = Event::state(value);
                if conn
                    .send_bytes(&encode_line(&event, MAX_RESPONSE_BYTES).unwrap_or_default())
                    .is_err()
                {
                    conn_disconnected(&ctx);
                    return;
                }
            }
        }

        std::thread::sleep(Duration::from_millis(60));
    }
}

fn conn_disconnected(ctx: &ConnectionContext) {
    let remaining = ctx.clients.fetch_sub(1, Ordering::SeqCst).saturating_sub(1);
    if remaining == 0 {
        if let Ok(mut guard) = ctx.last_empty.lock() {
            *guard = Some(Instant::now());
        }
    }
}

fn pipe_exists() -> bool {
    use std::os::windows::fs::OpenOptionsExt;
    // Opening an existing local pipe succeeds immediately; a missing pipe fails.
    std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .custom_flags(0)
        .open(footprint_ipc::transport::pipe_path())
        .is_ok()
}

/// Run the agent until stopped. Returns `Err` when another agent already owns
/// the pipe.
pub fn run(options: AgentOptions) -> Result<(), String> {
    if pipe_exists() {
        return Err("agent already running".to_string());
    }
    let cfg = footprint_memory::load_config();
    let shared: Arc<Mutex<SharedState>> = Arc::new(Mutex::new(SharedState::default()));
    let (cmd_tx, cmd_rx) = channel::<WorkerCommand>();
    let stop = Arc::new(AtomicBool::new(false));
    let bench_json_path = std::env::var("FOOTPRINT_BENCH_JSON").ok();
    let worker = monitor::spawn_worker(
        cfg,
        shared.clone(),
        cmd_rx,
        stop.clone(),
        options.duration_secs,
        bench_json_path,
    );

    let listener = footprint_ipc::transport::PipeListener::bind()?;
    let clients = Arc::new(AtomicUsize::new(0));
    let any_client_seen = Arc::new(AtomicBool::new(false));
    let last_empty: Arc<Mutex<Option<Instant>>> = Arc::new(Mutex::new(None));

    let accept_stop = stop.clone();
    let accept_clients = clients.clone();
    let accept_seen = any_client_seen.clone();
    let accept_empty = last_empty.clone();
    std::thread::Builder::new()
        .name("footprint-agent-accept".to_string())
        .spawn(move || loop {
            match listener.accept() {
                Ok(conn) => {
                    if accept_stop.load(Ordering::SeqCst) {
                        break;
                    }
                    accept_clients.fetch_add(1, Ordering::SeqCst);
                    accept_seen.store(true, Ordering::SeqCst);
                    let ctx = Arc::new(ConnectionContext {
                        shared: shared.clone(),
                        commands: cmd_tx.clone(),
                        clients: accept_clients.clone(),
                        last_empty: accept_empty.clone(),
                    });
                    let _ = std::thread::Builder::new()
                        .name("footprint-agent-client".to_string())
                        .spawn(move || handle_connection(conn, ctx));
                }
                Err(e) => {
                    if e == "pipe already exists" {
                        accept_stop.store(true, Ordering::SeqCst);
                    }
                    break;
                }
            }
        })
        .map_err(|e| format!("failed to start accept loop: {}", e))?;

    // Main loop: wait for the stop flag, or for the disconnect grace period
    // when running in stop-on-disconnect mode.
    let started = Instant::now();
    while !stop.load(Ordering::SeqCst) {
        if let Some(secs) = options.duration_secs {
            if started.elapsed() >= Duration::from_secs(secs.max(1)) {
                stop.store(true, Ordering::SeqCst);
                break;
            }
        }
        if options.stop_on_disconnect
            && any_client_seen.load(Ordering::SeqCst)
            && clients.load(Ordering::SeqCst) == 0
        {
            let elapsed = last_empty.lock().ok().and_then(|g| *g).map(|t| t.elapsed());
            if elapsed.is_some_and(|d| d >= Duration::from_millis(1500)) {
                stop.store(true, Ordering::SeqCst);
                break;
            }
        }
        std::thread::sleep(Duration::from_millis(100));
    }

    // Graceful shutdown: the worker flushes pending rows and closes the session.
    let _ = worker.join();
    Ok(())
}

/// Test helper: execute one request against an in-memory context without a pipe.
#[cfg(test)]
mod tests {
    use super::*;

    fn test_context() -> (ConnectionContext, std::sync::mpsc::Receiver<WorkerCommand>) {
        let (tx, rx) = channel();
        (
            ConnectionContext {
                shared: Arc::new(Mutex::new(SharedState {
                    seq: 1,
                    state: Some(json!({
                        "seq": 1,
                        "computerName": "TEST-PC",
                        "memory": { "loadPercent": 12 }
                    })),
                })),
                commands: tx,
                clients: Arc::new(AtomicUsize::new(1)),
                last_empty: Arc::new(Mutex::new(None)),
            },
            rx,
        )
    }

    fn req(cmd: &str, params: Value) -> Request {
        Request {
            v: PROTOCOL_VERSION,
            id: 1,
            cmd: cmd.to_string(),
            params,
        }
    }

    #[test]
    fn hello_returns_identity() {
        let (ctx, _rx) = test_context();
        let (resp, _) = handle_request(&req("hello", json!({})), &ctx);
        assert!(resp.ok);
        let result = resp.result.unwrap();
        assert_eq!(result["protocolVersion"], 1);
        assert_eq!(result["computerName"], "TEST-PC");
    }

    #[test]
    fn get_overview_returns_state() {
        let (ctx, _rx) = test_context();
        let (resp, _) = handle_request(&req("get_overview", json!({})), &ctx);
        assert!(resp.ok);
        assert_eq!(resp.result.unwrap()["memory"]["loadPercent"], 12);
    }

    #[test]
    fn get_overview_not_ready() {
        let (ctx, _rx) = test_context();
        *ctx.shared.lock().unwrap() = SharedState::default();
        let (resp, _) = handle_request(&req("get_overview", json!({})), &ctx);
        assert!(!resp.ok);
        assert_eq!(resp.error.unwrap().code, "not_ready");
    }

    #[test]
    fn set_monitoring_validates_params() {
        let (ctx, rx) = test_context();
        let (resp, _) = handle_request(&req("set_monitoring", json!({})), &ctx);
        assert!(!resp.ok);
        assert_eq!(resp.error.unwrap().code, "invalid_params");
        drop(rx);
    }

    #[test]
    fn set_monitoring_reaches_worker() {
        let (ctx, rx) = test_context();
        let worker = std::thread::spawn(move || match rx.recv().unwrap() {
            WorkerCommand::SetMonitoring { enabled, reply } => {
                assert!(!enabled);
                let _ = reply.send(Ok(json!({ "monitoringEnabled": false })));
            }
            _ => panic!("unexpected command"),
        });
        let (resp, _) = handle_request(&req("set_monitoring", json!({ "enabled": false })), &ctx);
        worker.join().unwrap();
        assert!(resp.ok);
        assert_eq!(resp.result.unwrap()["monitoringEnabled"], false);
    }

    #[test]
    fn subscribe_flags_are_returned() {
        let (ctx, _rx) = test_context();
        let (resp, sub) = handle_request(&req("subscribe", json!({})), &ctx);
        assert!(resp.ok);
        assert_eq!(sub, Some(true));
        let (resp, sub) = handle_request(&req("unsubscribe", json!({})), &ctx);
        assert!(resp.ok);
        assert_eq!(sub, Some(false));
    }

    #[test]
    fn unknown_command_is_structured_error() {
        let (ctx, _rx) = test_context();
        let (resp, _) = handle_request(&req("kill_everything", json!({})), &ctx);
        assert!(!resp.ok);
        assert_eq!(resp.error.unwrap().code, "unknown_command");
    }
}
