//! Boundary-safe, zero-regex streaming pre-hash secret scrubber.

use crate::digest::ScrubberVersion;

/// Canonical rule-set version for [`StreamScrubber`].
pub const CURRENT_SCRUBBER_VERSION: &str = "1";

const REDACTED: &[u8] = b"[REDACTED]";
const REDACTED_PEM: &[u8] = b"[REDACTED_PEM]";
/// Strict upper bound on retained lookahead bytes (<= 4 KiB).
const MAX_OVERLAP_BYTES: usize = 2048;

macro_rules! pem {
    ($l:expr) => {
        (
            concat!("-----BEGIN ", $l, "-----").as_bytes(),
            concat!("-----END ", $l, "-----").as_bytes(),
        )
    };
}
const PEM_PAIRS: &[(&[u8], &[u8])] = &[
    pem!("RSA PRIVATE KEY"),
    pem!("EC PRIVATE KEY"),
    pem!("OPENSSH PRIVATE KEY"),
    pem!("DSA PRIVATE KEY"),
    pem!("ENCRYPTED PRIVATE KEY"),
    pem!("PRIVATE KEY"),
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct IdentTracker {
    len: usize,
    prefix: [u8; 8],
    suffix: [u8; 9],
}

impl IdentTracker {
    fn new(first: u8) -> Self {
        let mut tracker = Self {
            len: 0,
            prefix: [0; 8],
            suffix: [0; 9],
        };
        tracker.push(first);
        tracker
    }

    fn push(&mut self, b: u8) {
        if self.len < self.prefix.len() {
            self.prefix[self.len] = b;
        }
        self.suffix.copy_within(1.., 0);
        self.suffix[self.suffix.len() - 1] = b;
        self.len = self.len.saturating_add(1);
    }

    fn is_bearer(&self) -> bool {
        self.len == 6 && self.prefix[..6].eq_ignore_ascii_case(b"Bearer")
    }

    fn is_secret_key(&self) -> bool {
        const EXACT: &[&[u8]] = &[b"API_KEY", b"APIKEY", b"SECRET", b"TOKEN", b"PASSWORD"];
        const SUFFIXES: &[&[u8]] = &[b"KEY", b"SECRET", b"TOKEN", b"PASSWORD"];
        if self.len <= self.prefix.len()
            && EXACT
                .iter()
                .any(|k| self.prefix[..self.len].eq_ignore_ascii_case(k))
        {
            return true;
        }
        SUFFIXES.iter().any(|s| {
            let need = s.len() + 1;
            self.len > need && {
                let start = self.suffix.len() - need;
                matches!(self.suffix[start], b'_' | b'-')
                    && self.suffix[start + 1..].eq_ignore_ascii_case(s)
            }
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum KvPhase {
    KeyQuote,
    BeforeDelim,
    AfterDelim,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ValueKind {
    Unquoted,
    Jwt(usize),
    Quoted { quote: u8, escaped: bool },
    EscapedQuoted { quote: u8, bs: u8 },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ScrubberState {
    Normal,
    InIdent(IdentTracker),
    AfterBearer {
        seen_ws: bool,
        fallback_redact: bool,
    },
    AfterSecretKey(KvPhase),
    AtKvValue,
    AtUnquoted(bool),
    AtQuoted {
        quote: u8,
        escaped: bool,
        saw_ws: bool,
    },
    InPemBlock {
        end: &'static [u8],
        resume: Option<ValueKind>,
    },
    InSecretValue(ValueKind),
}

enum Step {
    Advance(usize),
    Wait,
}

/// Deterministic, O(1)-memory streaming byte-level secret redactor.
#[derive(Debug, Clone)]
pub struct StreamScrubber {
    version: ScrubberVersion,
    state: ScrubberState,
    tail: Vec<u8>,
    last_byte: Option<u8>,
}

impl Default for StreamScrubber {
    fn default() -> Self {
        Self::new()
    }
}

impl StreamScrubber {
    /// Constructs a new [`StreamScrubber`] pinned to [`CURRENT_SCRUBBER_VERSION`].
    pub fn new() -> Self {
        let version = ScrubberVersion::new(CURRENT_SCRUBBER_VERSION)
            .expect("CURRENT_SCRUBBER_VERSION is a valid non-empty version");
        Self {
            version,
            state: ScrubberState::Normal,
            tail: Vec::new(),
            last_byte: None,
        }
    }

    /// Returns the validated [`ScrubberVersion`] for this scrubber instance.
    pub fn version(&self) -> &ScrubberVersion {
        &self.version
    }

    /// Incrementally scrubs `input`, appending redacted bytes into `out`.
    pub fn scrub_chunk(&mut self, input: &[u8], out: &mut Vec<u8>) {
        let mut rest = input;
        while !rest.is_empty() {
            let room = MAX_OVERLAP_BYTES.saturating_sub(self.tail.len());
            if room == 0 {
                self.drain(out, false);
                continue;
            }
            let take = rest.len().min(room);
            self.tail.extend_from_slice(&rest[..take]);
            rest = &rest[take..];
            self.drain(out, false);
        }
    }

    /// Finalizes the stream, flushing or fail-closed redacting any buffered tail.
    pub fn finish(mut self, out: &mut Vec<u8>) {
        self.drain(out, true);
        self.tail.clear();
    }

    fn drain(&mut self, out: &mut Vec<u8>, eof: bool) {
        let mut scan = Scan {
            state: &mut self.state,
            last_byte: &mut self.last_byte,
            eof,
            out,
        };
        let mut pos = 0usize;
        while pos < self.tail.len() {
            match scan.step(&self.tail[pos..]) {
                Step::Advance(n) => pos += n,
                Step::Wait => break,
            }
        }
        if pos > 0 {
            self.tail.drain(..pos);
        }
    }
}

struct Scan<'a> {
    state: &'a mut ScrubberState,
    last_byte: &'a mut Option<u8>,
    eof: bool,
    out: &'a mut Vec<u8>,
}

impl Scan<'_> {
    fn emit_slice(&mut self, bytes: &[u8]) {
        if let Some(&last) = bytes.last() {
            self.out.extend_from_slice(bytes);
            *self.last_byte = Some(last);
        }
    }

    fn try_enter_pem(&mut self, rem: &[u8]) -> Option<Step> {
        self.try_enter_pem_mode(rem, true, None)
    }

    fn try_enter_pem_mode(
        &mut self,
        rem: &[u8],
        emit_marker: bool,
        resume: Option<ValueKind>,
    ) -> Option<Step> {
        match probe_pem_begin(rem, self.eof) {
            PemProbe::None => None,
            PemProbe::Wait => Some(Step::Wait),
            PemProbe::Match(len, end) => {
                if emit_marker {
                    self.out.extend_from_slice(REDACTED_PEM);
                }
                *self.state = ScrubberState::InPemBlock { end, resume };
                *self.last_byte = Some(b'-');
                Some(Step::Advance(len))
            }
        }
    }

    fn step_pem_in_secret(&mut self, rem: &[u8], i: usize, resume: ValueKind) -> Option<Step> {
        match self.try_enter_pem_mode(&rem[i..], false, Some(resume)) {
            Some(Step::Wait) => Some(if i > 0 { Step::Advance(i) } else { Step::Wait }),
            Some(Step::Advance(n)) => Some(Step::Advance(i + n)),
            None => None,
        }
    }

    fn step(&mut self, rem: &[u8]) -> Step {
        match *self.state {
            ScrubberState::Normal => self.step_normal(rem),
            ScrubberState::InIdent(tracker) => self.step_ident(rem, tracker),
            ScrubberState::AfterBearer {
                seen_ws,
                fallback_redact,
            } => self.step_after_bearer(rem, seen_ws, fallback_redact),
            ScrubberState::AfterSecretKey(phase) => match phase {
                KvPhase::KeyQuote => self.step_key_quote(rem),
                KvPhase::BeforeDelim => self.step_before_delim(rem),
                KvPhase::AfterDelim => self.step_after_delim(rem),
            },
            ScrubberState::AtKvValue => self.step_at_kv_value(rem),
            ScrubberState::AtUnquoted(allow_bearer) => self.step_at_unquoted(rem, allow_bearer),
            ScrubberState::AtQuoted {
                quote,
                escaped,
                saw_ws,
            } => self.step_at_quoted(rem, quote, escaped, saw_ws),
            ScrubberState::InPemBlock { end, resume } => self.step_pem(rem, end, resume),
            ScrubberState::InSecretValue(kind) => match kind {
                ValueKind::Unquoted => self.step_unquoted_secret(rem),
                ValueKind::Jwt(dots) => self.step_jwt_secret(rem, dots),
                ValueKind::Quoted { quote, escaped } => {
                    self.step_quoted_secret(rem, quote, escaped)
                }
                ValueKind::EscapedQuoted { quote, bs } => self.step_escaped_secret(rem, quote, bs),
            },
        }
    }

    fn step_normal(&mut self, rem: &[u8]) -> Step {
        if let Some(step) = self.try_enter_pem(rem) {
            return step;
        }
        let b = rem[0];
        if b == b'\\' {
            if rem.len() < 2 && !self.eof {
                return Step::Wait;
            }
            if rem.get(1).is_some_and(|&c| matches!(c, b'n' | b'r' | b't')) {
                self.out.extend_from_slice(&rem[..2]);
                *self.last_byte = Some(b'\\');
                return Step::Advance(2);
            }
            if rem.get(1) == Some(&b'\\') {
                self.emit_slice(&rem[..1]);
                return Step::Advance(1);
            }
        }
        let at_word_start = !self.last_byte.is_some_and(is_key_word_byte);
        if b == b'e' && at_word_start {
            if let Some(step) = self.try_jwt(rem) {
                return step;
            }
        }
        if is_key_word_byte(b) && at_word_start {
            *self.state = ScrubberState::InIdent(IdentTracker::new(b));
        }
        self.emit_slice(&rem[..1]);
        Step::Advance(1)
    }

    fn try_jwt(&mut self, rem: &[u8]) -> Option<Step> {
        if !rem.starts_with(b"eyJ") {
            return (!self.eof && b"eyJ".starts_with(rem)).then_some(Step::Wait);
        }
        let mut len = 0;
        let mut pem_wait = false;
        while len < rem.len() && (is_ident_byte(rem[len]) || rem[len] == b'.') {
            if rem[len] == b'-' {
                match probe_pem_begin(&rem[len..], self.eof) {
                    PemProbe::Wait => {
                        pem_wait = true;
                        break;
                    }
                    PemProbe::Match(_, _) => break,
                    PemProbe::None => {}
                }
            }
            len += 1;
        }
        if (len == rem.len() || pem_wait) && !self.eof {
            if rem.len() < MAX_OVERLAP_BYTES {
                return Some(Step::Wait);
            }
            let dots = rem[..len].iter().rev().take_while(|&&c| c == b'.').count();
            self.out.extend_from_slice(REDACTED);
            *self.state = ScrubberState::InSecretValue(ValueKind::Jwt(dots));
            return Some(Step::Advance(len));
        }
        let dots = rem[..len].iter().rev().take_while(|&&c| c == b'.').count();
        let trimmed = &rem[..len - dots];
        if is_three_segment_jwt(trimmed) {
            self.out.extend_from_slice(REDACTED);
            *self.last_byte = trimmed.last().copied();
            return Some(Step::Advance(trimmed.len()));
        }
        None
    }

    fn step_ident(&mut self, rem: &[u8], mut tracker: IdentTracker) -> Step {
        if rem[0] == b'-' {
            if let Some(step) = self.try_enter_pem(rem) {
                return step;
            }
            if rem.starts_with(b"-eyJ") {
                self.emit_slice(&rem[..1]);
                *self.state = ScrubberState::Normal;
                return Step::Advance(1);
            }
            if !self.eof && b"-eyJ".starts_with(rem) {
                return Step::Wait;
            }
            tracker.push(b'-');
            self.emit_slice(&rem[..1]);
            *self.state = ScrubberState::InIdent(tracker);
            return Step::Advance(1);
        }
        let count = rem
            .iter()
            .position(|&c| !is_ident_byte(c) || c == b'-')
            .unwrap_or(rem.len());
        if count > 0 {
            for &b in &rem[..count] {
                tracker.push(b);
            }
            self.emit_slice(&rem[..count]);
            *self.state = ScrubberState::InIdent(tracker);
            return Step::Advance(count);
        }
        *self.state = if tracker.is_bearer() {
            ScrubberState::AfterBearer {
                seen_ws: false,
                fallback_redact: false,
            }
        } else if tracker.is_secret_key() {
            ScrubberState::AfterSecretKey(KvPhase::KeyQuote)
        } else {
            ScrubberState::Normal
        };
        Step::Advance(0)
    }

    fn step_after_bearer(&mut self, rem: &[u8], seen_ws: bool, fallback_redact: bool) -> Step {
        let ws = rem.iter().take_while(|&&c| is_hws(c)).count();
        if ws > 0 {
            self.emit_slice(&rem[..ws]);
            *self.state = ScrubberState::AfterBearer {
                seen_ws: true,
                fallback_redact,
            };
            return Step::Advance(ws);
        }
        *self.state = if seen_ws {
            ScrubberState::AtUnquoted(false)
        } else if fallback_redact {
            self.out.extend_from_slice(REDACTED);
            ScrubberState::InSecretValue(ValueKind::Unquoted)
        } else {
            ScrubberState::Normal
        };
        Step::Advance(0)
    }

    fn step_key_quote(&mut self, rem: &[u8]) -> Step {
        *self.state = ScrubberState::AfterSecretKey(KvPhase::BeforeDelim);
        if rem[0] == b'\\' {
            if rem.len() < 2 && !self.eof {
                *self.state = ScrubberState::AfterSecretKey(KvPhase::KeyQuote);
                return Step::Wait;
            }
            if rem.get(1).is_some_and(|&c| matches!(c, b'"' | b'\'')) {
                self.emit_slice(&rem[..2]);
                return Step::Advance(2);
            }
        } else if matches!(rem[0], b'"' | b'\'') {
            self.emit_slice(&rem[..1]);
            return Step::Advance(1);
        }
        Step::Advance(0)
    }

    fn step_before_delim(&mut self, rem: &[u8]) -> Step {
        let ws = rem.iter().take_while(|&&c| is_hws(c)).count();
        if ws > 0 {
            self.emit_slice(&rem[..ws]);
            *self.state = ScrubberState::AfterSecretKey(KvPhase::BeforeDelim);
            return Step::Advance(ws);
        }
        if matches!(rem[0], b'=' | b':') {
            self.emit_slice(&rem[..1]);
            *self.state = ScrubberState::AfterSecretKey(KvPhase::AfterDelim);
            return Step::Advance(1);
        }
        *self.state = ScrubberState::Normal;
        Step::Advance(0)
    }

    fn step_after_delim(&mut self, rem: &[u8]) -> Step {
        let ws = rem.iter().take_while(|&&c| is_hws(c)).count();
        if ws > 0 {
            self.emit_slice(&rem[..ws]);
            *self.state = ScrubberState::AfterSecretKey(KvPhase::AfterDelim);
            return Step::Advance(ws);
        }
        *self.state = ScrubberState::AtKvValue;
        Step::Advance(0)
    }

    fn step_at_kv_value(&mut self, rem: &[u8]) -> Step {
        if rem[0] == b'\\' {
            if rem.len() < 2 && !self.eof {
                return Step::Wait;
            }
            if let Some(&quote) = rem.get(1).filter(|&&c| matches!(c, b'"' | b'\'')) {
                self.emit_slice(&rem[..2]);
                *self.state = ScrubberState::AtQuoted {
                    quote,
                    escaped: true,
                    saw_ws: false,
                };
                return Step::Advance(2);
            }
        } else if matches!(rem[0], b'"' | b'\'') {
            self.emit_slice(&rem[..1]);
            *self.state = ScrubberState::AtQuoted {
                quote: rem[0],
                escaped: false,
                saw_ws: false,
            };
            return Step::Advance(1);
        }
        *self.state = ScrubberState::AtUnquoted(true);
        Step::Advance(0)
    }

    fn step_at_unquoted(&mut self, rem: &[u8], allow_bearer: bool) -> Step {
        if let Some(step) = self.try_enter_pem_mode(rem, true, Some(ValueKind::Unquoted)) {
            return step;
        }
        if allow_bearer {
            if let Some(step) = self.try_bearer_prefix(rem) {
                return step;
            }
        }
        if is_value_terminator(rem[0]) {
            *self.state = ScrubberState::Normal;
        } else {
            self.out.extend_from_slice(REDACTED);
            *self.state = ScrubberState::InSecretValue(ValueKind::Unquoted);
        }
        Step::Advance(0)
    }

    fn try_bearer_prefix(&mut self, rem: &[u8]) -> Option<Step> {
        if rem.len() < 6 {
            return (!self.eof && b"bearer".starts_with(&rem.to_ascii_lowercase()))
                .then_some(Step::Wait);
        }
        if !rem[..6].eq_ignore_ascii_case(b"Bearer") {
            return None;
        }
        if rem.len() == 6 && !self.eof {
            return Some(Step::Wait);
        }
        if rem.get(6).is_some_and(|&c| is_hws(c)) {
            let ws_end = 6 + rem[6..].iter().take_while(|&&c| is_hws(c)).count();
            if ws_end == rem.len() && !self.eof && rem.len() < MAX_OVERLAP_BYTES {
                return Some(Step::Wait);
            }
            if rem.get(ws_end).is_some_and(|&c| !is_value_terminator(c)) {
                self.emit_slice(&rem[..ws_end]);
                *self.state = ScrubberState::AtUnquoted(false);
                return Some(Step::Advance(ws_end));
            }
        }
        self.out.extend_from_slice(REDACTED);
        *self.state = ScrubberState::InSecretValue(ValueKind::Unquoted);
        Some(Step::Advance(6))
    }

    fn step_at_quoted(&mut self, rem: &[u8], quote: u8, escaped: bool, saw_ws: bool) -> Step {
        let ws = rem.iter().take_while(|&&c| is_hws(c)).count();
        if ws > 0 {
            *self.state = ScrubberState::AtQuoted {
                quote,
                escaped,
                saw_ws: true,
            };
            return Step::Advance(ws);
        }
        let b = rem[0];
        let is_close = if escaped {
            if b == b'\\' && rem.len() < 2 && !self.eof {
                return Step::Wait;
            }
            b == b'\\' && rem.get(1) == Some(&quote)
        } else {
            b == quote
        };
        if is_close {
            if saw_ws {
                self.out.extend_from_slice(REDACTED);
            }
            *self.state = ScrubberState::Normal;
            return Step::Advance(0);
        }
        let kind = if escaped {
            ValueKind::EscapedQuoted { quote, bs: 0 }
        } else {
            ValueKind::Quoted {
                quote,
                escaped: false,
            }
        };
        if let Some(step) = self.try_enter_pem_mode(rem, true, Some(kind)) {
            return step;
        }
        self.out.extend_from_slice(REDACTED);
        *self.state = ScrubberState::InSecretValue(kind);
        Step::Advance(0)
    }

    fn step_pem(&mut self, rem: &[u8], end: &'static [u8], resume: Option<ValueKind>) -> Step {
        if let Some(found) = find_subslice(rem, end) {
            *self.last_byte = Some(b'-');
            *self.state = resume.map_or(ScrubberState::Normal, ScrubberState::InSecretValue);
            return Step::Advance(found + end.len());
        }
        let drop = rem.len().saturating_sub(end.len() - 1);
        match (self.eof, drop) {
            (true, _) => Step::Advance(rem.len()),
            (false, 0) => Step::Wait,
            (false, n) => Step::Advance(n),
        }
    }

    fn step_unquoted_secret(&mut self, rem: &[u8]) -> Step {
        for (i, &b) in rem.iter().enumerate() {
            if is_value_terminator(b) {
                *self.state = ScrubberState::Normal;
                return Step::Advance(i);
            }
            if let Some(step) = self.step_pem_in_secret(rem, i, ValueKind::Unquoted) {
                return step;
            }
        }
        Step::Advance(rem.len())
    }

    fn step_jwt_secret(&mut self, rem: &[u8], mut trailing_dots: usize) -> Step {
        for (i, &b) in rem.iter().enumerate() {
            if b == b'.' {
                trailing_dots += 1;
            } else if is_ident_byte(b) {
                if let Some(step) = self.step_pem_in_secret(rem, i, ValueKind::Jwt(0)) {
                    if matches!(step, Step::Advance(n) if n == i) {
                        *self.state = ScrubberState::InSecretValue(ValueKind::Jwt(trailing_dots));
                    }
                    return step;
                }
                trailing_dots = 0;
            } else {
                self.emit_dots(trailing_dots);
                *self.state = ScrubberState::Normal;
                return Step::Advance(i);
            }
        }
        if self.eof {
            self.emit_dots(trailing_dots);
            *self.state = ScrubberState::Normal;
        } else {
            *self.state = ScrubberState::InSecretValue(ValueKind::Jwt(trailing_dots));
        }
        Step::Advance(rem.len())
    }

    fn emit_dots(&mut self, count: usize) {
        if count > 0 {
            self.out.resize(self.out.len() + count, b'.');
            *self.last_byte = Some(b'.');
        }
    }

    fn step_quoted_secret(&mut self, rem: &[u8], quote: u8, mut escaped: bool) -> Step {
        for (i, &b) in rem.iter().enumerate() {
            if !escaped && b == quote {
                *self.state = ScrubberState::Normal;
                return Step::Advance(i);
            }
            let resume = ValueKind::Quoted {
                quote,
                escaped: false,
            };
            if let Some(step) = self.step_pem_in_secret(rem, i, resume) {
                if matches!(step, Step::Advance(n) if n == i) {
                    *self.state =
                        ScrubberState::InSecretValue(ValueKind::Quoted { quote, escaped });
                }
                return step;
            }
            escaped = !escaped && b == b'\\';
        }
        *self.state = ScrubberState::InSecretValue(ValueKind::Quoted { quote, escaped });
        Step::Advance(rem.len())
    }

    fn step_escaped_secret(&mut self, rem: &[u8], quote: u8, mut bs: u8) -> Step {
        for (i, &b) in rem.iter().enumerate() {
            let resume = ValueKind::EscapedQuoted { quote, bs: 0 };
            if let Some(step) = self.step_pem_in_secret(rem, i, resume) {
                if matches!(step, Step::Advance(n) if n == i) {
                    *self.state =
                        ScrubberState::InSecretValue(ValueKind::EscapedQuoted { quote, bs });
                }
                return step;
            }
            if b == b'\\' {
                bs = if bs == 0 { 1 } else { (bs % 4) + 1 };
            } else if b == quote && bs == 1 {
                self.emit_slice(b"\\");
                *self.state = ScrubberState::Normal;
                return Step::Advance(i);
            } else {
                bs = 0;
            }
        }
        *self.state = ScrubberState::InSecretValue(ValueKind::EscapedQuoted { quote, bs });
        Step::Advance(rem.len())
    }
}

enum PemProbe {
    None,
    Wait,
    Match(usize, &'static [u8]),
}

fn probe_pem_begin(rem: &[u8], eof: bool) -> PemProbe {
    if rem[0] != b'-' {
        return PemProbe::None;
    }
    for &(begin, end) in PEM_PAIRS {
        if rem.starts_with(begin) {
            return PemProbe::Match(begin.len(), end);
        }
        if !eof && begin.starts_with(rem) {
            return PemProbe::Wait;
        }
    }
    PemProbe::None
}

fn find_subslice(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack.windows(needle.len()).position(|w| w == needle)
}

fn is_hws(b: u8) -> bool {
    matches!(b, b' ' | b'\t')
}

fn is_key_word_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

fn is_ident_byte(b: u8) -> bool {
    is_key_word_byte(b) || b == b'-'
}

fn is_value_terminator(b: u8) -> bool {
    b"\0 \t\r\n,;&)]}\"'".contains(&b)
}

fn is_three_segment_jwt(bytes: &[u8]) -> bool {
    let mut parts = bytes.split(|&b| b == b'.');
    matches!((parts.next(), parts.next(), parts.next(), parts.next()), (Some(a), Some(b), Some(c), None) if !a.is_empty() && !b.is_empty() && !c.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run_split(input: &[u8], chunk_size: usize) -> Vec<u8> {
        let mut scrubber = StreamScrubber::new();
        let mut out = Vec::new();
        if chunk_size == 0 {
            scrubber.scrub_chunk(input, &mut out);
            assert!(
                scrubber.tail.len() <= MAX_OVERLAP_BYTES,
                "tail exceeded bound: {}",
                scrubber.tail.len()
            );
        } else {
            for part in input.chunks(chunk_size) {
                scrubber.scrub_chunk(part, &mut out);
                assert!(
                    scrubber.tail.len() <= MAX_OVERLAP_BYTES,
                    "tail exceeded bound: {}",
                    scrubber.tail.len()
                );
            }
        }
        scrubber.finish(&mut out);
        out
    }

    #[test]
    fn exposes_current_scrubber_version() {
        let scrubber = StreamScrubber::new();
        assert_eq!(scrubber.version().as_str(), CURRENT_SCRUBBER_VERSION);
    }

    #[test]
    fn empty_stream_emits_nothing() {
        for size in [0, 1, 7, 65_536] {
            assert_eq!(run_split(b"", size), b"");
        }
    }

    #[test]
    fn pattern_matrix_is_split_invariant_and_redacts_secrets() {
        struct Case {
            name: &'static str,
            input: Vec<u8>,
            expected: Vec<u8>,
            forbidden: Vec<Vec<u8>>,
        }

        let long_sig = vec![b'a'; 2048];
        let mut long_jwt = vec![b'x'; 100];
        long_jwt.extend_from_slice(b" hdr=eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiIxMjM0NTYifQ.");
        long_jwt.extend_from_slice(&long_sig);
        long_jwt.extend_from_slice(b". next\n");
        let mut long_jwt_expected = vec![b'x'; 100];
        long_jwt_expected.extend_from_slice(b" hdr=[REDACTED]. next\n");

        let mut non_jwt_long = b"eyJ".to_vec();
        non_jwt_long.extend_from_slice(&[b'z'; 150]);

        let mut eyj_over_cap = b"eyJ".to_vec();
        eyj_over_cap.extend_from_slice(&vec![b'a'; 2100]);
        eyj_over_cap.push(b'\n');

        let mut jwt_over_cap_pem = b"eyJ".to_vec();
        jwt_over_cap_pem.extend_from_slice(&vec![b'a'; 2100]);
        jwt_over_cap_pem.extend_from_slice(
            b"-----BEGIN PRIVATE KEY-----\nMIIlongjwtpem\n-----END PRIVATE KEY-----\n",
        );

        let mut jwt_dot_at_2048 = b"eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiIxMjM0NTYifQ.".to_vec();
        jwt_dot_at_2048.extend_from_slice(&vec![b'a'; 2003]);
        jwt_dot_at_2048.extend_from_slice(b". next\n");

        let mut jwt_hyphen_at_2048 = b"eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiIxMjM0NTYifQ.".to_vec();
        jwt_hyphen_at_2048.extend_from_slice(&vec![b'a'; 2003]);
        jwt_hyphen_at_2048.push(b'-');
        jwt_hyphen_at_2048.extend_from_slice(&[b'b'; 200]);
        jwt_hyphen_at_2048.push(b'\n');

        let mut eyj_pem_at_2048 = b"eyJ".to_vec();
        eyj_pem_at_2048.extend_from_slice(&vec![b'a'; 2040]);
        eyj_pem_at_2048.extend_from_slice(
            b"-----BEGIN PRIVATE KEY-----\nMIIcap2048pem\n-----END PRIVATE KEY-----tailtok2048. next\n",
        );

        let mut jwt_over_cap_pem_tail = b"eyJ".to_vec();
        jwt_over_cap_pem_tail.extend_from_slice(&vec![b'a'; 2100]);
        jwt_over_cap_pem_tail.extend_from_slice(
            b"-----BEGIN PRIVATE KEY-----MIIj1-----END PRIVATE KEY-----tailtok. next\n",
        );

        let ws_2050 = vec![b' '; 2050];
        let mut cap_kv_ws = b"API_KEY:".to_vec();
        cap_kv_ws.extend_from_slice(&ws_2050);
        cap_kv_ws.extend_from_slice(b"cap_ws_secret\n");
        let mut cap_kv_ws_expected = b"API_KEY:".to_vec();
        cap_kv_ws_expected.extend_from_slice(&ws_2050);
        cap_kv_ws_expected.extend_from_slice(b"[REDACTED]\n");

        let mut cap_bearer_ws = b"Bearer".to_vec();
        cap_bearer_ws.extend_from_slice(&ws_2050);
        cap_bearer_ws.extend_from_slice(b"cap_bearer_secret\n");
        let mut cap_bearer_ws_expected = b"Bearer".to_vec();
        cap_bearer_ws_expected.extend_from_slice(&ws_2050);
        cap_bearer_ws_expected.extend_from_slice(b"[REDACTED]\n");

        let ident_2050 = vec![b'a'; 2050];
        let mut cap_ident = ident_2050.clone();
        cap_ident.extend_from_slice(b"_TOKEN=cap_ident_secret\n");
        let mut cap_ident_expected = ident_2050;
        cap_ident_expected.extend_from_slice(b"_TOKEN=[REDACTED]\n");

        let pad_quote = vec![b'p'; 2038];
        let mut cap_quote = pad_quote.clone();
        cap_quote.extend_from_slice(b" API_KEY=\"quote_edge_secret\"\n");
        let mut cap_quote_expected = pad_quote;
        cap_quote_expected.extend_from_slice(b" API_KEY=\"[REDACTED]\"\n");

        let cases = [
            Case {
                name: "api_key_unquoted_and_eof",
                input: b"API_KEY=sk_live_abc123456".to_vec(),
                expected: b"API_KEY=[REDACTED]".to_vec(),
                forbidden: vec![b"sk_live_abc123456".to_vec()],
            },
            Case {
                name: "prefixed_secret_token_password_delimiters",
                input: b"DB_SECRET: s3cr3t_val;\nAUTH_TOKEN=\"tok_999\"\nUSER_PASSWORD='pw\\'123', ok\n".to_vec(),
                expected: b"DB_SECRET: [REDACTED];\nAUTH_TOKEN=\"[REDACTED]\"\nUSER_PASSWORD='[REDACTED]', ok\n".to_vec(),
                forbidden: vec![b"s3cr3t_val".to_vec(), b"tok_999".to_vec(), b"pw\\'123".to_vec()],
            },
            Case {
                name: "underscore_and_digit_prefixed_keys",
                input: b"_API_KEY=under_secret\n1PASSWORD_TOKEN=digit_secret\n".to_vec(),
                expected: b"_API_KEY=[REDACTED]\n1PASSWORD_TOKEN=[REDACTED]\n".to_vec(),
                forbidden: vec![b"under_secret".to_vec(), b"digit_secret".to_vec()],
            },
            Case {
                name: "json_and_escaped_json_quoted_service_key",
                input: br#"{"openai_api_key": "sk-json-secret-value", "status": "ok"} {\"api_key\": \"sk-esc-secret\", \"ok\": true}"#.to_vec(),
                expected: br#"{"openai_api_key": "[REDACTED]", "status": "ok"} {\"api_key\": \"[REDACTED]\", \"ok\": true}"#.to_vec(),
                forbidden: vec![b"sk-json-secret-value".to_vec(), b"sk-esc-secret".to_vec()],
            },
            Case {
                name: "transcript_escaped_json_nested_quote_and_backslash",
                input: br#"{\"api_key\": \"abc\\\"def_esc_mid\", \"ok\": true} {\"api_key\": \"abc_esc_bs\\\\\", \"ok\": true}"#.to_vec(),
                expected: br#"{\"api_key\": \"[REDACTED]\", \"ok\": true} {\"api_key\": \"[REDACTED]\", \"ok\": true}"#.to_vec(),
                forbidden: vec![b"def_esc_mid".to_vec(), b"abc_esc_bs".to_vec()],
            },
            Case {
                name: "bearer_header_assignment_and_standalone",
                input: b"Authorization: Bearer abc.def_123\nX-Auth-Token: Bearer tok_hdr_77\nBearer xyz987\n".to_vec(),
                expected: b"Authorization: Bearer [REDACTED]\nX-Auth-Token: Bearer [REDACTED]\nBearer [REDACTED]\n".to_vec(),
                forbidden: vec![b"abc.def_123".to_vec(), b"tok_hdr_77".to_vec(), b"xyz987".to_vec()],
            },
            Case {
                name: "jwt_three_segments_trailing_dot_and_two_segment",
                input: b"hdr=eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiIxMjM0NTYifQ.sig_value_99. next\ntwo=eyJabc.def\n".to_vec(),
                expected: b"hdr=[REDACTED]. next\ntwo=eyJabc.def\n".to_vec(),
                forbidden: vec![b"eyJhbGciOiJIUzI1NiJ9".to_vec(), b"sig_value_99".to_vec()],
            },
            Case {
                name: "non_jwt_eyj_exceeds_64_bytes_kills_overlap_mutation",
                input: non_jwt_long.clone(),
                expected: non_jwt_long,
                forbidden: vec![],
            },
            Case {
                name: "eyj_over_cap_kills_unbounded_append_mutation",
                input: eyj_over_cap,
                expected: b"[REDACTED]\n".to_vec(),
                forbidden: vec![vec![b'a'; 32]],
            },
            Case {
                name: "jwt_over_cap_followed_by_pem",
                input: jwt_over_cap_pem,
                expected: b"[REDACTED]\n".to_vec(),
                forbidden: vec![vec![b'a'; 32], b"MIIlongjwtpem".to_vec()],
            },
            Case {
                name: "jwt_dot_at_byte_2048_kills_dot_drop_mutation",
                input: jwt_dot_at_2048,
                expected: b"[REDACTED]. next\n".to_vec(),
                forbidden: vec![vec![b'a'; 32]],
            },
            Case {
                name: "jwt_hyphen_at_2048_and_pem_cut_across_2048",
                input: jwt_hyphen_at_2048,
                expected: b"[REDACTED]\n".to_vec(),
                forbidden: vec![vec![b'a'; 32], vec![b'b'; 32]],
            },
            Case {
                name: "eyj_pem_cut_across_byte_2048_with_trailing_token",
                input: eyj_pem_at_2048,
                expected: b"[REDACTED]. next\n".to_vec(),
                forbidden: vec![vec![b'a'; 32], b"MIIcap2048pem".to_vec(), b"tailtok2048".to_vec()],
            },
            Case {
                name: "jwt_over_cap_oneline_pem_with_trailing_token_and_dot",
                input: jwt_over_cap_pem_tail,
                expected: b"[REDACTED]. next\n".to_vec(),
                forbidden: vec![vec![b'a'; 32], b"MIIj1".to_vec(), b"tailtok".to_vec()],
            },
            Case {
                name: "pem_in_secret_resumes_until_terminator",
                input: b"{\"db_secret\":\"key: -----BEGIN PRIVATE KEY-----\\nMIItrailq\\n-----END PRIVATE KEY-----\\npassphrase: hunter2\"}\n{\\\"db_secret\\\":\\\"key: -----BEGIN PRIVATE KEY-----\\\\nMIItraileq\\\\n-----END PRIVATE KEY-----\\\\npassphrase: hunter3\\\"}\nPRIVATE_KEY=\"-----BEGIN PRIVATE KEY-----\\nMIIqstart\\n-----END PRIVATE KEY-----\\ntrailing_q\"\n{\\\"private_key\\\":\\\"-----BEGIN PRIVATE KEY-----\\\\nMIIeqstart\\\\n-----END PRIVATE KEY-----\\\\ntrailing_eq\\\"}\nDB_PASSWORD=ab-----BEGIN PRIVATE KEY-----MIIu1-----END PRIVATE KEY-----hunter4\nRAW_KEY=-----BEGIN PRIVATE KEY-----MIIu2-----END PRIVATE KEY-----hunter5\n".to_vec(),
                expected: b"{\"db_secret\":\"[REDACTED]\"}\n{\\\"db_secret\\\":\\\"[REDACTED]\\\"}\nPRIVATE_KEY=\"[REDACTED_PEM]\"\n{\\\"private_key\\\":\\\"[REDACTED_PEM]\\\"}\nDB_PASSWORD=[REDACTED]\nRAW_KEY=[REDACTED_PEM]\n".to_vec(),
                forbidden: vec![b"MIItrailq".to_vec(), b"hunter2".to_vec(), b"MIItraileq".to_vec(), b"hunter3".to_vec(), b"MIIqstart".to_vec(), b"trailing_q".to_vec(), b"MIIeqstart".to_vec(), b"trailing_eq".to_vec(), b"MIIu1".to_vec(), b"hunter4".to_vec(), b"MIIu2".to_vec(), b"hunter5".to_vec()],
            },
            Case {
                name: "escaped_quoted_prefixed_pem_with_raw_newlines",
                input: b"{\\\"private_key\\\":\\\"pem: -----BEGIN PRIVATE KEY-----\nMIIescraw\n-----END PRIVATE KEY-----\\\"}\n".to_vec(),
                expected: b"{\\\"private_key\\\":\\\"[REDACTED]\\\"}\n".to_vec(),
                forbidden: vec![b"MIIescraw".to_vec()],
            },
            Case {
                name: "bearer_no_ws_in_kv_redacts_full_value",
                input: b"PASSWORD=Bearerhunter2\n".to_vec(),
                expected: b"PASSWORD=[REDACTED]\n".to_vec(),
                forbidden: vec![b"Bearer".to_vec(), b"hunter2".to_vec()],
            },
            Case {
                name: "spaced_unquoted_kv_and_exact_bearer_and_multiline_quoted",
                input: b"DB_TOKEN= synthetic-spaced-token\nAPP_PASSWORD=\"first\nsecond\"\nAPI_KEY=Bearer\nAPI_KEY=Bearer,next=1\nAPI_KEY=Bearer \nAPI_KEY=Bearer valid-auth-tok\n".to_vec(),
                expected: b"DB_TOKEN= [REDACTED]\nAPP_PASSWORD=\"[REDACTED]\"\nAPI_KEY=[REDACTED]\nAPI_KEY=[REDACTED],next=1\nAPI_KEY=[REDACTED] \nAPI_KEY=Bearer [REDACTED]\n".to_vec(),
                forbidden: vec![
                    b"synthetic-spaced-token".to_vec(),
                    b"first".to_vec(),
                    b"second".to_vec(),
                    b"API_KEY=Bearer\n".to_vec(),
                    b"API_KEY=Bearer,".to_vec(),
                    b"API_KEY=Bearer \n".to_vec(),
                    b"valid-auth-tok".to_vec(),
                ],
            },
            Case {
                name: "exact_bearer_at_eof_and_unclosed_multiline_quoted",
                input: b"APP_PASSWORD=\"line1\nline2\nAPI_KEY=Bearer".to_vec(),
                expected: b"APP_PASSWORD=\"[REDACTED]".to_vec(),
                forbidden: vec![b"line1".to_vec(), b"line2".to_vec(), b"Bearer".to_vec()],
            },
            Case {
                name: "exact_bearer_at_eof",
                input: b"API_KEY=Bearer".to_vec(),
                expected: b"API_KEY=[REDACTED]".to_vec(),
                forbidden: vec![b"Bearer".to_vec()],
            },
            Case {
                name: "hyphen_prefixed_flags_diff_and_jwt",
                input: b"--api-key=flag_key_1 --password=flag_pw_2 -API_KEY=diff_key_3 -Ddb_password=jvm_pw_4 -Bearer flag_br_5 x-eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiIxMjM0NTYifQ.sig_hyp_6\n".to_vec(),
                expected: b"--api-key=[REDACTED] --password=[REDACTED] -API_KEY=[REDACTED] -Ddb_password=[REDACTED] -Bearer [REDACTED] x-[REDACTED]\n".to_vec(),
                forbidden: vec![b"flag_key_1".to_vec(), b"flag_pw_2".to_vec(), b"diff_key_3".to_vec(), b"jvm_pw_4".to_vec(), b"flag_br_5".to_vec(), b"sig_hyp_6".to_vec()],
            },
            Case {
                name: "escaped_newline_before_bare_secret_key",
                input: br#"log\nTOKEN=esc_tok_val\nlog\rAPI_KEY=esc_key_val\nlog\tSECRET=esc_sec_val"#.to_vec(),
                expected: br#"log\nTOKEN=[REDACTED]"#.to_vec(),
                forbidden: vec![b"esc_tok_val".to_vec(), b"esc_key_val".to_vec(), b"esc_sec_val".to_vec()],
            },
            Case {
                name: "double_escaped_newline_and_raw_password_escape",
                input: br#"x\\nTOKEN=dbl_esc_tok x\\neyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiIxMjM0NTYifQ.sig_dbl DB_PASSWORD=P4ss\nLEAKW0rd"#.to_vec(),
                expected: br#"x\\nTOKEN=[REDACTED] x\\n[REDACTED] DB_PASSWORD=[REDACTED]"#.to_vec(),
                forbidden: vec![b"dbl_esc_tok".to_vec(), b"sig_dbl".to_vec(), b"P4ss".to_vec(), b"LEAKW0rd".to_vec()],
            },
            Case {
                name: "pem_inside_or_after_secret_values",
                input: b"signing_key=pem:-----BEGIN PRIVATE KEY-----\nMIIval1\n-----END PRIVATE KEY-----\nPRIVATE_KEY=\"pem: -----BEGIN PRIVATE KEY-----\nMIIval2\n-----END PRIVATE KEY-----\"\nPRIVATE_KEY=\"\\n-----BEGIN PRIVATE KEY-----\nMIIval3\n-----END PRIVATE KEY-----\"\nBearer -----BEGIN PRIVATE KEY-----\nMIIval4\n-----END PRIVATE KEY-----\nTOKEN=Bearer -----BEGIN PRIVATE KEY-----\nMIIval5\n-----END PRIVATE KEY-----\neyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiIxMjM0NTYifQ.sig_val6-----BEGIN PRIVATE KEY-----\nMIIval6\n-----END PRIVATE KEY-----\n".to_vec(),
                expected: b"signing_key=[REDACTED]\nPRIVATE_KEY=\"[REDACTED]\"\nPRIVATE_KEY=\"[REDACTED]\"\nBearer [REDACTED_PEM]\nTOKEN=Bearer [REDACTED_PEM]\n[REDACTED][REDACTED_PEM]\n".to_vec(),
                forbidden: vec![b"MIIval1".to_vec(), b"MIIval2".to_vec(), b"MIIval3".to_vec(), b"MIIval4".to_vec(), b"MIIval5".to_vec(), b"MIIval6".to_vec(), b"sig_val6".to_vec()],
            },
            Case {
                name: "pem_after_ident_json_escape_and_escaped_quote",
                input: b"{\"pem\":\"-----END CERTIFICATE-----\\n-----BEGIN PRIVATE KEY-----\\nMIIjsonpem1\\n-----END PRIVATE KEY-----\\n\"}\nkey-----BEGIN PRIVATE KEY-----\nMIIkeypem1\n-----END PRIVATE KEY-----\n{\\\"private_key\\\":\\\"-----BEGIN PRIVATE KEY-----\\nMIIescpem1\\n-----END PRIVATE KEY-----\\\"}\n".to_vec(),
                expected: b"{\"pem\":\"-----END CERTIFICATE-----\\n[REDACTED_PEM]\\n\"}\nkey[REDACTED_PEM]\n{\\\"private_key\\\":\\\"[REDACTED_PEM]\\\"}\n".to_vec(),
                forbidden: vec![b"MIIjsonpem1".to_vec(), b"MIIkeypem1".to_vec(), b"MIIescpem1".to_vec()],
            },
            Case {
                name: "jwt_over_2kib_preserves_trailing_dot_across_splits",
                input: long_jwt,
                expected: long_jwt_expected,
                forbidden: vec![b"eyJhbGciOiJIUzI1NiJ9".to_vec(), vec![b'a'; 32]],
            },
            Case {
                name: "cap_adjacent_kv_whitespace",
                input: cap_kv_ws,
                expected: cap_kv_ws_expected,
                forbidden: vec![b"cap_ws_secret".to_vec()],
            },
            Case {
                name: "cap_adjacent_bearer_whitespace",
                input: cap_bearer_ws,
                expected: cap_bearer_ws_expected,
                forbidden: vec![b"cap_bearer_secret".to_vec()],
            },
            Case {
                name: "cap_adjacent_long_identifier_prefix",
                input: cap_ident,
                expected: cap_ident_expected,
                forbidden: vec![b"cap_ident_secret".to_vec()],
            },
            Case {
                name: "cap_adjacent_opening_quote_on_slice_end",
                input: cap_quote,
                expected: cap_quote_expected,
                forbidden: vec![b"quote_edge_secret".to_vec()],
            },
            Case {
                name: "pem_env_var_quoted_leading_ws_and_unquoted",
                input: b"PRIVATE_KEY=\"  \t-----BEGIN RSA PRIVATE KEY-----\nMIIenvsecret1\n-----END RSA PRIVATE KEY-----\"\nRAW_KEY=-----BEGIN PRIVATE KEY-----\nMIIunquoted\n-----END PRIVATE KEY-----\n".to_vec(),
                expected: b"PRIVATE_KEY=\"[REDACTED_PEM]\"\nRAW_KEY=[REDACTED_PEM]\n".to_vec(),
                forbidden: vec![b"MIIenvsecret1".to_vec(), b"MIIunquoted".to_vec()],
            },
            Case {
                name: "pem_all_six_labels_closed",
                input: b"-----BEGIN RSA PRIVATE KEY-----\ns1\n-----END RSA PRIVATE KEY-----\n-----BEGIN EC PRIVATE KEY-----\ns2\n-----END EC PRIVATE KEY-----\n-----BEGIN OPENSSH PRIVATE KEY-----\ns3\n-----END OPENSSH PRIVATE KEY-----\n-----BEGIN DSA PRIVATE KEY-----\ns4\n-----END DSA PRIVATE KEY-----\n-----BEGIN ENCRYPTED PRIVATE KEY-----\ns5\n-----END ENCRYPTED PRIVATE KEY-----\n-----BEGIN PRIVATE KEY-----\ns6\n-----END PRIVATE KEY-----\n".to_vec(),
                expected: b"[REDACTED_PEM]\n[REDACTED_PEM]\n[REDACTED_PEM]\n[REDACTED_PEM]\n[REDACTED_PEM]\n[REDACTED_PEM]\n".to_vec(),
                forbidden: vec![b"s1".to_vec(), b"s2".to_vec(), b"s3".to_vec(), b"s4".to_vec(), b"s5".to_vec(), b"s6".to_vec()],
            },
            Case {
                name: "pem_unclosed_fail_closed",
                input: b"head\n-----BEGIN PRIVATE KEY-----\nraw_key_body_1\nraw_key_body_2\n".to_vec(),
                expected: b"head\n[REDACTED_PEM]".to_vec(),
                forbidden: vec![b"raw_key_body_1".to_vec(), b"raw_key_body_2".to_vec()],
            },
            Case {
                name: "eof_flush_non_empty_tail",
                input: b"trailing_ident_at_eof".to_vec(),
                expected: b"trailing_ident_at_eof".to_vec(),
                forbidden: vec![],
            },
            Case {
                name: "benign_and_empty_values_preserved",
                input: b"API_KEY=\"\" PASSWORD: '' username=alice host=localhost monkey=1 TOKEN=\n".to_vec(),
                expected: b"API_KEY=\"\" PASSWORD: '' username=alice host=localhost monkey=1 TOKEN=\n".to_vec(),
                forbidden: vec![],
            },
            Case {
                name: "non_utf8_binary_with_secret",
                input: b"\xff\xfe\x00API_KEY=bin_secret\x00\xff".to_vec(),
                expected: b"\xff\xfe\x00API_KEY=[REDACTED]\x00\xff".to_vec(),
                forbidden: vec![b"bin_secret".to_vec()],
            },
        ];

        for case in &cases {
            for split in [0usize, 1, 7, 2047, 2048, 2049, 65_536] {
                let got = run_split(&case.input, split);
                assert_eq!(
                    got,
                    case.expected,
                    "case={} split={split} got={:?}",
                    case.name,
                    String::from_utf8_lossy(&got)
                );
                for needle in &case.forbidden {
                    assert!(
                        find_subslice(&got, needle).is_none(),
                        "case={} split={split} leaked {:?}",
                        case.name,
                        String::from_utf8_lossy(needle)
                    );
                }
            }
        }
    }

    #[test]
    fn large_pem_spanning_multiple_64k_chunks_stays_bounded() {
        let mut input = Vec::new();
        input.extend_from_slice(b"start\n-----BEGIN PRIVATE KEY-----\n");
        for _ in 0..2000 {
            input.extend_from_slice(b"MIIEvQIBADANBgkqhkiG9w0BAQEFAASCBKcwggSjAgEAAoIBAQ\n");
        }
        input.extend_from_slice(b"-----END PRIVATE KEY-----\nend\n");

        let single = run_split(&input, 0);
        let chunked = run_split(&input, 65_536);
        assert_eq!(single, b"start\n[REDACTED_PEM]\nend\n");
        assert_eq!(chunked, single);
    }
}
