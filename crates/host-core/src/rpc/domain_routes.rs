//! Prefix routing keeps the RPC facade thin. Tool target isolation precedes all runners.
use super::*;

pub(super) async fn route(
    state: Arc<Mutex<AppState>>,
    method: &str,
    params: &Value,
    tx: mpsc::UnboundedSender<String>,
) -> Option<Result<Value, JsonRpcError>> {
    if method == "session.moveProject"
        || method == "session.delete"
        || method.starts_with("worktree.")
    {
        if let Err(error) = ssh_terminal_lifecycle::before(&mut *state.lock().await, method, params)
        {
            return Some(Err(error));
        }
    }
    if method == "tools.list" {
        if let Some(session_id) = params.get("sessionId").and_then(Value::as_str) {
            let st = state.lock().await;
            match crate::ssh_terminal::storage::binding(&st.db, session_id) {
                Ok(Some(_)) => return Some(Ok(json!({"tools":[ssh_terminal_tool::definition()]}))),
                Err(error) => return Some(Err(ssh_terminal::error(error))),
                Ok(None) => {}
            }
        }
    }
    if method == "tools.execute"
        || method == "tools.workspaceExecute"
        || method.starts_with("tools.fileBatch")
        || method.starts_with("computer.")
        || method.starts_with("backgroundJobs.")
        || method.starts_with("backgroundContinuations.")
        || method == "plugins.execute"
    {
        let session_id = params
            .get("sessionId")
            .and_then(Value::as_str)
            .unwrap_or("");
        let tool = params.get("toolName").and_then(Value::as_str).unwrap_or("");
        let bound = {
            let st = state.lock().await;
            match crate::ssh_terminal::storage::binding(&st.db, session_id) {
                Ok(binding) => binding.is_some(),
                Err(error) => return Some(Err(ssh_terminal::error(error))),
            }
        };
        if bound || tool == "TerminalShell" {
            return Some(if method == "tools.execute" && tool == "TerminalShell" {
                ssh_terminal_tool::execute(state, params.clone(), tx).await
            } else {
                Err(rpc_err(
                    1003,
                    "Local, plugin and MCP tools are unavailable in a SSH terminal session",
                    "CAPABILITY_UNAVAILABLE",
                ))
            });
        }
    }
    if method.starts_with("sshTerminal.") {
        return Some(ssh_terminal::handle(state, method, params.clone(), tx).await);
    }
    if method.starts_with("configSync.") {
        return Some(
            config_sync_rpc::handle(state, method, params.clone(), tx)
                .await
                .map_err(config_sync_rpc_err),
        );
    }
    if method.starts_with("backgroundContinuations.") {
        return Some(background_continuations::handle(state, method, params.clone()).await);
    }
    if method.starts_with("backgroundJobs.") {
        return Some(background_jobs::handle(state, method, params.clone()).await);
    }
    if method.starts_with("tools.fileBatch") {
        return Some(file_batches::handle(state, method, params.clone()).await);
    }
    if method.starts_with("computer.") {
        return Some(computer_rpc::handle(state, method, params.clone()).await);
    }
    if method.starts_with("modes.") {
        return Some(modes_rpc::handle(state, &tx, method, params.clone()).await);
    }
    None
}
