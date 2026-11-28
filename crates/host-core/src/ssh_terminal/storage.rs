use super::types::*;
use crate::{db::Database, secrets::SecretStore};

const NS: &str = "ssh-terminals-v1";

fn storage_error(_: impl std::fmt::Display) -> TerminalError {
    TerminalError::new(
        "TERMINAL_STORAGE_FAILED",
        "SSH terminal storage operation failed",
    )
}
pub fn secret_ref(id: &str) -> String {
    format!("secret:ssh-terminal:{id}")
}

pub fn connections(db: &Database, secrets: &SecretStore) -> Result<Vec<Connection>> {
    let raw = db
        .kv_get(NS, "connections")
        .map_err(storage_error)?
        .unwrap_or_else(|| serde_json::json!([]));
    let mut connections: Vec<Connection> = serde_json::from_value(raw).map_err(storage_error)?;
    for connection in &mut connections {
        validate_connection(connection)?;
        connection.has_secret =
            connection.auth == "password" && secrets.has(&secret_ref(&connection.id));
    }
    Ok(connections)
}

pub fn save(
    db: &Database,
    secrets: &SecretStore,
    mut connection: Connection,
    password: Option<&str>,
) -> Result<Connection> {
    validate_connection(&connection)?;
    let mut list = connections(db, secrets)?;
    if list.len() >= 100 && !list.iter().any(|c| c.id == connection.id) {
        return Err(TerminalError::new(
            "TERMINAL_LIMIT",
            "At most 100 SSH connections can be saved",
        ));
    }
    let reference = secret_ref(&connection.id);
    let previous = secrets.get(&reference).map_err(storage_error)?;
    if let Some(password) = password {
        if connection.auth != "password"
            || password.is_empty()
            || password.len() > 4096
            || password.chars().any(char::is_control)
        {
            return Err(TerminalError::new(
                "INVALID_PARAMS",
                "Invalid initial SSH password",
            ));
        }
        secrets.set(&reference, password).map_err(storage_error)?;
    } else if connection.auth != "password" {
        secrets.delete(&reference).map_err(storage_error)?;
    }
    connection.has_secret = connection.auth == "password" && secrets.has(&reference);
    list.retain(|c| c.id != connection.id);
    list.push(connection.clone());
    let encoded = serde_json::to_value(list).map_err(storage_error)?;
    if let Err(error) = db.kv_set(NS, "connections", &encoded) {
        let rollback = match previous {
            Some(secret) => secrets.set(&reference, &secret).map(|_| ()),
            None => secrets.delete(&reference),
        };
        if rollback.is_err() {
            tracing::error!("SSH credential rollback failed");
        }
        return Err(storage_error(error));
    }
    Ok(connection)
}

pub fn remove(db: &Database, secrets: &SecretStore, id: &str) -> Result<()> {
    let mut list = connections(db, secrets)?;
    list.retain(|c| c.id != id);
    db.kv_set(
        NS,
        "connections",
        &serde_json::to_value(list).map_err(storage_error)?,
    )
    .map_err(storage_error)?;
    secrets.delete(&secret_ref(id)).map_err(storage_error)
}

pub fn binding(db: &Database, session_id: &str) -> Result<Option<Binding>> {
    db.kv_get(NS, &format!("session:{session_id}"))
        .map_err(storage_error)?
        .map(|raw| {
            serde_json::from_value::<Binding>(raw)
                .map_err(storage_error)
                .and_then(|b| {
                    if b.version == 1 {
                        Ok(b)
                    } else {
                        Err(storage_error("version"))
                    }
                })
        })
        .transpose()
}

pub fn bind(db: &Database, session_id: &str, connection_id: &str) -> Result<()> {
    db.kv_set(
        NS,
        &format!("session:{session_id}"),
        &serde_json::json!({"version":1,"connectionId":connection_id}),
    )
    .map_err(storage_error)
}

pub fn decorate(db: &Database, value: &mut serde_json::Value) -> Result<()> {
    let Some(id) = value.get("id").and_then(serde_json::Value::as_str) else {
        return Ok(());
    };
    if let Some(binding) = binding(db, id)? {
        value["sshTerminal"] = serde_json::to_value(binding).map_err(storage_error)?;
    }
    Ok(())
}
