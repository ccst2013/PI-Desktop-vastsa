use std::{
    collections::{HashSet, VecDeque},
    io::Write,
    sync::{Arc, Mutex},
};

use portable_pty::{ChildKiller, MasterPty};
use tokio::sync::Notify;
use uuid::Uuid;

use super::{
    protocol::{Event, Parser, Part},
    shell,
    types::*,
};

const REPLAY_LIMIT: usize = 256 * 1024;
const COMMAND_LIMIT: usize = 96 * 1024;

pub struct ActiveCommand {
    pub id: String,
    pub started: bool,
    pub output: Vec<u8>,
    pub exit_code: Option<i32>,
    pub truncated: bool,
    pub ended: bool,
}

pub struct InputPacket {
    pub target_epoch: u64,
    pub frame_id: String,
    pub command_id: Option<String>,
    pub initializing: bool,
    pub data: Vec<u8>,
}

/// One connection generation owns all state and I/O. No local-shell fallback.
pub struct Session {
    pub snapshot: Snapshot,
    pub token: String,
    pub parser: Parser,
    pub screen: vt100::Parser,
    pub writer: Option<Box<dyn Write + Send>>,
    pub input_sender: Option<std::sync::mpsc::SyncSender<InputPacket>>,
    pub master: Option<Box<dyn MasterPty + Send>>,
    pub killer: Option<Box<dyn ChildKiller + Send + Sync>>,
    pub child_pid: Option<u32>,
    pub changed: Arc<Notify>,
    pub replay: VecDeque<(u64, Vec<u8>)>,
    pub replay_bytes: usize,
    pub active: Option<ActiveCommand>,
    pub reservation: Option<String>,
    pub input_dirty: bool,
    pub awaiting_prompt: bool,
    pub initializing: bool,
    pub menu: bool,
    suspended: bool,
    submitted_busy: bool,
    entering: Option<String>,
    retired: HashSet<String>,
}

pub type Handle = Arc<Mutex<Session>>;

impl Session {
    pub fn new(
        session_id: &str,
        connection: &Connection,
        token: String,
        rows: u16,
        cols: u16,
    ) -> Self {
        Self {
            snapshot: Snapshot {
                session_id: session_id.into(),
                connection_id: connection.id.clone(),
                connection_name: connection.name.clone(),
                entry: format!(
                    "{}{}:{}",
                    if connection.user.is_empty() {
                        String::new()
                    } else {
                        format!("{}@", connection.user)
                    },
                    connection.host,
                    connection.port
                ),
                phase: if connection.login == "interactive" {
                    "unintegrated"
                } else {
                    "authenticating"
                }
                .into(),
                frames: Vec::new(),
                context: Stamp {
                    generation: Uuid::new_v4().to_string(),
                    target_epoch: 0,
                    revision: 0,
                    input_epoch: 0,
                    frame_id: String::new(),
                },
                input_owner: "user".into(),
                output_sequence: 0,
                generation_sequence: 0,
                state_sequence: 0,
                error: None,
            },
            parser: Parser::new(token.clone()),
            token,
            screen: vt100::Parser::new(
                std::num::NonZeroU16::new(rows).unwrap_or(std::num::NonZeroU16::MIN),
                std::num::NonZeroU16::new(cols).unwrap_or(std::num::NonZeroU16::MIN),
                0,
            ),
            writer: None,
            input_sender: None,
            master: None,
            killer: None,
            child_pid: None,
            changed: Arc::new(Notify::new()),
            replay: VecDeque::new(),
            replay_bytes: 0,
            active: None,
            reservation: None,
            input_dirty: false,
            awaiting_prompt: false,
            initializing: connection.login == "shell",
            menu: false,
            suspended: false,
            submitted_busy: false,
            entering: None,
            retired: HashSet::new(),
        }
    }

    fn changed(&mut self) {
        self.snapshot.state_sequence += 1;
        self.changed.notify_waiters();
    }

    /**
     * Rebuildable screen state for a (re)attaching view.
     *
     * History bytes are not a screen: the replay window is a bounded tail, so it
     * can begin mid-line, mid-escape or mid-frame of a full-screen program and
     * the client would render that fragment as current content. Exporting the
     * parsed screen instead makes what the user sees independent of how many
     * bytes were dropped, and keeps output frames applied after it consistent.
     */
    pub fn screen_snapshot(&self) -> (u16, u16, String) {
        let (rows, cols) = self.screen.screen().size();
        (
            rows.get(),
            cols.get(),
            self.screen.screen().contents_formatted(),
        )
    }
    pub fn generation(&self, expected: &str) -> Result<()> {
        if self.snapshot.context.generation != expected {
            return Err(TerminalError::new(
                "TERMINAL_CONTEXT_CHANGED",
                "SSH connection generation changed",
            ));
        }
        Ok(())
    }

    pub fn verify(&self, expected: &Stamp) -> Result<()> {
        if &self.snapshot.context != expected {
            return Err(TerminalError::new(
                "TERMINAL_CONTEXT_CHANGED",
                "Terminal environment or user input changed; refresh before replanning",
            ));
        }
        if self.snapshot.phase != "ready"
            || self.suspended
            || self.input_dirty
            || self.awaiting_prompt
            || (self.writer.is_none() && self.input_sender.is_none())
            || self.active.is_some()
            || self.reservation.is_some()
        {
            return Err(TerminalError::new(
                "TERMINAL_NOT_READY",
                "The current terminal is not an idle integrated Shell",
            ));
        }
        Ok(())
    }

    pub fn reserve(&mut self, expected: &Stamp, id: &str) -> Result<()> {
        self.verify(expected)?;
        self.reservation = Some(id.into());
        self.snapshot.phase = "approval".into();
        self.changed();
        Ok(())
    }

    pub fn reservation_current(&self, expected: &Stamp, id: &str) -> bool {
        &self.snapshot.context == expected
            && self.reservation.as_deref() == Some(id)
            && self.snapshot.phase == "approval"
            && !self.suspended
            && !self.input_dirty
            && !self.awaiting_prompt
    }

    pub fn release(&mut self, id: &str) {
        if self.reservation.as_deref() == Some(id) {
            self.reservation = None;
            if self.snapshot.phase == "approval" {
                self.snapshot.phase = "ready".into();
            }
            self.changed();
        }
    }

    pub fn user_input(&mut self, data: &str) -> Result<()> {
        if self.snapshot.phase == "initializing" || self.active.as_ref().is_some_and(|a| !a.ended) {
            return Err(TerminalError::new(
                "TERMINAL_INPUT_OWNED",
                "Interrupt and take over before typing into an Agent command",
            ));
        }
        if data.len() > 64 * 1024 || data.is_empty() {
            return Err(TerminalError::new(
                "INVALID_PARAMS",
                "Invalid terminal input",
            ));
        }
        if self.writer.is_none() && self.input_sender.is_none() {
            return Err(TerminalError::new(
                "TERMINAL_DISCONNECTED",
                "SSH terminal is disconnected",
            ));
        }
        self.reservation = None;
        self.snapshot.context.input_epoch += 1;
        self.input_dirty = true;
        self.awaiting_prompt = data.ends_with('\r') || data.ends_with('\n');
        self.submitted_busy = false;
        if !self.menu && !self.suspended {
            self.snapshot.phase = "user".into();
        }
        self.snapshot.input_owner = "user".into();
        self.changed();
        self.write(data)
    }

    /// Only the explicit, current user confirmation may initiate an unknown Shell.
    pub fn initialize(&mut self, expected: &Stamp) -> Result<()> {
        if &self.snapshot.context != expected
            || self.active.is_some()
            || self.reservation.is_some()
            || !matches!(self.snapshot.phase.as_str(), "unintegrated" | "unknown")
            || self.menu
            || (self.writer.is_none() && self.input_sender.is_none())
            || (self.input_dirty && !self.awaiting_prompt)
        {
            return Err(TerminalError::new(
                "TERMINAL_NOT_READY",
                "Shell confirmation is stale or a menu is still visible",
            ));
        }
        self.token = Uuid::new_v4().simple().to_string();
        self.parser = Parser::new(self.token.clone());
        self.snapshot.frames.clear();
        self.snapshot.context.frame_id.clear();
        self.snapshot.context.target_epoch += 1;
        self.snapshot.context.revision += 1;
        self.initializing = true;
        self.suspended = false;
        self.entering = None;
        self.snapshot.phase = "initializing".into();
        self.input_dirty = false;
        self.awaiting_prompt = true;
        self.snapshot.context.input_epoch += 1;
        self.changed();
        self.write(&shell::attach(&self.token))
    }

    pub fn begin(&mut self, expected: &Stamp, id: &str, command: &str) -> Result<()> {
        if !self.reservation_current(expected, id) {
            return Err(TerminalError::new(
                "TERMINAL_CONTEXT_CHANGED",
                "Terminal changed while approval was pending",
            ));
        }
        let input = shell::command(id, command)?;
        let input = if self
            .snapshot
            .frames
            .last()
            .is_some_and(|f| f.shell == "zsh")
        {
            format!("\x1b[200~{input}\x1b[201~\r")
        } else {
            format!("{input}\r")
        };
        self.reservation = None;
        self.active = Some(ActiveCommand {
            id: id.into(),
            started: false,
            output: Vec::new(),
            exit_code: None,
            truncated: false,
            ended: false,
        });
        self.snapshot.phase = "agent".into();
        self.snapshot.input_owner = "agent".into();
        self.awaiting_prompt = true;
        self.changed();
        self.write(&input)
    }

    fn write(&mut self, data: &str) -> Result<()> {
        if let Some(sender) = &self.input_sender {
            let packet = InputPacket {
                target_epoch: self.snapshot.context.target_epoch,
                frame_id: self.snapshot.context.frame_id.clone(),
                command_id: if self.snapshot.phase == "agent" {
                    self.active.as_ref().map(|a| a.id.clone())
                } else {
                    None
                },
                initializing: self.snapshot.phase == "initializing",
                data: data.as_bytes().to_vec(),
            };
            return sender.try_send(packet).map_err(|_| {
                TerminalError::new(
                    "TERMINAL_INPUT_BACKPRESSURE",
                    "Terminal input is busy; input was not queued",
                )
            });
        }
        let result = self
            .writer
            .as_mut()
            .ok_or_else(|| {
                TerminalError::new("TERMINAL_DISCONNECTED", "SSH terminal is disconnected")
            })?
            .write_all(data.as_bytes());
        if result.is_err() {
            self.disconnect();
            return Err(TerminalError::new(
                "TERMINAL_DISCONNECTED",
                "Unable to write to the SSH terminal",
            ));
        }
        Ok(())
    }

    pub fn input_current(&self, packet: &InputPacket) -> bool {
        self.snapshot.phase != "disconnected"
            && self.snapshot.context.target_epoch == packet.target_epoch
            && self.snapshot.context.frame_id == packet.frame_id
            && (!packet.initializing || self.snapshot.phase == "initializing")
            && packet.command_id.as_ref().is_none_or(|id| {
                self.snapshot.input_owner == "agent"
                    && self
                        .active
                        .as_ref()
                        .is_some_and(|active| &active.id == id && !active.ended)
            })
    }

    pub fn timeout(&mut self) {
        self.snapshot.phase = "unknown".into();
        self.snapshot.context.revision += 1;
        self.finish_unknown();
        self.changed();
    }

    /// A takeover request is not proof that the remote process tree stopped.
    pub fn interrupt(&mut self) -> Result<()> {
        self.reservation = None;
        self.snapshot.context.input_epoch += 1;
        self.snapshot.phase = "unknown".into();
        self.snapshot.input_owner = "user".into();
        self.input_dirty = true;
        self.awaiting_prompt = true;
        self.submitted_busy = true;
        self.finish_unknown();
        self.write("\u{3}")?;
        self.changed();
        Ok(())
    }

    pub fn receive(&mut self, bytes: &[u8]) {
        if self.snapshot.phase == "disconnected" {
            return;
        }
        for part in self.parser.feed(bytes) {
            match part {
                Part::Output(data) => {
                    self.screen.process(&data);
                    if let Some(active) = self.active.as_mut().filter(|a| a.started && !a.ended) {
                        let count = data
                            .len()
                            .min(COMMAND_LIMIT.saturating_sub(active.output.len()));
                        active.output.extend_from_slice(&data[..count]);
                        active.truncated |= count < data.len();
                    }
                    self.snapshot.output_sequence += 1;
                    self.replay_bytes += data.len();
                    self.replay.push_back((self.snapshot.output_sequence, data));
                    while self.replay_bytes > REPLAY_LIMIT {
                        if let Some((_, data)) = self.replay.pop_front() {
                            self.replay_bytes -= data.len();
                        } else {
                            break;
                        }
                    }
                    // Recognition is deny-only. It never grants Shell admission.
                    let screen = self.screen.screen().contents();
                    let menu = screen.contains("[Search]")
                        && screen.contains("IP:PORT")
                        && screen.contains("PROTO")
                        && screen.contains("NAME");
                    if menu && !self.menu {
                        self.snapshot.frames.clear();
                        self.snapshot.context.frame_id.clear();
                        self.snapshot.context.target_epoch += 1;
                        self.snapshot.context.revision += 1;
                        self.initializing = false;
                        self.suspend("TERMINAL_MENU");
                        self.snapshot.phase = "menu".into();
                    }
                    if !menu && self.menu && self.snapshot.phase == "menu" {
                        self.snapshot.phase = "unintegrated".into();
                    }
                    self.menu = menu;
                }
                Part::Event(event) => self.event(event),
                Part::Invalid => self.suspend("TERMINAL_PROTOCOL_INVALID"),
            }
        }
        self.changed();
    }

    fn suspend(&mut self, code: &'static str) {
        self.snapshot.phase = "unknown".into();
        self.snapshot.error = Some(code.into());
        self.suspended = true;
        self.initializing = false;
        self.entering = None;
        self.reservation = None;
        self.snapshot.context.revision += 1;
        self.finish_unknown();
    }

    fn event(&mut self, event: Event) {
        if event.kind == "failed" {
            if self.initializing || event.frame_id == self.snapshot.context.frame_id {
                self.suspend("TERMINAL_INTEGRATION_LOST");
            } else if self.entering.as_deref() == Some(event.parent_id.as_str()) {
                self.snapshot.phase = "unintegrated".into();
                self.snapshot.context.revision += 1;
                self.finish_unknown();
            }
            return;
        }
        if event.kind == "init" {
            if self.initializing
                && !self.menu
                && !self.suspended
                && self.snapshot.context.frame_id.is_empty()
                && self.write(&shell::bootstrap_payload()).is_err()
            {
                self.suspend("TERMINAL_INITIALIZATION_FAILED");
            }
            return;
        }
        if self.suspended || self.menu || self.retired.contains(&event.frame_id) {
            return;
        }
        let current = self.snapshot.context.frame_id.clone();
        if event.kind != "ready" && event.frame_id != current {
            return;
        }
        match event.kind.as_str() {
            "ready" => {
                let Some(frame) = event.frame() else {
                    self.suspend("TERMINAL_PROTOCOL_INVALID");
                    return;
                };
                if self.input_dirty
                    && (!self.awaiting_prompt || (!self.submitted_busy && !self.initializing))
                {
                    return;
                }
                if (self.snapshot.phase == "unintegrated" || self.snapshot.phase == "connecting")
                    && frame.id == current
                {
                    return;
                }
                if self
                    .active
                    .as_ref()
                    .is_some_and(|a| !a.started && current == frame.id)
                {
                    return;
                }
                let previous = self.snapshot.frames.last().cloned();
                if frame.id == current {
                    if let Some(last) = self.snapshot.frames.last_mut() {
                        *last = frame.clone();
                    }
                } else if self.initializing && frame.parent_id.is_empty() {
                    self.snapshot.frames = vec![frame.clone()];
                } else if self.entering.as_deref() == Some(frame.parent_id.as_str())
                    && frame.parent_id == current
                    && self.snapshot.frames.len() < 32
                {
                    self.snapshot.frames.push(frame.clone());
                } else {
                    self.suspend("TERMINAL_FRAME_UNEXPECTED");
                    return;
                }
                self.entering = None;
                if previous.as_ref() != Some(&frame) {
                    self.snapshot.context.revision += 1;
                }
                if previous.as_ref().is_none_or(|old| {
                    old.id != frame.id || old.host != frame.host || old.user != frame.user
                }) {
                    self.snapshot.context.target_epoch += 1;
                    if self.active.as_ref().is_some_and(|a| a.exit_code.is_none()) {
                        self.finish_unknown();
                    }
                }
                self.snapshot.context.frame_id = frame.id;
                self.initializing = false;
                self.input_dirty = false;
                self.awaiting_prompt = false;
                self.submitted_busy = false;
                self.snapshot.phase = "ready".into();
                self.snapshot.error = None;
                self.snapshot.input_owner = "user".into();
                if let Some(active) = self.active.as_mut() {
                    active.ended = true;
                }
            }
            "busy" => {
                self.snapshot.phase = if self.active.is_some() {
                    "agent"
                } else {
                    "user"
                }
                .into();
                if self.awaiting_prompt {
                    self.submitted_busy = true;
                }
                self.reservation = None;
            }
            "enter" => {
                self.entering = Some(current);
                self.snapshot.phase = "connecting".into();
                self.reservation = None;
                self.snapshot.context.revision += 1;
            }
            "return" => {
                self.entering = None;
                self.submitted_busy = true;
                self.awaiting_prompt = true;
                self.snapshot.phase = "user".into();
            }
            "opaque" => {
                self.snapshot.phase = "unintegrated".into();
                self.awaiting_prompt = true;
                self.submitted_busy = true;
                self.finish_unknown();
                self.reservation = None;
                self.snapshot.context.revision += 1;
            }
            "start" => {
                if let Some(active) = &mut self.active {
                    if event.fields.first() == Some(&active.id) {
                        active.started = true;
                    } else {
                        self.suspend("TERMINAL_COMMAND_UNEXPECTED");
                    }
                }
            }
            "done" => {
                if let Some(active) = &mut self.active {
                    if active.started && event.fields.len() == 2 && event.fields[0] == active.id {
                        active.exit_code = event.fields[1].parse::<i32>().ok();
                    }
                }
            }
            "leave" => {
                if let Some(frame) = self.snapshot.frames.pop() {
                    self.retired.insert(frame.id);
                }
                self.snapshot.context.frame_id = self
                    .snapshot
                    .frames
                    .last()
                    .map(|f| f.id.clone())
                    .unwrap_or_default();
                self.snapshot.phase = "unintegrated".into();
                self.snapshot.context.target_epoch += 1;
                self.snapshot.context.revision += 1;
                self.reservation = None;
                self.finish_unknown();
                if self.snapshot.frames.is_empty() {
                    self.suspend("TERMINAL_TARGET_LEFT");
                }
            }
            _ => {}
        }
    }

    pub fn finish_unknown(&mut self) {
        if let Some(active) = &mut self.active {
            active.ended = true;
        }
        self.changed.notify_waiters();
    }

    pub fn result(&mut self) -> Option<CommandResult> {
        if !self.active.as_ref().is_some_and(|a| a.ended) {
            return None;
        }
        let active = self.active.take()?;
        Some(CommandResult {
            output: String::from_utf8_lossy(&active.output).into(),
            exit_code: active.exit_code,
            status: if active.exit_code.is_some() {
                "completed"
            } else {
                "unknown"
            }
            .into(),
            truncated: active.truncated,
            context: self.snapshot.context.clone(),
            environment: self.snapshot.frames.clone(),
        })
    }

    pub fn disconnect(&mut self) {
        if self.snapshot.phase == "disconnected" {
            return;
        }
        self.writer = None;
        self.input_sender = None;
        self.master = None;
        self.snapshot.phase = "disconnected".into();
        self.snapshot.input_owner = "none".into();
        self.snapshot.context.revision += 1;
        self.reservation = None;
        self.finish_unknown();
        self.changed();
    }

    pub fn close(&mut self) {
        if let Some(pid) = self.child_pid.take() {
            #[cfg(unix)]
            unsafe {
                libc::kill(pid as i32, libc::SIGTERM);
            }
            #[cfg(not(unix))]
            if let Some(killer) = &mut self.killer {
                if let Err(error) = killer.kill() {
                    tracing::warn!(%error, "Terminal close failed");
                }
            }
        }
        self.disconnect();
    }
}
