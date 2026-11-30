//! User-controlled terminal management. Agent execution is in ssh_terminal_tool.
use super::*;
use crate::ssh_terminal::{
    self as terminal,
    session::Handle,
    types::{Connection, Stamp, TerminalError},
};
use base64::{engine::general_purpose::STANDARD as B64, Engine};

pub(super) fn error(error: TerminalError) -> JsonRpcError {
    rpc_err(1003, error.message, error.code)
}
fn text<'a>(params: &'a Value, key: &str) -> Result<&'a str, JsonRpcError> {
    params
        .get(key)
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty() && s.len() <= 128)
        .ok_or_else(|| rpc_err(1002, format!("{key} required"), "INVALID_PARAMS"))
}
fn lock(
    handle: &Handle,
) -> Result<std::sync::MutexGuard<'_, terminal::session::Session>, JsonRpcError> {
    handle
        .lock()
        .map_err(|_| rpc_err(1000, "Terminal state lock failed", "INTERNAL"))
}

fn publish(handle: Handle, tx: mpsc::UnboundedSender<String>) {
    tokio::spawn(async move {
        let notify = match handle.lock() {
            Ok(s) => s.changed.clone(),
            Err(_) => return,
        };
        let mut last_sequence = 0;
        let mut last_snapshot = String::new();
        loop {
            let wake = notify.notified();
            tokio::pin!(wake);
            wake.as_mut().enable();
            let (snapshot, chunks) = match handle.lock() {
                Ok(s) => (
                    s.snapshot.clone(),
                    s.replay
                        .iter()
                        .filter(|(seq, _)| *seq > last_sequence)
                        .cloned()
                        .collect::<Vec<_>>(),
                ),
                Err(_) => return,
            };
            for (sequence, data) in chunks {
                last_sequence = sequence;
                send_notification(
                    &tx,
                    "sshTerminal.output",
                    json!({"sessionId":snapshot.session_id,"generation":snapshot.context.generation,"sequence":sequence,"data":B64.encode(&data)}),
                );
            }
            let encoded = match serde_json::to_string(&snapshot) {
                Ok(s) => s,
                Err(_) => return,
            };
            if encoded != last_snapshot {
                last_snapshot = encoded;
                send_notification(&tx, "sshTerminal.changed", json!(snapshot));
            }
            if snapshot.phase == "disconnected" || tx.is_closed() {
                break;
            }
            wake.await;
        }
    });
}

pub(super) async fn handle(
    state: Arc<Mutex<AppState>>,
    method: &str,
    params: Value,
    tx: mpsc::UnboundedSender<String>,
) -> Result<Value, JsonRpcError> {
    match method {
        "sshTerminal.list" => {
            let st = state.lock().await;
            Ok(
                json!({"connections":terminal::storage::connections(&st.db,&st.secrets).map_err(error)?}),
            )
        }
        "sshTerminal.save" => {
            let mut input = params;
            let password = input.as_object_mut().and_then(|p| p.remove("password"));
            if password.as_ref().is_some_and(|p| !p.is_string()) {
                return Err(rpc_err(1002, "Invalid password type", "INVALID_PARAMS"));
            }
            input["version"] = json!(1);
            input["hasSecret"] = json!(false);
            if input.get("id").and_then(Value::as_str).is_none() {
                input["id"] = json!(uuid::Uuid::new_v4().to_string());
            }
            let connection: Connection = serde_json::from_value(input)
                .map_err(|_| rpc_err(1002, "Invalid connection", "INVALID_PARAMS"))?;
            let st = state.lock().await;
            if st.ssh_terminals.sessions.values().any(|h| {
                h.lock().is_ok_and(|s| {
                    s.snapshot.connection_id == connection.id && s.snapshot.phase != "disconnected"
                })
            }) {
                return Err(rpc_err(
                    1008,
                    "Disconnect the connection before editing it",
                    "TERMINAL_BUSY",
                ));
            }
            let saved = terminal::storage::save(
                &st.db,
                &st.secrets,
                connection,
                password.as_ref().and_then(Value::as_str),
            )
            .map_err(error)?;
            Ok(json!({"connection":saved}))
        }
        "sshTerminal.remove" => {
            let id = text(&params, "id")?;
            let st = state.lock().await;
            if st.ssh_terminals.sessions.values().any(|h| {
                h.lock().is_ok_and(|s| {
                    s.snapshot.connection_id == id && s.snapshot.phase != "disconnected"
                })
            }) {
                return Err(rpc_err(
                    1008,
                    "Disconnect the connection before removing it",
                    "TERMINAL_BUSY",
                ));
            }
            terminal::storage::remove(&st.db, &st.secrets, id).map_err(error)?;
            Ok(json!({"ok":true}))
        }
        "sshTerminal.session" => {
            let connection_id = text(&params, "connectionId")?;
            let st = state.lock().await;
            let connection = terminal::storage::connections(&st.db, &st.secrets)
                .map_err(error)?
                .into_iter()
                .find(|c| c.id == connection_id)
                .ok_or_else(|| rpc_err(1007, "SSH connection not found", "NOT_FOUND"))?;
            let mut existing = None;
            for summary in sessions::list_sessions(&st.db)
                .map_err(|e| rpc_err(1000, e.to_string(), "INTERNAL"))?
            {
                if terminal::storage::binding(&st.db, &summary.id)
                    .map_err(error)?
                    .is_some_and(|b| b.connection_id == connection_id)
                {
                    existing = Some(summary);
                    break;
                }
            }
            let summary = match existing {
                Some(s) => s,
                None => {
                    let summary = sessions::create_session_with_options(
                        &st.db,
                        sessions::SessionCreateOptions {
                            title: Some(connection.name),
                            mode: Some("agent".into()),
                            provider_id: params
                                .get("providerId")
                                .and_then(Value::as_str)
                                .map(str::to_string),
                            model_id: params
                                .get("modelId")
                                .and_then(Value::as_str)
                                .map(str::to_string),
                            permission_mode: Some("ask".into()),
                            ..Default::default()
                        },
                    )
                    .map_err(|e| rpc_err(1000, e.to_string(), "INTERNAL"))?;
                    if let Err(bind_error) =
                        terminal::storage::bind(&st.db, &summary.id, connection_id)
                    {
                        if sessions::delete_session(&st.db, &summary.id).is_err() {
                            tracing::error!("Unbound terminal session cleanup failed");
                        }
                        return Err(error(bind_error));
                    }
                    summary
                }
            };
            Ok(json!({"session":remote_tools::session_value(&st.db,summary)?}))
        }
        _ => {
            let session_id = text(&params, "sessionId")?;
            let mut st = state.lock().await;
            let binding = terminal::storage::binding(&st.db, session_id)
                .map_err(error)?
                .ok_or_else(|| {
                    rpc_err(
                        1003,
                        "Session is not a SSH terminal session",
                        "TERMINAL_UNBOUND",
                    )
                })?;
            if sessions::session_summary(&st.db, session_id)
                .map_err(|e| rpc_err(1000, e.to_string(), "INTERNAL"))?
                .is_none()
            {
                return Err(rpc_err(1007, "Session not found", "SESSION_NOT_FOUND"));
            }
            if method == "sshTerminal.open" {
                if let Ok(handle) = st.ssh_terminals.get(session_id) {
                    let s = lock(&handle)?;
                    if s.snapshot.phase != "disconnected" {
                        return Ok(json!({"snapshot":s.snapshot}));
                    }
                }
                if st
                    .ssh_terminals
                    .sessions
                    .values()
                    .filter(|h| h.lock().is_ok_and(|s| s.snapshot.phase != "disconnected"))
                    .count()
                    >= 16
                {
                    return Err(rpc_err(1008, "Terminal limit reached", "TERMINAL_LIMIT"));
                }
                st.ssh_terminals.close(session_id);
                let connection = terminal::storage::connections(&st.db, &st.secrets)
                    .map_err(error)?
                    .into_iter()
                    .find(|c| c.id == binding.connection_id)
                    .ok_or_else(|| rpc_err(1007, "SSH connection not found", "NOT_FOUND"))?;
                let rows = params
                    .get("rows")
                    .and_then(Value::as_u64)
                    .unwrap_or(30)
                    .min(300) as u16;
                let cols = params
                    .get("cols")
                    .and_then(Value::as_u64)
                    .unwrap_or(100)
                    .min(500) as u16;
                let password = if connection.auth == "password" {
                    st.secrets
                        .get(&terminal::storage::secret_ref(&connection.id))
                        .map_err(|_| {
                            rpc_err(
                                1000,
                                "SSH credential unavailable",
                                "TERMINAL_CREDENTIAL_FAILED",
                            )
                        })?
                } else {
                    None
                };
                let handle = terminal::process::open(
                    session_id,
                    &connection,
                    rows,
                    cols,
                    password.as_deref(),
                )
                .map_err(error)?;
                st.ssh_terminals.generation_sequence += 1;
                let snapshot = {
                    let mut s = lock(&handle)?;
                    s.snapshot.generation_sequence = st.ssh_terminals.generation_sequence;
                    s.snapshot.clone()
                };
                st.ssh_terminals
                    .sessions
                    .insert(session_id.into(), handle.clone());
                publish(handle, tx);
                return Ok(json!({"snapshot":snapshot}));
            }
            if method == "sshTerminal.close" {
                let handle = st.ssh_terminals.get(session_id).map_err(error)?;
                lock(&handle)?
                    .generation(text(&params, "generation")?)
                    .map_err(error)?;
                st.ssh_terminals.close(session_id);
                return Ok(json!({"ok":true}));
            }
            let handle = st.ssh_terminals.get(session_id).map_err(error)?;
            drop(st);
            let mut s = lock(&handle)?;
            if matches!(
                method,
                "sshTerminal.input" | "sshTerminal.resize" | "sshTerminal.interrupt"
            ) {
                s.generation(text(&params, "generation")?).map_err(error)?;
            }
            match method {
                "sshTerminal.snapshot" => Ok(json!({"snapshot":s.snapshot})),
                "sshTerminal.attach" => {
                    // The view reports its fitted size first; adopt it so the
                    // exported screen and the client agree on rows/cols.
                    let requested = match (
                        params.get("rows").and_then(Value::as_u64),
                        params.get("cols").and_then(Value::as_u64),
                    ) {
                        (Some(rows), Some(cols)) => {
                            Some(((rows.clamp(2, 300)) as u16, (cols.clamp(10, 500)) as u16))
                        }
                        _ => None,
                    };
                    if let Some((rows, cols)) = requested {
                        if let Some(master) = &s.master {
                            let _ = master.resize(portable_pty::PtySize {
                                rows,
                                cols,
                                pixel_width: 0,
                                pixel_height: 0,
                            });
                        }
                        s.screen.set_size(
                            std::num::NonZeroU16::new(rows).unwrap_or(std::num::NonZeroU16::MIN),
                            std::num::NonZeroU16::new(cols).unwrap_or(std::num::NonZeroU16::MIN),
                        );
                    }
                    let (rows, cols, screen) = s.screen_snapshot();
                    // History is only a fallback for a screen that never parsed.
                    // A tail of history is not a screen: it may start mid-line or
                    // mid-frame, which is what produced scrambled rendering.
                    let bytes: Vec<u8> =
                        s.replay.iter().flat_map(|(_, data)| data.clone()).collect();
                    Ok(json!({
                        "snapshot":s.snapshot,
                        "screen":screen,
                        "rows":rows,
                        "cols":cols,
                        "replay":B64.encode(&bytes),
                    }))
                }
                "sshTerminal.input" => {
                    let data = params
                        .get("data")
                        .and_then(Value::as_str)
                        .ok_or_else(|| rpc_err(1002, "Input required", "INVALID_PARAMS"))?;
                    let stamp: Stamp = serde_json::from_value(
                        params.get("context").cloned().unwrap_or(Value::Null),
                    )
                    .map_err(|_| rpc_err(1002, "Input context required", "INVALID_PARAMS"))?;
                    if stamp.target_epoch != s.snapshot.context.target_epoch
                        || stamp.frame_id != s.snapshot.context.frame_id
                    {
                        return Err(rpc_err(
                            1003,
                            "Terminal target changed; input was discarded",
                            "TERMINAL_CONTEXT_CHANGED",
                        ));
                    }
                    s.user_input(data).map_err(error)?;
                    Ok(json!({"ok":true}))
                }
                "sshTerminal.initialize" => {
                    let stamp: Stamp = serde_json::from_value(
                        params.get("context").cloned().unwrap_or(Value::Null),
                    )
                    .map_err(|_| rpc_err(1002, "Context stamp required", "INVALID_PARAMS"))?;
                    s.initialize(&stamp).map_err(error)?;
                    Ok(json!({"ok":true}))
                }
                "sshTerminal.interrupt" => {
                    s.interrupt().map_err(error)?;
                    Ok(json!({"ok":true,"status":"requested"}))
                }
                "sshTerminal.resize" => {
                    let rows = params
                        .get("rows")
                        .and_then(Value::as_u64)
                        .unwrap_or(30)
                        .clamp(2, 300) as u16;
                    let cols = params
                        .get("cols")
                        .and_then(Value::as_u64)
                        .unwrap_or(100)
                        .clamp(10, 500) as u16;
                    if let Some(master) = &s.master {
                        master
                            .resize(portable_pty::PtySize {
                                rows,
                                cols,
                                pixel_width: 0,
                                pixel_height: 0,
                            })
                            .map_err(|_| {
                                rpc_err(1000, "Terminal resize failed", "TERMINAL_PTY_UNAVAILABLE")
                            })?;
                    }
                    s.screen.set_size(
                        std::num::NonZeroU16::new(rows).unwrap_or(std::num::NonZeroU16::MIN),
                        std::num::NonZeroU16::new(cols).unwrap_or(std::num::NonZeroU16::MIN),
                    );
                    Ok(json!({"ok":true}))
                }
                _ => Err(rpc_err(1004, "Unknown terminal method", "METHOD_NOT_FOUND")),
            }
        }
    }
}
