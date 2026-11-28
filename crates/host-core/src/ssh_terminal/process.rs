use super::{
    credentials::InitialPassword,
    session::{Handle, Session},
    shell,
    types::*,
};
use portable_pty::{native_pty_system, CommandBuilder, PtySize};
#[cfg(test)]
use std::path::Path;
use std::{
    io::{Read, Write},
    sync::{Arc, Mutex},
};

/// No local login shell exists underneath SSH; SSH exit is terminal exit.
pub fn open(
    session_id: &str,
    connection: &Connection,
    rows: u16,
    cols: u16,
    password: Option<&str>,
) -> Result<Handle> {
    validate_connection(connection)?;
    let token = uuid::Uuid::new_v4().simple().to_string();
    let mut command = CommandBuilder::new("ssh");
    command.args([
        "-tt",
        "-o",
        "StrictHostKeyChecking=ask",
        "-o",
        "ConnectTimeout=15",
        "-o",
        "ServerAliveInterval=30",
        "-o",
        "ServerAliveCountMax=3",
        "-o",
        "EscapeChar=none",
        "-o",
        "PermitLocalCommand=no",
        "-o",
        "ClearAllForwardings=yes",
    ]);
    command.args(["-p", &connection.port.to_string()]);
    if !connection.user.is_empty() {
        command.args(["-l", &connection.user]);
    }
    if connection.auth == "key" {
        if let Some(key) = &connection.identity_file {
            command.args(["-i", key]);
        }
    }
    let auth = if connection.auth == "password" {
        command.args([
            "-o",
            "PubkeyAuthentication=no",
            "-o",
            "NumberOfPasswordPrompts=1",
        ]);
        if let Some(password) = password.filter(|_| !connection.user.is_empty()) {
            command.args([
                "-o",
                "PreferredAuthentications=password",
                "-o",
                "KbdInteractiveAuthentication=no",
            ]);
            Some(InitialPassword::prepare(
                &mut command,
                password,
                &format!("{}@{}", connection.user, connection.host),
            )?)
        } else {
            None
        }
    } else {
        None
    };
    command.arg(&connection.host);
    if connection.login == "shell" {
        command.arg(shell::launch(
            &token,
            "",
            "",
            connection.initial_directory.as_deref().unwrap_or(""),
        ));
    }
    command.env("TERM", "xterm-256color");
    spawn_owned(session_id, connection, token, rows, cols, command, auth)
}

#[cfg(test)]
pub fn spawn(
    session_id: &str,
    connection: &Connection,
    token: String,
    rows: u16,
    cols: u16,
    command: CommandBuilder,
) -> Result<Handle> {
    spawn_owned(session_id, connection, token, rows, cols, command, None)
}

fn spawn_owned(
    session_id: &str,
    connection: &Connection,
    token: String,
    rows: u16,
    cols: u16,
    command: CommandBuilder,
    auth: Option<InitialPassword>,
) -> Result<Handle> {
    let rows = rows.clamp(2, 300);
    let cols = cols.clamp(10, 500);
    let pair = native_pty_system()
        .openpty(PtySize {
            rows,
            cols,
            pixel_width: 0,
            pixel_height: 0,
        })
        .map_err(|_| {
            TerminalError::new("TERMINAL_PTY_UNAVAILABLE", "Unable to allocate a local PTY")
        })?;
    let reader = pair.master.try_clone_reader().map_err(|_| {
        TerminalError::new("TERMINAL_PTY_UNAVAILABLE", "Unable to read terminal output")
    })?;
    let writer = pair.master.take_writer().map_err(|_| {
        TerminalError::new("TERMINAL_PTY_UNAVAILABLE", "Unable to write terminal input")
    })?;
    let mut child = pair.slave.spawn_command(command).map_err(|_| {
        TerminalError::new(
            "TERMINAL_SSH_UNAVAILABLE",
            "Unable to start the system SSH client",
        )
    })?;
    drop(pair.slave);
    let mut record = Session::new(session_id, connection, token, rows, cols);
    record.child_pid = child.process_id();
    record.killer = Some(child.clone_killer());
    record.master = Some(pair.master);
    let (sender, receiver) = std::sync::mpsc::sync_channel::<super::session::InputPacket>(1);
    record.input_sender = Some(sender);
    let handle = Arc::new(Mutex::new(record));
    let write_handle = Arc::downgrade(&handle);
    std::thread::spawn(move || {
        let mut writer = writer;
        while let Ok(packet) = receiver.recv() {
            let Some(handle) = write_handle.upgrade() else {
                break;
            };
            let valid = handle.lock().is_ok_and(|s| s.input_current(&packet));
            if !valid {
                continue;
            }
            if writer
                .write_all(&packet.data)
                .and_then(|_| writer.flush())
                .is_err()
            {
                if let Ok(mut s) = handle.lock() {
                    s.disconnect();
                }
                break;
            }
        }
    });
    let read_handle = handle.clone();
    std::thread::spawn(move || {
        let mut reader = reader;
        let mut bytes = [0u8; 8192];
        loop {
            match reader.read(&mut bytes) {
                Ok(0) => break,
                Ok(n) => match read_handle.lock() {
                    Ok(mut record) => record.receive(&bytes[..n]),
                    Err(_) => break,
                },
                Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(_) => break,
            }
        }
        if let Ok(mut record) = read_handle.lock() {
            record.disconnect();
        }
    });
    let wait_handle = handle.clone();
    std::thread::spawn(move || {
        if let Err(error) = child.wait() {
            tracing::warn!(%error, "SSH terminal child wait failed");
        }
        drop(auth);
        if let Ok(mut record) = wait_handle.lock() {
            record.child_pid = None;
            record.disconnect();
        }
    });
    Ok(handle)
}

#[cfg(test)]
pub fn fixture(session_id: &str, kind: &str, home: &Path) -> Result<Handle> {
    let connection = Connection {
        version: 1,
        id: "fixture".into(),
        name: "fixture".into(),
        host: "fixture".into(),
        port: 22,
        user: String::new(),
        auth: "agent".into(),
        identity_file: None,
        login: "shell".into(),
        initial_directory: None,
        has_secret: false,
    };
    let token = "fixture-token".to_string();
    let mut command = CommandBuilder::new("sh");
    command.args(["-c", &shell::launch(&token, "", kind, "")]);
    command.env("HOME", home);
    command.env("TERM", "xterm-256color");
    command.env("SHELL", format!("/bin/{kind}"));
    spawn(session_id, &connection, token, 30, 160, command)
}
