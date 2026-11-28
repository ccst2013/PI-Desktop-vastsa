use std::collections::HashMap;

use super::types::Frame;

const PREFIX: &[u8] = b"\x1b]777;AIE;";
const MAX_EVENT: usize = 24_000;

#[derive(Debug, Clone)]
pub struct Event {
    pub frame_id: String,
    pub parent_id: String,
    pub kind: String,
    pub fields: Vec<String>,
}

pub enum Part {
    Output(Vec<u8>),
    Event(Event),
    Invalid,
}

/// Streaming OSC parser. Clipboard requests and our control records never reach xterm.
pub struct Parser {
    pending: Vec<u8>,
    token: String,
    sequences: HashMap<String, u64>,
}

impl Parser {
    pub fn new(token: String) -> Self {
        Self {
            pending: Vec::new(),
            token,
            sequences: HashMap::new(),
        }
    }

    pub fn feed(&mut self, bytes: &[u8]) -> Vec<Part> {
        self.pending.extend_from_slice(bytes);
        let mut parts = Vec::new();
        loop {
            let start = self.pending.windows(2).position(|p| p == b"\x1b]");
            let Some(start) = start else {
                let keep = usize::from(self.pending.last() == Some(&0x1b));
                let count = self.pending.len().saturating_sub(keep);
                if count > 0 {
                    parts.push(Part::Output(self.pending.drain(..count).collect()));
                }
                break;
            };
            if start > 0 {
                parts.push(Part::Output(self.pending.drain(..start).collect()));
            }
            let end = self.pending.iter().enumerate().find_map(|(at, byte)| {
                if *byte == 7 {
                    Some((at, 1))
                } else if *byte == 0x1b && self.pending.get(at + 1) == Some(&b'\\') {
                    Some((at, 2))
                } else {
                    None
                }
            });
            let Some((end, tail)) = end else {
                if self.pending.len() > MAX_EVENT {
                    self.pending.clear();
                    parts.push(Part::Invalid);
                }
                break;
            };
            let raw: Vec<u8> = self.pending.drain(..end + tail).collect();
            if raw.starts_with(PREFIX) {
                match self.parse(&raw[PREFIX.len()..end]) {
                    Some(event) => parts.push(Part::Event(event)),
                    None => parts.push(Part::Invalid),
                }
            } else if !raw.starts_with(b"\x1b]52;") {
                parts.push(Part::Output(raw));
            }
        }
        parts
    }

    fn parse(&mut self, bytes: &[u8]) -> Option<Event> {
        if bytes.len() > MAX_EVENT {
            return None;
        }
        let text = std::str::from_utf8(bytes).ok()?;
        let mut fields = text.split(';');
        if fields.next()? != self.token {
            return None;
        }
        let id = fields.next()?;
        let parent = fields.next()?;
        let sequence = fields.next()?.parse::<u64>().ok()?;
        let kind = fields.next()?;
        if !valid_id(id)
            || (!parent.is_empty() && !valid_id(parent))
            || !matches!(
                kind,
                "ready"
                    | "busy"
                    | "start"
                    | "done"
                    | "leave"
                    | "opaque"
                    | "enter"
                    | "return"
                    | "init"
                    | "failed"
            )
            || self.sequences.get(id).is_some_and(|old| sequence <= *old)
            || (self.sequences.len() >= 64 && !self.sequences.contains_key(id))
        {
            return None;
        }
        self.sequences.insert(id.to_string(), sequence);
        Some(Event {
            frame_id: id.to_string(),
            parent_id: parent.to_string(),
            kind: kind.to_string(),
            fields: fields.map(str::to_string).collect(),
        })
    }
}

fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() < 128
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-')
}

fn decode(value: &str, limit: usize) -> Option<String> {
    if value.len() > limit * 2 {
        return None;
    }
    let text = String::from_utf8(hex::decode(value).ok()?).ok()?;
    if text.chars().any(char::is_control) {
        return None;
    }
    Some(text)
}

impl Event {
    pub fn frame(&self) -> Option<Frame> {
        if self.kind != "ready" || self.fields.len() != 4 {
            return None;
        }
        let shell = &self.fields[2];
        if !matches!(shell.as_str(), "bash" | "zsh") {
            return None;
        }
        Some(Frame {
            id: self.frame_id.clone(),
            parent_id: self.parent_id.clone(),
            host: decode(&self.fields[0], 255)?,
            user: decode(&self.fields[1], 128)?,
            shell: shell.clone(),
            cwd: decode(&self.fields[3], 4096)?,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn split_records_osc52_and_replays_are_safe() {
        let mut parser = Parser::new("key".into());
        let parts = parser.feed(b"hello\x1b]777;AIE;key;f;;1;rea");
        assert!(matches!(&parts[0], Part::Output(x) if x == b"hello"));
        let parts = parser.feed(b"dy;686f7374;75736572;bash;2f\x07\x1b]52;c;secret\x07world");
        assert!(matches!(&parts[0], Part::Event(e) if e.frame().unwrap().host == "host"));
        assert!(matches!(&parts[1], Part::Output(x) if x == b"world"));
        assert!(matches!(
            &parser.feed(b"\x1b]777;AIE;key;f;;1;busy;\x07")[0],
            Part::Invalid
        ));
    }
    #[test]
    fn bad_tokens_and_large_records_never_activate() {
        let mut parser = Parser::new("key".into());
        assert!(matches!(
            &parser.feed(b"\x1b]777;AIE;wrong;f;;2;busy;\x07")[0],
            Part::Invalid
        ));
        let mut raw = b"\x1b]777;AIE;".to_vec();
        raw.extend(vec![b'a'; MAX_EVENT + 1]);
        assert!(matches!(&parser.feed(&raw)[0], Part::Invalid));
    }
}
