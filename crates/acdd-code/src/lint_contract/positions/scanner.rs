//! Safe YAML structure scanner: the node tree of a document's first YAML document with the 0-based
//! line each node starts on. It covers block and flow collections, plain, quoted, and block scalars,
//! anchors, aliases, tags, comments, and document markers; an unsupported or malformed document is `None`.

use super::node::{NodeKind, YamlNode};
use std::collections::BTreeMap;

pub(super) struct Scanner<'a> {
    src: &'a str,
    pos: usize,
    /// Byte offset of the start of each line (`\n`, `\r\n`, and a lone `\r` are one break).
    starts: Vec<usize>,
    /// Value of each scalar anchor in scope; an anchor redefined on a collection is cleared.
    anchors: BTreeMap<String, String>,
}

type Parsed = Option<YamlNode>;

fn blank(b: u8) -> bool {
    matches!(b, b' ' | b'\t' | b'\n' | b'\r')
}

fn flow_indicator(b: u8) -> bool {
    matches!(b, b',' | b'[' | b']' | b'{' | b'}')
}

fn width(n: usize) -> isize {
    isize::try_from(n).unwrap_or(isize::MAX)
}

impl<'a> Scanner<'a> {
    pub(super) fn parse(src: &'a str) -> Parsed {
        let bytes = src.as_bytes();
        let mut starts = vec![0];
        for (i, &b) in bytes.iter().enumerate() {
            let crlf = b == b'\r' && bytes.get(i + 1) == Some(&b'\n');
            if b == b'\n' || (b == b'\r' && !crlf) {
                starts.push(i + 1);
            }
        }
        let mut scanner = Self {
            src,
            pos: 0,
            starts,
            anchors: BTreeMap::new(),
        };
        scanner.skip_blank_lines();
        while scanner.peek() == Some(b'%') {
            scanner.skip_line();
            scanner.skip_blank_lines();
        }
        if scanner.marker(b"---") {
            scanner.pos += 3;
        }
        scanner.block_node(-1, true)
    }

    fn peek(&self) -> Option<u8> {
        self.src.as_bytes().get(self.pos).copied()
    }

    fn at(&self, offset: usize) -> Option<u8> {
        self.src.as_bytes().get(self.pos + offset).copied()
    }

    fn line_of(&self, pos: usize) -> usize {
        self.starts.partition_point(|&start| start <= pos) - 1
    }

    fn col(&self, pos: usize) -> isize {
        width(pos - self.starts[self.line_of(pos)])
    }

    fn null(&self) -> YamlNode {
        YamlNode {
            line: self.line_of(self.pos),
            kind: NodeKind::Null,
        }
    }

    /// Whether the cursor sits on a `---` / `...` document marker at column 0.
    fn marker(&self, kind: &[u8]) -> bool {
        self.col(self.pos) == 0
            && self.src.as_bytes()[self.pos..].starts_with(kind)
            && self.at(3).is_none_or(blank)
    }

    fn skip_inline(&mut self) {
        while matches!(self.peek(), Some(b' ' | b'\t')) {
            self.pos += 1;
        }
    }

    fn skip_line(&mut self) {
        while self.peek().is_some_and(|b| b != b'\n' && b != b'\r') {
            self.pos += 1;
        }
    }

    /// Consume one line break (`\r\n` counts once).
    fn skip_break(&mut self) {
        self.pos += if self.peek() == Some(b'\r') && self.at(1) == Some(b'\n') {
            2
        } else {
            1
        };
    }

    /// Skip whitespace, comments, and line breaks.
    fn skip_blank_lines(&mut self) {
        loop {
            self.skip_inline();
            match self.peek() {
                Some(b'#') => self.skip_line(),
                Some(b'\n' | b'\r') => self.skip_break(),
                _ => return,
            }
        }
    }

    /// Move to the next content token; `false` at the end of the input or of the first document.
    fn content(&mut self) -> bool {
        self.skip_blank_lines();
        self.peek().is_some() && !self.marker(b"---") && !self.marker(b"...")
    }

    fn at_line_end(&self) -> bool {
        self.peek()
            .is_none_or(|b| matches!(b, b'\n' | b'\r' | b'#'))
    }

    fn dash(&self) -> bool {
        self.peek() == Some(b'-') && self.at(1).is_none_or(blank)
    }

    /// Whether a `:` value indicator follows on this line, in block or (`flow`) flow context.
    fn colon(&mut self, flow: bool) -> bool {
        self.skip_inline();
        self.peek() == Some(b':')
            && self
                .at(1)
                .is_none_or(|b| blank(b) || (flow && flow_indicator(b)))
    }

    /// Consume an anchor name or alias name (the marker is already consumed).
    fn name(&mut self) -> String {
        let rest = &self.src[self.pos..];
        let len = rest
            .find(|c: char| !(c.is_alphanumeric() || c == '_' || c == '-'))
            .unwrap_or(rest.len());
        self.pos += len;
        rest[..len].to_owned()
    }

    /// Anchor and tag properties at the cursor: the anchor name and the line of the first property.
    fn props(&mut self) -> (Option<String>, Option<usize>) {
        let (mut anchor, mut line) = (None, None);
        while let Some(marker @ (b'&' | b'!')) = self.peek() {
            line.get_or_insert_with(|| self.line_of(self.pos));
            if marker == b'&' {
                self.pos += 1;
                anchor = Some(self.name());
            } else {
                while self.peek().is_some_and(|b| !blank(b)) {
                    self.pos += 1;
                }
            }
            self.skip_inline();
        }
        (anchor, line)
    }

    fn finish(&mut self, anchor: Option<String>, line: usize, kind: NodeKind) -> YamlNode {
        if let Some(name) = anchor {
            match &kind {
                NodeKind::Scalar(value) => self.anchors.insert(name, value.clone()),
                _ => self.anchors.remove(&name),
            };
        }
        YamlNode { line, kind }
    }

    fn alias(&mut self) -> NodeKind {
        self.pos += 1;
        let name = self.name();
        self.anchors
            .get(&name)
            .map_or(NodeKind::Alias, |v| NodeKind::Scalar(v.clone()))
    }

    /// Whether the next content token is nested under `parent` (a sequence may sit at `parent` itself
    /// when `seq_at_parent`).
    fn nested(&mut self, parent: isize, seq_at_parent: bool) -> bool {
        self.content()
            && (self.col(self.pos) > parent
                || (seq_at_parent && self.col(self.pos) == parent && self.dash()))
    }

    /// YamlNode of a block context nested under an indent of `parent`; a missing node is `Null`.
    fn block_node(&mut self, parent: isize, seq_at_parent: bool) -> Parsed {
        if !self.nested(parent, seq_at_parent) {
            return Some(self.null());
        }
        let origin = self.pos;
        let (anchor, prop_line) = self.props();
        // Properties alone on their line belong to the node on a following line, not to a key.
        let split = prop_line.is_some() && self.at_line_end();
        if split && !self.nested(parent, seq_at_parent) {
            return Some(self.finish(anchor, prop_line.unwrap_or_default(), NodeKind::Null));
        }
        let line = prop_line.unwrap_or_else(|| self.line_of(self.pos));
        let col = self.col(if split { self.pos } else { origin });
        let (kind, plain) = match self.peek()? {
            _ if self.dash() => (self.block_sequence()?, false),
            b'[' | b'{' => (self.flow_node()?.kind, false),
            b'|' | b'>' => (
                self.block_scalar(parent)
                    .map(|()| NodeKind::Scalar(String::new()))?,
                false,
            ),
            b'?' | b'@' | b'`' | b'%' => return None,
            b'*' => (self.alias(), false),
            b'"' | b'\'' => (NodeKind::Scalar(self.quoted()?), false),
            _ => (NodeKind::Scalar(self.plain(false)), true),
        };
        if matches!(kind, NodeKind::Scalar(_) | NodeKind::Alias) && self.colon(false) {
            let (key_anchor, map_anchor) = if split {
                (None, anchor)
            } else {
                (anchor, None)
            };
            let key = self.finish(key_anchor, line, kind);
            let pairs = self.block_mapping(key, col)?;
            return Some(self.finish(map_anchor, line, NodeKind::Mapping(pairs)));
        }
        let kind = match kind {
            NodeKind::Scalar(value) if plain => NodeKind::Scalar(self.plain_lines(value, parent)),
            kind => kind,
        };
        Some(self.finish(anchor, line, kind))
    }

    fn block_sequence(&mut self) -> Option<NodeKind> {
        let col = self.col(self.pos);
        let mut items = Vec::new();
        loop {
            self.pos += 1;
            items.push(self.block_node(col, false)?);
            if !(self.content() && self.col(self.pos) == col && self.dash()) {
                return Some(NodeKind::Sequence(items));
            }
        }
    }

    fn block_mapping(
        &mut self,
        mut key: YamlNode,
        col: isize,
    ) -> Option<Vec<(YamlNode, YamlNode)>> {
        let mut pairs = Vec::new();
        loop {
            self.pos += 1;
            pairs.push((key, self.block_node(col, true)?));
            if !(self.content() && self.col(self.pos) == col && !self.dash()) {
                return Some(pairs);
            }
            let (anchor, prop_line) = self.props();
            let line = prop_line.unwrap_or_else(|| self.line_of(self.pos));
            let kind = match self.peek()? {
                b'*' => self.alias(),
                b'"' | b'\'' => NodeKind::Scalar(self.quoted()?),
                _ => NodeKind::Scalar(self.plain(false)),
            };
            if !self.colon(false) {
                return None;
            }
            key = self.finish(anchor, line, kind);
        }
    }

    /// One line of a plain scalar: up to a comment, a `:` indicator, a line break, or (in flow) a delimiter.
    fn plain(&mut self, flow: bool) -> String {
        let bytes = self.src.as_bytes();
        let (start, mut end) = (self.pos, self.pos);
        for (i, &b) in bytes.iter().enumerate().skip(start) {
            let next = bytes.get(i + 1).copied();
            let stop = matches!(b, b'\n' | b'\r')
                || (b == b'#' && i > start && blank(bytes[i - 1]))
                || (b == b':' && next.is_none_or(|n| blank(n) || (flow && flow_indicator(n))))
                || (flow && flow_indicator(b));
            if stop {
                break;
            }
            if !matches!(b, b' ' | b'\t') {
                end = i + 1;
            }
        }
        self.pos = end;
        self.src[start..end].to_owned()
    }

    /// Continuation lines of a multi-line block plain scalar nested under `parent`.
    fn plain_lines(&mut self, mut value: String, parent: isize) -> String {
        loop {
            let (save, from) = (self.pos, self.line_of(self.pos));
            self.skip_inline();
            while matches!(self.peek(), Some(b'\n' | b'\r')) {
                self.skip_break();
                self.skip_inline();
            }
            let more = self.line_of(self.pos) > from
                && self.peek().is_some_and(|b| b != b'#')
                && self.col(self.pos) > parent
                && !self.marker(b"---")
                && !self.marker(b"...");
            if !more {
                self.pos = save;
                return value;
            }
            value.push(' ');
            value.push_str(&self.plain(false));
        }
    }

    /// Quoted scalar with escapes decoded and line breaks folded.
    fn quoted(&mut self) -> Option<String> {
        let quote = self.peek()?;
        self.pos += 1;
        let mut out = String::new();
        loop {
            let c = self.src[self.pos..].chars().next()?;
            self.pos += c.len_utf8();
            match c {
                '\'' if quote == b'\'' && self.peek() == Some(b'\'') => {
                    self.pos += 1;
                    out.push('\'');
                }
                '"' | '\'' if c as u32 == u32::from(quote) => return Some(out),
                '\\' if quote == b'"' => self.escape(&mut out)?,
                '\n' | '\r' => {
                    self.pos -= 1;
                    self.fold(&mut out);
                }
                _ => out.push(c),
            }
        }
    }

    /// Fold the line break at the cursor: blank lines become newlines, a single break one space.
    fn fold(&mut self, out: &mut String) {
        out.truncate(out.trim_end_matches([' ', '\t']).len());
        let mut breaks = 0;
        while matches!(self.peek(), Some(b'\n' | b'\r')) {
            self.skip_break();
            self.skip_inline();
            breaks += 1;
        }
        if breaks == 1 {
            out.push(' ');
        } else {
            out.extend(std::iter::repeat_n('\n', breaks - 1));
        }
    }

    fn escape(&mut self, out: &mut String) -> Option<()> {
        let c = self.src[self.pos..].chars().next()?;
        self.pos += c.len_utf8();
        let digits = match c {
            'x' => 2,
            'u' => 4,
            'U' => 8,
            _ => 0,
        };
        let decoded = match c {
            '0' => '\0',
            'a' => '\x07',
            'b' => '\x08',
            't' | '\t' => '\t',
            'n' => '\n',
            'v' => '\x0b',
            'f' => '\x0c',
            'r' => '\r',
            'e' => '\x1b',
            ' ' | '"' | '/' | '\\' => c,
            'N' => '\u{85}',
            '_' => '\u{a0}',
            'L' => '\u{2028}',
            'P' => '\u{2029}',
            'x' | 'u' | 'U' => {
                let hex = self.src.get(self.pos..self.pos + digits)?;
                self.pos += digits;
                char::from_u32(u32::from_str_radix(hex, 16).ok()?)?
            }
            '\n' | '\r' => {
                self.pos -= 1;
                self.skip_break();
                self.skip_inline();
                return Some(());
            }
            _ => return None,
        };
        out.push(decoded);
        Some(())
    }

    /// Block scalar (`|` or `>`) header and body nested under `parent`; the cursor ends after its last line.
    fn block_scalar(&mut self, parent: isize) -> Option<()> {
        self.pos += 1;
        let mut explicit = None;
        while let Some(b) = self.peek() {
            match b {
                b'+' | b'-' => {}
                b'1'..=b'9' => explicit = Some(isize::from(b - b'0')),
                _ => break,
            }
            self.pos += 1;
        }
        self.skip_inline();
        if self.peek() == Some(b'#') {
            self.skip_line();
        }
        if !self.at_line_end() {
            return None;
        }
        let mut indent = explicit.map(|n| parent.max(0) + n);
        loop {
            let end = self.pos;
            if self.peek().is_none() {
                return Some(());
            }
            self.skip_break();
            let spaces = self.src[self.pos..]
                .bytes()
                .take_while(|&b| b == b' ')
                .count();
            self.pos += spaces;
            if self.peek().is_none_or(|b| matches!(b, b'\n' | b'\r')) {
                continue;
            }
            let depth = width(spaces);
            if depth <= parent || depth < *indent.get_or_insert(depth) {
                self.pos = end;
                return Some(());
            }
            self.skip_line();
        }
    }

    /// Flow collection or scalar node, with properties and any leading whitespace and comments.
    fn flow_node(&mut self) -> Parsed {
        self.skip_blank_lines();
        let (anchor, prop_line) = self.props();
        self.skip_blank_lines();
        let line = prop_line.unwrap_or_else(|| self.line_of(self.pos));
        let kind = match self.peek()? {
            b'[' => {
                self.pos += 1;
                NodeKind::Sequence(self.flow_sequence()?)
            }
            b'{' => {
                self.pos += 1;
                NodeKind::Mapping(self.flow_mapping()?)
            }
            b'*' => self.alias(),
            b'"' | b'\'' => NodeKind::Scalar(self.quoted()?),
            b',' | b']' | b'}' => return None,
            _ => NodeKind::Scalar(self.flow_plain()),
        };
        Some(self.finish(anchor, line, kind))
    }

    /// Plain scalar of flow context; line breaks inside it fold into spaces.
    fn flow_plain(&mut self) -> String {
        let mut value = self.plain(true);
        loop {
            let save = self.pos;
            self.skip_blank_lines();
            let next = self.peek().filter(|&b| !flow_indicator(b) && b != b':');
            let piece = next
                .map(|_| self.plain(true))
                .filter(|piece| !piece.is_empty());
            match piece {
                Some(piece) if self.line_of(save) < self.line_of(self.pos) => {
                    value.push(' ');
                    value.push_str(&piece);
                }
                _ => {
                    self.pos = save;
                    return value;
                }
            }
        }
    }

    fn flow_value(&mut self) -> Parsed {
        self.skip_blank_lines();
        match self.peek()? {
            b',' | b']' | b'}' => Some(self.null()),
            _ => self.flow_node(),
        }
    }

    /// Entries of a flow collection up to its `close` delimiter: each node with its `:` value, if any.
    fn flow_entries(&mut self, close: u8) -> Option<Vec<(YamlNode, Option<YamlNode>)>> {
        let mut entries = Vec::new();
        loop {
            self.skip_blank_lines();
            match self.peek()? {
                b if b == close => {
                    self.pos += 1;
                    return Some(entries);
                }
                b',' => self.pos += 1,
                _ => {
                    let node = self.flow_node()?;
                    let value = if self.colon(true) {
                        self.pos += 1;
                        Some(self.flow_value()?)
                    } else {
                        None
                    };
                    entries.push((node, value));
                }
            }
        }
    }

    /// Items of a flow sequence; an item with a `:` value is a single-pair mapping.
    fn flow_sequence(&mut self) -> Option<Vec<YamlNode>> {
        let entries = self.flow_entries(b']')?;
        Some(
            entries
                .into_iter()
                .map(|(node, value)| match value {
                    None => node,
                    Some(value) => YamlNode {
                        line: node.line,
                        kind: NodeKind::Mapping(vec![(node, value)]),
                    },
                })
                .collect(),
        )
    }

    /// Pairs of a flow mapping; a key without a `:` value has a null value.
    fn flow_mapping(&mut self) -> Option<Vec<(YamlNode, YamlNode)>> {
        let entries = self.flow_entries(b'}')?;
        Some(
            entries
                .into_iter()
                .map(|(key, value)| {
                    let null = YamlNode {
                        line: key.line,
                        kind: NodeKind::Null,
                    };
                    (key, value.unwrap_or(null))
                })
                .collect(),
        )
    }
}
