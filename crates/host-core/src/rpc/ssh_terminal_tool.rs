//! TerminalShell admission never enters the local tools runner or pi-host relay.
use super::*;
use crate::ssh_terminal::{self as terminal, session::Handle, types::Stamp};
use base64::{engine::general_purpose::STANDARD as B64, Engine};
use std::collections::HashMap;

pub(super) fn definition() -> Value {
    json!({"name":"TerminalShell","description":"Execute serially in the current shared SSH Shell; no local fallback",
        "risk":"high","parameters":{"type":"object","additionalProperties":false,
            "properties":{"command":{"type":"string","minLength":1,"maxLength":24000},"timeout":{"type":"integer","minimum":1,"maximum":21600}},"required":["command"]}})
}

pub(super) fn request_budget_ms(params: &Value) -> u64 {
    params
        .get("args")
        .and_then(|args| args.get("timeout"))
        .and_then(Value::as_u64)
        .unwrap_or(60)
        .clamp(1, 21600)
        .saturating_mul(1000)
        .saturating_add(RPC_PERMISSION_WAIT_CAP_MS)
        .saturating_add(RPC_TOOL_BUDGET_GRACE_MS)
}

fn failure(
    p: &ToolsExecuteParams,
    code: &str,
    message: &str,
    started: std::time::Instant,
) -> Value {
    json!({"toolCallId":p.tool_call_id,"ok":false,"isError":true,"errorCode":code,
        "content":{"error":message,"code":code},"durationMs":started.elapsed().as_millis() as u64})
}
fn lock(
    handle: &Handle,
) -> Result<std::sync::MutexGuard<'_, terminal::session::Session>, JsonRpcError> {
    handle
        .lock()
        .map_err(|_| rpc_err(1000, "Terminal state lock failed", "INTERNAL"))
}

pub(super) async fn execute(
    state: Arc<Mutex<AppState>>,
    params: Value,
    tx: mpsc::UnboundedSender<String>,
) -> Result<Value, JsonRpcError> {
    let started = std::time::Instant::now();
    let p: ToolsExecuteParams = serde_json::from_value(params.clone())
        .map_err(|_| rpc_err(1002, "Invalid terminal tool call", "INVALID_PARAMS"))?;
    let stamp: Stamp = serde_json::from_value(
        params
            .get("terminalContext")
            .cloned()
            .unwrap_or(Value::Null),
    )
    .map_err(|_| rpc_err(1002, "Host terminal context is required", "INVALID_PARAMS"))?;
    let command = p
        .args
        .get("command")
        .and_then(Value::as_str)
        .ok_or_else(|| rpc_err(1002, "Command required", "INVALID_PARAMS"))?;
    if !p.args.as_object().is_some_and(|args| {
        args.keys()
            .all(|key| matches!(key.as_str(), "command" | "timeout"))
    }) || p.args.get("timeout").is_some_and(|value| {
        value
            .as_u64()
            .is_none_or(|seconds| !(1..=21600).contains(&seconds))
    }) {
        return Err(rpc_err(
            1002,
            "Only command and bounded timeout are supported",
            "INVALID_PARAMS",
        ));
    }
    terminal::shell::command(&p.tool_call_id, command).map_err(ssh_terminal::error)?;
    if p.tool_name != "TerminalShell"
        || p.delegation_id.is_some()
        || p.write_scope.is_some()
        || p.run_in_background
        || p.permission_scope.is_some()
        || p.mode_gate.is_some()
    {
        return Err(rpc_err(
            1003,
            "Unsupported terminal execution scope",
            "CAPABILITY_UNAVAILABLE",
        ));
    }
    let (handle, mut cancellation, authorization, permission_mode) = {
        let mut st = state.lock().await;
        if terminal::storage::binding(&st.db, &p.session_id)
            .map_err(ssh_terminal::error)?
            .is_none()
        {
            return Err(rpc_err(
                1003,
                "Session has no SSH terminal binding",
                "TERMINAL_UNBOUND",
            ));
        }
        let authorization = crate::mode_runs::authorization(&st.db, &p.session_id)
            .map_err(|e| rpc_err(1000, e.to_string(), "INTERNAL"))?
            .ok_or_else(|| rpc_err(1007, "Session not found", "SESSION_NOT_FOUND"))?;
        if authorization.permission_mode() != "agent" {
            return Ok(failure(
                &p,
                "TOOL_DISABLED_IN_PLAN",
                "TerminalShell requires Agent mode",
                started,
            ));
        }
        let handle = st
            .ssh_terminals
            .get(&p.session_id)
            .map_err(ssh_terminal::error)?;
        let permission_mode = sessions::session_permission_mode(&st.db, &p.session_id)
            .map_err(|e| rpc_err(1000, e.to_string(), "INTERNAL"))?
            .filter(|m| m != "inherit")
            .or_else(|| {
                st.db.get_setting("app").ok().flatten().and_then(|v| {
                    v.get("defaultPermissionMode")
                        .and_then(Value::as_str)
                        .map(str::to_string)
                })
            })
            .unwrap_or_else(|| "ask".into());
        let cancellation = st
            .register_tool_cancellation(&p.session_id, &p.tool_call_id, "TerminalShell")
            .map_err(|code| rpc_err(1008, "Terminal tool already active", &code))?;
        (handle, cancellation, authorization, permission_mode)
    };
    let result: Result<Value,JsonRpcError> = async {
        if *cancellation.borrow() { return Ok(failure(&p,"TOOL_ABORTED","Terminal tool cancelled before execution",started)); }
        lock(&handle)?.reserve(&stamp,&p.tool_call_id).map_err(ssh_terminal::error)?;
        let notify = lock(&handle)?.changed.clone();
        let (decision, request, receiver) = {
            let mut st = state.lock().await;
            // Session grants are intentionally excluded; nested targets cannot inherit them.
            let grants = HashMap::new();
            let decision = if permission_mode == "auto" { st.permissions.evaluate_auto_with_permission_mode_and_risk_and_path(PermissionEvaluationParams {
                session_id:&p.session_id,tool_name:"TerminalShell",mode:authorization.permission_mode(),
                permission_mode:&permission_mode,session_grants:&grants,declared_risk:Some("high"),
                requires_external_path_permission:false,plan_safe_actions:None,
            }) } else { None };
            if decision.is_some() { (decision,None,None) } else {
                let environment = lock(&handle)?.snapshot.clone();
                let (request,receiver) = st.permissions.create_request_with_risk_and_shell(crate::permissions::PermissionRequestParams {
                    session_id:&p.session_id,tool_call_id:&p.tool_call_id,tool_name:"TerminalShell",
                    args_preview:json!({"command":command,"terminal":environment}),
                    reason:"Runs a command in the current shared SSH Shell; target changes invalidate approval",
                    declared_risk:Some("high"),command_shell_id:None,
                });
                st.register_pending_permission(&request.request_id,&p.session_id,&p.tool_call_id);
                (None,Some(request),Some(receiver))
            }
        };
        if let Some(request) = &request { send_notification(&tx,"permissions.request",json!(request)); }
        let decision = if let Some(decision) = decision { decision } else if let Some(receiver) = receiver {
            tokio::pin!(receiver);
            loop {
                let changed = notify.notified();
                tokio::pin!(changed);
                changed.as_mut().enable();
                if !lock(&handle)?.reservation_current(&stamp,&p.tool_call_id) {
                    return Ok(failure(&p,"TERMINAL_CONTEXT_CHANGED","Terminal changed while waiting for approval",started));
                }
                tokio::select! {
                    decision = &mut receiver => break decision.unwrap_or(PermissionDecision::Deny),
                    _ = changed => {},
                    _ = cancellation.changed() => return Ok(failure(&p,"TOOL_ABORTED","Terminal approval cancelled",started)),
                }
            }
        } else { PermissionDecision::Deny };
        if matches!(decision,PermissionDecision::Deny) { return Ok(failure(&p,"TOOL_DENIED","Terminal command was denied",started)); }
        if *cancellation.borrow() { return Ok(failure(&p,"TOOL_ABORTED","Terminal execution cancelled",started)); }
        {
            let st = state.lock().await;
            if st.shutting_down || crate::mode_runs::authorization(&st.db,&p.session_id)
                .map_err(|e|rpc_err(1000,e.to_string(),"INTERNAL"))?.as_ref() != Some(&authorization)
            { return Ok(failure(&p,"TERMINAL_CONTEXT_CHANGED","Session authority changed",started)); }
        }
        lock(&handle)?.begin(&stamp,&p.tool_call_id,command).map_err(ssh_terminal::error)?;
        let seconds = p.args.get("timeout").and_then(Value::as_u64).unwrap_or(60).clamp(1,21600);
        let deadline = tokio::time::sleep(Duration::from_secs(seconds));
        tokio::pin!(deadline);
        let mut last_bytes = 0;
        let mut output_sequence = 0;
        loop {
            let changed = notify.notified();
            tokio::pin!(changed);
            changed.as_mut().enable();
            {
                let mut terminal = lock(&handle)?;
                if let Some(result) = terminal.result() {
                    let ok = result.status == "completed" && result.exit_code == Some(0);
                    return Ok(json!({"toolCallId":p.tool_call_id,"ok":ok,"isError":!ok,
                        "errorCode":if result.status == "unknown" {Some("TERMINAL_RESULT_UNKNOWN")} else if !ok {Some("TOOL_FAILED")} else {None},
                        "content":result,"durationMs":started.elapsed().as_millis() as u64}));
                }
                if let Some(active) = &terminal.active {
                    if active.output.len() > last_bytes {
                        let data = B64.encode(&active.output[last_bytes..]);
                        output_sequence += 1;
                        send_notification(&tx,"terminalShell.output",json!({"sessionId":p.session_id,"toolCallId":p.tool_call_id,"generation":stamp.generation,"sequence":output_sequence,"data":data}));
                        last_bytes = active.output.len();
                    }
                }
            }
            tokio::select! {
                _ = changed => {},
                _ = &mut deadline => {
                    let mut terminal = lock(&handle)?;
                    terminal.timeout();
                },
                _ = cancellation.changed() => {
                    let mut terminal = lock(&handle)?;
                    terminal.interrupt().map_err(ssh_terminal::error)?;
                    terminal.finish_unknown();
                },
            }
        }
    }.await;
    lock(&handle)?.release(&p.tool_call_id);
    let mut st = state.lock().await;
    st.cancel_pending_permission(&p.session_id, &p.tool_call_id);
    st.clear_tool_cancellation(&p.session_id, &p.tool_call_id, "TerminalShell");
    let code = result
        .as_ref()
        .ok()
        .and_then(|v| v.get("errorCode"))
        .cloned();
    audit::append(
        &st.db,
        "terminal_tool",
        Some(&p.session_id),
        json!({"toolCallId":p.tool_call_id,"context":stamp,"errorCode":code}),
    )
    .map_err(|e| rpc_err(1000, e.to_string(), "INTERNAL"))?;
    result
}

#[cfg(test)]
#[path = "ssh_terminal_tests.rs"]
mod tests;
