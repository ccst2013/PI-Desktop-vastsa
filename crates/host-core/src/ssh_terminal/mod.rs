//! Desktop-owned shared SSH terminals; no dependency on pi-host or remote relays.
pub mod credentials;
pub mod process;
pub mod protocol;
pub mod session;
pub mod shell;
pub mod storage;
pub mod types;

use session::Handle;
use std::collections::HashMap;
use types::{Result, TerminalError};

#[derive(Default)]
pub struct Registry {
    pub sessions: HashMap<String, Handle>,
    pub generation_sequence: u64,
}

impl Registry {
    pub fn get(&self, session_id: &str) -> Result<Handle> {
        self.sessions.get(session_id).cloned().ok_or_else(|| {
            TerminalError::new(
                "TERMINAL_DISCONNECTED",
                "Open this session's SSH terminal first",
            )
        })
    }
    pub fn close(&mut self, session_id: &str) {
        if let Some(handle) = self.sessions.get(session_id) {
            match handle.lock() {
                Ok(mut session) => session.close(),
                Err(error) => {
                    tracing::error!(%error, "SSH terminal state lock failed during close")
                }
            }
        }
    }
    pub fn shutdown(&mut self) {
        let ids: Vec<String> = self.sessions.keys().cloned().collect();
        for id in ids {
            self.close(&id);
        }
        self.sessions.clear();
    }
}

impl Drop for Registry {
    fn drop(&mut self) {
        self.shutdown();
    }
}

#[cfg(test)]
mod tests;
