//! Session lifecycle retains execution isolation without transferring PTY authority.
use super::*;
use crate::ssh_terminal::{storage, types::Binding};

pub(super) fn before(
    state: &mut AppState,
    method: &str,
    params: &Value,
) -> Result<(), JsonRpcError> {
    let id = params
        .get("sessionId")
        .or_else(|| params.get("id"))
        .and_then(Value::as_str)
        .unwrap_or("");
    if storage::binding(&state.db, id)
        .map_err(ssh_terminal::error)?
        .is_none()
    {
        return Ok(());
    }
    if method == "session.moveProject" || method.starts_with("worktree.") {
        return Err(rpc_err(
            1003,
            "SSH terminal chats cannot become local execution workspaces",
            "CAPABILITY_UNAVAILABLE",
        ));
    }
    if method == "session.delete" {
        state.ssh_terminals.close(id);
    }
    Ok(())
}

pub(super) fn inherit(
    db: &crate::db::Database,
    source: &str,
    target: &str,
) -> Result<(), JsonRpcError> {
    if let Some(binding) = storage::binding(db, source).map_err(ssh_terminal::error)? {
        storage::bind(db, target, &binding.connection_id).map_err(ssh_terminal::error)?;
    }
    Ok(())
}

pub(super) fn imported(params: &Value) -> Result<Option<Binding>, JsonRpcError> {
    params
        .get("session")
        .and_then(|summary| summary.get("sshTerminal"))
        .cloned()
        .map(|value| {
            serde_json::from_value::<Binding>(value)
                .map_err(|_| rpc_err(1002, "Invalid imported terminal binding", "INVALID_PARAMS"))
        })
        .transpose()
        .and_then(|binding| {
            if binding.as_ref().is_some_and(|b| {
                b.version != 1 || b.connection_id.is_empty() || b.connection_id.len() > 100
            }) {
                Err(rpc_err(
                    1002,
                    "Invalid imported terminal binding",
                    "INVALID_PARAMS",
                ))
            } else {
                Ok(binding)
            }
        })
}
