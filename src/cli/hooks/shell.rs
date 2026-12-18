//! Quote-aware shell tokenizer for PreToolUse hooks: command segments, redirects, option operands (pure, no I/O).

/// Intercepted command class.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum ShellAction {
    Search,
    Read,
    /// A direct `acdd` invocation (its rendered command) wrapped in a shell wrapper tool.
    Acdd(String),
}

/// One intercepted command of a shell line; `paths` are the workspace operands (`.` searches the cwd).
#[derive(Debug, PartialEq, Eq)]
pub(super) struct ShellTarget {
    pub action: ShellAction,
    pub pattern: Option<String>,
    pub paths: Vec<String>,
}

/// Role of the word being lexed.
#[derive(Default)]
enum Pending {
    #[default]
    Word,
    /// Output redirect destination, fd, heredoc delimiter, or here-string: dropped.
    Drop,
    /// Input redirect (`<`) source: the command's stdin file.
    Input,
}

/// One command: whether it consumes the previous command's stdout (`|`), its words, and its `<` input files.
type Segment = (bool, Vec<String>, Vec<String>);

#[derive(Default)]
struct Lexer {
    out: Vec<Segment>,
    words: Vec<String>,
    inputs: Vec<String>,
    word: String,
    /// The current word holds a quote, so it is kept even when empty.
    quoted: bool,
    pending: Pending,
    piped: bool,
}

impl Lexer {
    fn end_word(&mut self) {
        let word = std::mem::take(&mut self.word);
        if word.is_empty() && !std::mem::take(&mut self.quoted) {
            return;
        }
        self.quoted = false;
        match std::mem::take(&mut self.pending) {
            Pending::Word => self.words.push(word),
            Pending::Input => self.inputs.push(word),
            Pending::Drop => {}
        }
    }

    fn end_segment(&mut self, pipe: bool) {
        self.end_word();
        self.pending = Pending::Word;
        let inputs = std::mem::take(&mut self.inputs);
        if !self.words.is_empty() {
            let words = std::mem::take(&mut self.words);
            self.out.push((self.piped, words, inputs));
        }
        self.piped = pipe;
    }

    /// Redirect operator (`>`, `>>`, `2>`, `&>`, `>&2`, `<`, `<<`, `<<<`, `<&`); an adjacent unquoted fd is not a
    /// word, and `<` feeds stdin only for fd 0.
    fn redirect(&mut self, pending: Pending) {
        let mut pending = pending;
        if !self.quoted && !self.word.is_empty() && self.word.bytes().all(|b| b.is_ascii_digit()) {
            if self.word.bytes().any(|b| b != b'0') && matches!(pending, Pending::Input) {
                pending = Pending::Drop;
            }
            self.word.clear();
        }
        self.end_word();
        self.pending = pending;
    }
}

/// Splits `command` into segments, honoring quotes, escapes, redirects, and `| |& ; & && || newline` operators.
fn segments(command: &str) -> Vec<Segment> {
    let (mut lex, mut quote) = (Lexer::default(), None);
    let mut chars = command.chars().peekable();
    while let Some(c) = chars.next() {
        match (quote, c) {
            (Some(q), c) if c == q => quote = None,
            (None, '\'' | '"') => {
                quote = Some(c);
                lex.quoted = true;
            }
            (Some('"') | None, '\\') => {
                lex.quoted = true;
                lex.word.extend(chars.next());
            }
            (None, c) if c.is_whitespace() && c != '\n' => lex.end_word(),
            (None, ';' | '\n') => lex.end_segment(false),
            (None, '|') => {
                let pipe = chars.next_if_eq(&'|').is_none();
                if pipe {
                    chars.next_if_eq(&'&');
                }
                lex.end_segment(pipe);
            }
            (None, '&') if chars.peek() == Some(&'>') => {}
            (None, '&') => {
                chars.next_if_eq(&'&');
                lex.end_segment(false);
            }
            (None, '>') => {
                lex.redirect(Pending::Drop);
                chars.next_if_eq(&'>').or_else(|| chars.next_if_eq(&'|'));
                chars.next_if_eq(&'&');
            }
            (None, '<') => {
                let not_file = chars.next_if_eq(&'<').or_else(|| chars.next_if_eq(&'&'));
                chars.next_if_eq(&'<');
                lex.redirect(match not_file {
                    Some(_) => Pending::Drop,
                    None => Pending::Input,
                });
            }
            (_, c) => lex.word.push(c),
        }
    }
    lex.end_segment(false);
    lex.out
}

/// Space-separated option flags of `program` that consume the next word.
fn value_flags(program: &str) -> &'static str {
    match program {
        "rg" => "-e -f -g -t -T -A -B -C -m -j -d -M -r -E --regexp --file --glob --iglob --type --type-not --type-add --max-count --max-depth --max-filesize --threads --replace --sort --sortr --engine --colors --encoding --pre --pre-glob --ignore-file --context-separator --path-separator --max-columns",
        "grep" => "-e -f -m -A -B -C -d -D --regexp --file --max-count --include --exclude --exclude-dir --exclude-from --label --directories --devices --context",
        "head" | "tail" => "-n -c --lines --bytes",
        "sed" => "-e -f --expression --file",
        _ => "",
    }
}

/// Value flags whose value is the search pattern or script.
const PATTERN_FLAGS: &str = "-e -f --regexp --file --expression";

fn has_flag(flags: &str, flag: &str) -> bool {
    flags.split(' ').any(|f| f == flag)
}

/// Single-quotes `arg` for a POSIX shell unless it is made only of safe characters.
pub(super) fn quote(arg: &str) -> String {
    let safe = |c: char| c.is_alphanumeric() || "_./:=@%+,-".contains(c);
    if !arg.is_empty() && arg.chars().all(safe) {
        arg.to_owned()
    } else {
        format!("'{}'", arg.replace('\'', "'\\''"))
    }
}

/// `words` minus leading `NAME=value` assignments, split into the program basename, its operands, and the
/// explicit pattern/script supplied through an option (`-e`, `-f`).
fn parse(words: &[String]) -> Option<(&str, Vec<&str>, Option<&str>)> {
    let is_assignment = |w: &String| w.contains('=') && !w.starts_with(['-', '=']);
    let mut rest = words.iter().skip_while(|w| is_assignment(w));
    let program = rest.next()?.rsplit('/').next()?;
    let takes_value = value_flags(program);
    let (mut operands, mut explicit, mut only_operands) = (Vec::new(), None, false);
    while let Some(word) = rest.next() {
        match word.as_str() {
            "--" if !only_operands => only_operands = true,
            flag if !only_operands && flag.starts_with('-') && flag.len() > 1 => {
                if has_flag(takes_value, flag) {
                    let value = rest.next().map(String::as_str);
                    if has_flag(PATTERN_FLAGS, flag) {
                        explicit = explicit.or(value);
                    }
                }
            }
            operand => operands.push(operand),
        }
    }
    Some((program, operands, explicit))
}

/// Every command of `command` that reads or searches files (`git grep` and unknown programs never match;
/// `acdd` matches only for `wrapper` tools).
pub(super) fn targets(command: &str, wrapper: bool) -> Vec<ShellTarget> {
    let mut found = Vec::new();
    for (piped, words, inputs) in segments(command) {
        let Some((program, mut operands, explicit)) = parse(&words) else {
            continue;
        };
        let (action, pattern) = match program {
            "acdd" if wrapper => {
                let line: Vec<String> = words.iter().map(|w| quote(w)).collect();
                found.push(ShellTarget {
                    action: ShellAction::Acdd(line.join(" ")),
                    pattern: None,
                    paths: Vec::new(),
                });
                continue;
            }
            "rg" | "grep" | "sed" => {
                let Some(pattern) =
                    explicit.or_else(|| (!operands.is_empty()).then(|| operands.remove(0)))
                else {
                    continue;
                };
                match program {
                    "sed" => (ShellAction::Read, None),
                    _ => (ShellAction::Search, Some(pattern.to_owned())),
                }
            }
            "cat" | "head" | "tail" => (ShellAction::Read, None),
            _ => continue,
        };
        // Without file operands a command consumes stdin: its `<` files, else a pipe (or, for reads, a terminal).
        let mut paths = if operands.is_empty() {
            inputs
        } else {
            operands.iter().map(|p| (*p).to_owned()).collect()
        };
        if paths.is_empty() {
            if action == ShellAction::Read || piped {
                continue;
            }
            paths.push(".".to_owned());
        }
        found.push(ShellTarget {
            action,
            pattern,
            paths,
        });
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn targets_matrix() {
        let t = |action, pattern: Option<&str>, paths: &[&str]| ShellTarget {
            action,
            pattern: pattern.map(str::to_owned),
            paths: paths.iter().map(|p| (*p).to_owned()).collect(),
        };
        let search = |pattern, paths: &[&str]| t(ShellAction::Search, Some(pattern), paths);
        let read = |paths: &[&str]| t(ShellAction::Read, None, paths);
        let rows = [
            ("git grep foo src", vec![]),
            ("rg foo src/ | head", vec![search("foo", &["src/"])]),
            (
                "rg 'a b|c' \"src dir\"",
                vec![search("a b|c", &["src dir"])],
            ),
            ("cargo test | rg foo", vec![]),
            ("FOO=1 cat src/a.rs", vec![read(&["src/a.rs"])]),
            ("sed -n 1p", vec![]),
            ("cat src/mod.rs > /tmp/out", vec![read(&["src/mod.rs"])]),
            ("cat a 2>&1 >> /tmp/o &> /tmp/p", vec![read(&["a"])]),
            ("cat < src/a.rs", vec![read(&["src/a.rs"])]),
            ("grep < in.txt pat src", vec![search("pat", &["src"])]),
            ("rg foo 0< src/a.rs", vec![search("foo", &["src/a.rs"])]),
            ("rg foo 00< src/a.rs", vec![search("foo", &["src/a.rs"])]),
            ("grep \"123\"< /tmp/in src", vec![search("123", &["src"])]),
            ("grep \\123< /tmp/in src", vec![search("123", &["src"])]),
            ("cat 2< src/a.rs", vec![]),
            ("grep '' src", vec![search("", &["src"])]),
            ("cat <<EOF\nx\nEOF", vec![]),
            ("true && rg mod", vec![search("mod", &["."])]),
            ("true || rg mod", vec![search("mod", &["."])]),
            ("echo 1\nrg mod src", vec![search("mod", &["src"])]),
            ("true; cat a b", vec![read(&["a", "b"])]),
            ("rg -g '*.rs' foo src", vec![search("foo", &["src"])]),
            ("grep -e pat file", vec![search("pat", &["file"])]),
            ("head -n 5 a.rs", vec![read(&["a.rs"])]),
            ("cat -- -x", vec![read(&["-x"])]),
            ("acdd read src/a.rs", vec![]),
            ("echo 'é|ü' ; cat ü.rs", vec![read(&["ü.rs"])]),
        ];
        for (command, expected) in rows {
            assert_eq!(targets(command, false), expected, "{command}");
        }
        let acdd = ShellAction::Acdd("acdd search 'a b'".into());
        assert_eq!(targets("acdd search 'a b'", true), [t(acdd, None, &[])]);
        assert_eq!(quote("a b'c"), "'a b'\\''c'");
        assert_eq!(quote("src/a.rs"), "src/a.rs");
    }
}
