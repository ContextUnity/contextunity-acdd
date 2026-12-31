//! Bounded versioned NDJSON stdio wire protocol, fail-closed sender ACL, and backoff policy.

use crate::config::ChannelConfig;
use acdd_core::errors::{AcddError, ErrorCode::WorkflowSchemaInvalid as SchemaErr};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::io::{self, BufRead};
use std::time::Duration;

const PROTOCOL_VERSION: u32 = 1;
pub const MAX_NDJSON_FRAME_BYTES: usize = 256 * 1024;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InboundFrame {
    pub v: u32,
    pub id: String,
    pub sender: String,
    pub chat_id: String,
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ts: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OutboundFrame {
    pub v: u32,
    pub chat_id: String,
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reply_to: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ChannelOutFrame {
    Inbound(InboundFrame),
    Health {
        v: u32,
        status: String,
    },
    Error {
        v: u32,
        code: String,
        message: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ChannelInFrame {
    Outbound(OutboundFrame),
    Ping { v: u32, seq: u64 },
}

#[derive(Debug, PartialEq, Eq)]
pub enum BoundedLine {
    Eof,
    Line(Vec<u8>),
    Oversized,
}

fn finish(mut buf: Vec<u8>, over: bool) -> BoundedLine {
    if over {
        return BoundedLine::Oversized;
    }
    if buf.last() == Some(&b'\r') {
        buf.pop();
    }
    BoundedLine::Line(buf)
}

pub fn read_bounded_line<R: BufRead>(r: &mut R, max: usize) -> io::Result<BoundedLine> {
    let (mut buf, mut over, mut saw) = (Vec::new(), false, false);
    loop {
        let chunk = r.fill_buf()?;
        if chunk.is_empty() {
            return Ok(if saw {
                finish(buf, over)
            } else {
                BoundedLine::Eof
            });
        }
        saw = true;
        let nl = chunk.iter().position(|&b| b == b'\n');
        let slice = nl.map_or(chunk, |i| &chunk[..i]);
        if !over && buf.len().saturating_add(slice.len()) > max {
            (over, buf) = (true, Vec::new());
        } else if !over {
            buf.extend_from_slice(slice);
        }
        let n = nl.map_or(chunk.len(), |i| i + 1);
        r.consume(n);
        if nl.is_some() {
            return Ok(finish(buf, over));
        }
    }
}

fn check_ver(v: u32) -> Result<(), AcddError> {
    (v == PROTOCOL_VERSION)
        .then_some(())
        .ok_or_else(|| AcddError::new(SchemaErr, format!("v={v}")))
}

pub fn parse_out_frame(line: &[u8]) -> Result<ChannelOutFrame, AcddError> {
    if line.len() > MAX_NDJSON_FRAME_BYTES {
        return Err(AcddError::new(SchemaErr, "frame exceeds 256 KiB cap"));
    }
    let f: ChannelOutFrame = serde_json::from_slice(line)
        .map_err(|e| AcddError::new(SchemaErr, format!("ndjson: {e}")))?;
    let v = match &f {
        ChannelOutFrame::Inbound(x) => x.v,
        ChannelOutFrame::Health { v, .. } | ChannelOutFrame::Error { v, .. } => *v,
    };
    check_ver(v)?;
    Ok(f)
}

pub fn encode_in_frame(frame: &ChannelInFrame) -> Result<Vec<u8>, AcddError> {
    let v = match frame {
        ChannelInFrame::Outbound(x) => x.v,
        ChannelInFrame::Ping { v, .. } => *v,
    };
    check_ver(v)?;
    let mut out =
        serde_json::to_vec(frame).map_err(|e| AcddError::new(SchemaErr, format!("encode: {e}")))?;
    out.push(b'\n');
    (out.len() <= MAX_NDJSON_FRAME_BYTES)
        .then_some(out)
        .ok_or_else(|| AcddError::new(SchemaErr, "outbound exceeds 256 KiB cap"))
}

#[derive(Debug, Clone)]
pub struct SenderAcl {
    senders: BTreeSet<String>,
    chats: BTreeSet<String>,
}

impl SenderAcl {
    pub fn from_config(cfg: &ChannelConfig) -> Self {
        Self {
            senders: cfg.allowed_senders.iter().cloned().collect(),
            chats: cfg.allowed_chats.iter().cloned().collect(),
        }
    }

    pub fn is_allowed(&self, sender: &str, chat_id: &str) -> bool {
        !self.senders.is_empty()
            && self.senders.contains(sender)
            && (self.chats.is_empty() || self.chats.contains(chat_id))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BackoffPolicy {
    pub base: Duration,
    pub max: Duration,
}

impl Default for BackoffPolicy {
    fn default() -> Self {
        Self {
            base: Duration::from_millis(200),
            max: Duration::from_secs(30),
        }
    }
}

impl BackoffPolicy {
    pub fn delay_for_attempt(&self, attempt: u32) -> Duration {
        let factor = 1u32.checked_shl(attempt.min(20)).unwrap_or(u32::MAX);
        self.base.saturating_mul(factor).min(self.max)
    }
}
