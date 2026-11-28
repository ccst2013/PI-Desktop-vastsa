use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Connection {
    pub version: u32,
    pub id: String,
    pub name: String,
    pub host: String,
    pub port: u16,
    pub user: String,
    pub auth: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub identity_file: Option<String>,
    pub login: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub initial_directory: Option<String>,
    pub has_secret: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Binding {
    pub version: u32,
    pub connection_id: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Frame {
    pub id: String,
    pub parent_id: String,
    pub host: String,
    pub user: String,
    pub shell: String,
    pub cwd: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Stamp {
    pub generation: String,
    pub target_epoch: u64,
    pub revision: u64,
    pub input_epoch: u64,
    pub frame_id: String,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Snapshot {
    pub session_id: String,
    pub connection_id: String,
    pub connection_name: String,
    pub entry: String,
    pub phase: String,
    pub frames: Vec<Frame>,
    pub context: Stamp,
    pub input_owner: String,
    pub output_sequence: u64,
    pub generation_sequence: u64,
    pub state_sequence: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CommandResult {
    pub output: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub exit_code: Option<i32>,
    pub status: String,
    pub truncated: bool,
    pub context: Stamp,
    pub environment: Vec<Frame>,
}

#[derive(Debug, thiserror::Error)]
#[error("{message}")]
pub struct TerminalError {
    pub code: &'static str,
    pub message: String,
}

impl TerminalError {
    pub fn new(code: &'static str, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }
}

pub type Result<T> = std::result::Result<T, TerminalError>;

pub fn validate_connection(c: &Connection) -> Result<()> {
    fn field(s: &str, max: usize) -> bool {
        !s.is_empty() && s.len() <= max && !s.chars().any(char::is_control)
    }
    if c.version != 1
        || !field(&c.id, 100)
        || !c.id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
        || !field(&c.name, 120)
        || !field(&c.host, 255)
        || c.host.starts_with('-')
        || c.host.contains('@')
        || c.host.chars().any(char::is_whitespace)
        || c.port == 0
        || (!c.user.is_empty()
            && (!field(&c.user, 128)
                || c.user.starts_with('-')
                || c.user.contains('@')
                || c.user.chars().any(char::is_whitespace)))
        || !matches!(c.auth.as_str(), "agent" | "key" | "password")
        || !matches!(c.login.as_str(), "shell" | "interactive")
    {
        return Err(TerminalError::new(
            "INVALID_PARAMS",
            "Invalid SSH connection",
        ));
    }
    if c.identity_file
        .as_deref()
        .is_some_and(|p| !field(p, 4096) || !std::path::Path::new(p).is_absolute())
        || (c.auth == "key" && c.identity_file.is_none())
        || c.initial_directory
            .as_deref()
            .is_some_and(|p| !field(p, 4096) || !p.starts_with('/'))
        || (c.login == "interactive" && c.initial_directory.is_some())
    {
        return Err(TerminalError::new(
            "INVALID_PARAMS",
            "Invalid SSH key or initial directory",
        ));
    }
    Ok(())
}
