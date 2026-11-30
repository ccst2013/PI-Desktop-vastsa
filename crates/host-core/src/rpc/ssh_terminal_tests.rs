use super::*;
use base64::{engine::general_purpose::STANDARD as B64, Engine};

struct Fixture {
    _dir: tempfile::TempDir,
    state: Arc<Mutex<AppState>>,
    session_id: String,
    terminal: Handle,
}
impl Fixture {
    async fn new(permission: &str) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let mut app = AppState::open(&dir.path().join("data")).unwrap();
        app.handshook = true;
        let summary = sessions::create_session_with_options(
            &app.db,
            sessions::SessionCreateOptions {
                mode: Some("agent".into()),
                permission_mode: Some(permission.into()),
                ..Default::default()
            },
        )
        .unwrap();
        terminal::storage::bind(&app.db, &summary.id, "fixture").unwrap();
        let terminal = terminal::process::fixture(&summary.id, "bash", dir.path()).unwrap();
        app.ssh_terminals
            .sessions
            .insert(summary.id.clone(), terminal.clone());
        let f = Self {
            _dir: dir,
            state: Arc::new(Mutex::new(app)),
            session_id: summary.id,
            terminal,
        };
        f.ready().await;
        f
    }
    async fn ready(&self) {
        let notify = self.terminal.lock().unwrap().changed.clone();
        tokio::time::timeout(Duration::from_secs(8), async {
            loop {
                let changed = notify.notified();
                tokio::pin!(changed);
                changed.as_mut().enable();
                if self.terminal.lock().unwrap().snapshot.phase == "ready" {
                    return;
                }
                changed.await;
            }
        })
        .await
        .unwrap();
    }
    fn params(&self, command: &str) -> Value {
        json!({"sessionId":self.session_id,"toolCallId":uuid::Uuid::new_v4(),"toolName":"TerminalShell",
            "mode":"agent","args":{"command":command},"terminalContext":self.terminal.lock().unwrap().snapshot.context})
    }
    async fn rpc(&self, method: &str, params: Value) -> Result<Value, JsonRpcError> {
        handle_request(
            self.state.clone(),
            method,
            params,
            mpsc::unbounded_channel().0,
        )
        .await
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        self.terminal.lock().unwrap().close();
    }
}

#[tokio::test]
async fn ssh_terminal_host_filters_and_rejects_local_execution_paths() {
    let f = Fixture::new("auto").await;
    let defs = f
        .rpc("tools.list", json!({"sessionId":f.session_id}))
        .await
        .unwrap();
    assert_eq!(defs["tools"].as_array().unwrap().len(), 1);
    assert_eq!(defs["tools"][0]["name"], "TerminalShell");
    for tool in [
        "Bash",
        "Read",
        "Glob",
        "Grep",
        "Write",
        "Edit",
        "Browser",
        "Computer",
        "plugin_tool",
        "mcp_tool",
    ] {
        let mut params = f.params("printf forbidden");
        params["toolName"] = json!(tool);
        assert_eq!(
            f.rpc("tools.execute", params)
                .await
                .unwrap_err()
                .data
                .unwrap()["errorCode"],
            "CAPABILITY_UNAVAILABLE"
        );
    }
    // Real method names. The previous list named a non-existent
    // `tools.fileBatchCreate`, so this loop never exercised the batch guard.
    for method in [
        "tools.workspaceExecute",
        "tools.fileBatchRegister",
        "computer.execute",
        "backgroundJobs.create",
        "backgroundContinuations.create",
        "plugins.execute",
    ] {
        assert_eq!(
            f.rpc(method, f.params("printf forbidden"))
                .await
                .unwrap_err()
                .data
                .unwrap()["errorCode"],
            "CAPABILITY_UNAVAILABLE"
        );
    }
    let result = f
        .rpc(
            "tools.execute",
            f.params("export AIE_RPC=shared; printf '%s' \"$AIE_RPC\""),
        )
        .await
        .unwrap();
    assert_eq!(result["ok"], true, "{result}");
    assert!(result["content"]["output"]
        .as_str()
        .unwrap()
        .contains("shared"));
    let second = f
        .rpc("tools.execute", f.params("printf '%s' \"$AIE_RPC\""))
        .await
        .unwrap();
    assert!(second["content"]["output"]
        .as_str()
        .unwrap()
        .contains("shared"));
}

#[tokio::test]
async fn ssh_terminal_capability_probes_answer_instead_of_failing_the_turn() {
    let f = Fixture::new("auto").await;
    // A bound session has no local file tools, so the probe must answer and the
    // runtime must degrade instead of surfacing a turn-ending capability error.
    let caps = f
        .rpc(
            "tools.fileBatchCapabilities",
            json!({"sessionId": f.session_id}),
        )
        .await
        .unwrap();
    assert_eq!(caps["version"], 1);
    assert_eq!(caps["supported"], false, "{caps}");
    // Batch registration stays refused: the probe answer must not become a grant.
    assert_eq!(
        f.rpc(
            "tools.fileBatchRegister",
            json!({"sessionId": f.session_id, "batchId": "b", "ordinal": 0,
                "toolCallId": "c", "toolName": "Edit", "args": {}}),
        )
        .await
        .unwrap_err()
        .data
        .unwrap()["errorCode"],
        "CAPABILITY_UNAVAILABLE"
    );
}

#[tokio::test]
async fn ssh_terminal_user_input_revokes_pending_approval_without_execution() {
    let f = Fixture::new("ask").await;
    let params = f.params("export AIE_MUST_NOT_RUN=yes");
    let (tx, mut rx) = mpsc::unbounded_channel();
    let call = tokio::spawn(handle_request(f.state.clone(), "tools.execute", params, tx));
    let request = tokio::time::timeout(Duration::from_secs(4), async {
        loop {
            let event: Value = serde_json::from_str(&rx.recv().await.unwrap()).unwrap();
            if event["method"] == "permissions.request" {
                return event;
            }
        }
    })
    .await
    .unwrap();
    assert_eq!(request["params"]["toolName"], "TerminalShell");
    assert_eq!(
        request["params"]["argsPreview"]["terminal"]["sessionId"],
        f.session_id
    );
    f.terminal
        .lock()
        .unwrap()
        .user_input("printf user\r")
        .unwrap();
    let result = tokio::time::timeout(Duration::from_secs(4), call)
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    assert_eq!(result["errorCode"], "TERMINAL_CONTEXT_CHANGED");
    f.ready().await;
    assert!(f.terminal.lock().unwrap().active.is_none());
    assert!(f.terminal.lock().unwrap().reservation.is_none());
}

#[tokio::test]
async fn ssh_terminal_stale_generations_and_unsupported_arguments_are_rejected() {
    let f = Fixture::new("auto").await;
    for method in [
        "sshTerminal.input",
        "sshTerminal.resize",
        "sshTerminal.interrupt",
        "sshTerminal.close",
    ] {
        let error = f
            .rpc(
                method,
                json!({"sessionId":f.session_id,"generation":"old","data":"exit\r"}),
            )
            .await
            .unwrap_err();
        assert_eq!(error.data.unwrap()["errorCode"], "TERMINAL_CONTEXT_CHANGED");
    }
    let mut params = f.params("printf forbidden");
    params["args"]["runInBackground"] = json!(true);
    assert_eq!(
        f.rpc("tools.execute", params)
            .await
            .unwrap_err()
            .data
            .unwrap()["errorCode"],
        "INVALID_PARAMS"
    );
    let attach = f
        .rpc("sshTerminal.attach", json!({"sessionId":f.session_id}))
        .await
        .unwrap();
    // The screen is the authoritative rebuild state; history is only a fallback.
    let screen = attach["screen"].as_str().unwrap_or_default();
    assert!(
        !screen.is_empty(),
        "attach must return a rebuildable screen"
    );
    assert!(attach["rows"].as_u64().unwrap_or(0) > 0);
    assert!(attach["cols"].as_u64().unwrap_or(0) > 0);
    let bytes = B64.decode(attach["replay"].as_str().unwrap()).unwrap();
    assert!(!bytes.is_empty());
    let generation = f
        .terminal
        .lock()
        .unwrap()
        .snapshot
        .context
        .generation
        .clone();
    f.rpc(
        "sshTerminal.close",
        json!({"sessionId":f.session_id,"generation":generation}),
    )
    .await
    .unwrap();
    let closed = f
        .rpc("sshTerminal.attach", json!({"sessionId":f.session_id}))
        .await
        .unwrap();
    assert_eq!(closed["snapshot"]["phase"], "disconnected");
    assert!(f
        .rpc("tools.execute", f.params("printf forbidden"))
        .await
        .is_err());
}

#[tokio::test]
async fn ssh_terminal_exit_reports_unknown_and_never_replays() {
    let f = Fixture::new("auto").await;
    let result = f.rpc("tools.execute", f.params("exit")).await.unwrap();
    assert_eq!(result["errorCode"], "TERMINAL_RESULT_UNKNOWN");
    assert_eq!(result["content"]["status"], "unknown");
    assert!(f
        .rpc("tools.execute", f.params("printf forbidden"))
        .await
        .is_err());
}

#[tokio::test]
async fn ssh_terminal_fork_inherits_isolation_but_not_execution_authority() {
    let f = Fixture::new("auto").await;
    let fork = f
        .rpc("session.fork", json!({"sessionId":f.session_id}))
        .await
        .unwrap();
    assert_eq!(fork["session"]["sshTerminal"]["connectionId"], "fixture");
    let id = fork["session"]["id"].as_str().unwrap();
    let denied = f.rpc("tools.execute", json!({"sessionId":id,"toolCallId":uuid::Uuid::new_v4(),"toolName":"Bash","mode":"agent","args":{"command":"printf forbidden"}})).await.unwrap_err();
    assert_eq!(denied.data.unwrap()["errorCode"], "CAPABILITY_UNAVAILABLE");
    assert_eq!(
        f.rpc(
            "session.moveProject",
            json!({"sessionId":f.session_id,"projectPath":"/tmp"})
        )
        .await
        .unwrap_err()
        .data
        .unwrap()["errorCode"],
        "CAPABILITY_UNAVAILABLE"
    );
    f.rpc("session.delete", json!({"id":f.session_id}))
        .await
        .unwrap();
    assert_eq!(f.terminal.lock().unwrap().snapshot.phase, "disconnected");
}

#[test]
fn ssh_terminal_rpc_budget_covers_its_effective_timeout() {
    let budget = super::super::request_budget_ms(
        "tools.execute",
        &json!({"toolName":"TerminalShell","args":{"timeout":21600}}),
    )
    .unwrap();
    assert!(budget > 21_600_000);
}
