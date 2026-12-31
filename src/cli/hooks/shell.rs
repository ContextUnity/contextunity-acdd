//! Quote-aware shell tokenizer for PreToolUse hooks: command segments, redirects, option operands (pure, no I/O).

/// Intercepted command class.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum ShellAction {
    Search,
    Read,
    Tree,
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

/// One tokenized shell segment: whether it consumes the previous command's stdout (`|`), its command words,
/// and its `<` input-redirect files.
pub(super) struct ShellSegment {
    pub piped: bool,
    pub words: Vec<String>,
    pub inputs: Vec<String>,
}

#[derive(Default)]
struct Lexer {
    out: Vec<ShellSegment>,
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
            self.out.push(ShellSegment {
                piped: self.piped,
                words,
                inputs,
            });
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
pub(super) fn segments(command: &str) -> Vec<ShellSegment> {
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
        "awk" | "gawk" | "mawk" => "-F -v -f --field-separator --assign --file",
        "head" | "tail" => "-n -c --lines --bytes",
        "sed" => "-e -f --expression --file",
        "cut" => "-b -c -d -f --bytes --characters --delimiter --fields",
        "nl" => "-b -d -f -h -i -l -n -s -v -w",
        "fd" => "-e -E -t -d -x -X -c -S --extension --exclude --type --max-depth --base-directory --search-path",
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

fn is_env_assignment(word: &str) -> bool {
    word.contains('=') && !word.starts_with(['-', '='])
}

/// Strips leading `NAME=value` assignments and trivial `env`/`command`/`exec` prefixes, returning the command
/// basename and remaining arguments.
pub(super) fn split_command(words: &[String]) -> Option<(&str, &[String])> {
    let mut idx = 0;
    loop {
        while idx < words.len() && is_env_assignment(&words[idx]) {
            idx += 1;
        }
        let word = words.get(idx)?;
        let program = word.rsplit('/').next()?;
        idx += 1;
        if matches!(program, "env" | "command" | "exec") {
            while idx < words.len() && words[idx].starts_with('-') {
                idx += 1;
            }
            continue;
        }
        return Some((program, &words[idx..]));
    }
}

/// `words` minus leading `NAME=value` assignments, split into the program basename, its operands, and the
/// explicit pattern/script supplied through an option (`-e`, `-f`).
fn parse(words: &[String]) -> Option<(&str, Vec<&str>, Option<&str>)> {
    let (program, args) = split_command(words)?;
    let mut rest = args.iter();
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

fn update_cd(current_dir: &mut Option<String>, target: Option<&str>) {
    let Some(dir) = target else {
        *current_dir = None;
        return;
    };
    if dir == "-" {
        *current_dir = None;
        return;
    }
    if dir.starts_with('/') {
        *current_dir = Some(dir.to_owned());
        return;
    }
    *current_dir = Some(match current_dir.as_deref() {
        Some(base) if !base.is_empty() => format!("{}/{dir}", base.trim_end_matches('/')),
        _ => dir.to_owned(),
    });
}

fn qualify_with_cd(paths: Vec<String>, current_dir: Option<&str>) -> Vec<String> {
    let Some(dir) = current_dir.filter(|d| !d.is_empty()) else {
        return paths;
    };
    let prefix = dir.trim_end_matches('/');
    paths
        .into_iter()
        .map(|p| {
            if p.starts_with('/') {
                p
            } else if p == "." {
                prefix.to_owned()
            } else {
                format!("{prefix}/{p}")
            }
        })
        .collect()
}

fn find_paths(words: &[String]) -> Vec<String> {
    let mut paths = Vec::new();
    for word in words.iter().skip(1) {
        if word.starts_with('-') || word == "!" || word == "(" || word == ")" {
            break;
        }
        paths.push(word.clone());
    }
    if paths.is_empty() {
        paths.push(".".to_owned());
    }
    paths
}

fn classify_segment(
    piped: bool,
    words: &[String],
    inputs: Vec<String>,
    wrapper: bool,
    current_dir: &mut Option<String>,
) -> Option<ShellTarget> {
    let (program, mut operands, explicit) = parse(words)?;
    if !piped && program == "cd" {
        update_cd(current_dir, operands.first().copied());
        return None;
    }
    let (action, pattern) = match program {
        "acdd" if wrapper => {
            let line: Vec<String> = words.iter().map(|w| quote(w)).collect();
            return Some(ShellTarget {
                action: ShellAction::Acdd(line.join(" ")),
                pattern: None,
                paths: Vec::new(),
            });
        }
        "rg" | "grep" | "sed" | "awk" | "gawk" | "mawk" => {
            let pattern =
                explicit.or_else(|| (!operands.is_empty()).then(|| operands.remove(0)))?;
            let action = match program {
                "sed" | "awk" | "gawk" | "mawk" => ShellAction::Read,
                _ => ShellAction::Search,
            };
            let pat = (program != "sed").then(|| pattern.to_owned());
            (action, pat)
        }
        "cat" | "head" | "tail" | "nl" | "wc" | "cut" => (ShellAction::Read, None),
        "find" => {
            return Some(ShellTarget {
                action: ShellAction::Tree,
                pattern: None,
                paths: qualify_with_cd(find_paths(words), current_dir.as_deref()),
            });
        }
        "fd" => {
            if !operands.is_empty() {
                operands.remove(0);
            }
            (ShellAction::Tree, None)
        }
        _ => return None,
    };
    let mut paths = if operands.is_empty() {
        inputs
    } else {
        operands.iter().map(|p| (*p).to_owned()).collect()
    };
    if paths.is_empty() {
        if action == ShellAction::Read || piped {
            return None;
        }
        paths.push(".".to_owned());
    }
    Some(ShellTarget {
        action,
        pattern,
        paths: qualify_with_cd(paths, current_dir.as_deref()),
    })
}

/// Every command of `command` that reads, searches, or walks files (`git grep` and unknown programs never match;
/// `acdd` matches only for `wrapper` tools). Tracks `cd <dir>` across chained segments.
pub(super) fn targets(command: &str, wrapper: bool) -> Vec<ShellTarget> {
    let mut current_dir: Option<String> = None;
    segments(command)
        .into_iter()
        .filter_map(|seg| {
            classify_segment(seg.piped, &seg.words, seg.inputs, wrapper, &mut current_dir)
        })
        .collect()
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
            (
                "awk '/foo/ {print}' src/a.rs",
                vec![t(ShellAction::Read, Some("/foo/ {print}"), &["src/a.rs"])],
            ),
            ("cargo test | awk '{print $1}'", vec![]),
            ("nl -ba src/a.rs", vec![read(&["src/a.rs"])]),
            (
                "find src -name '*.rs'",
                vec![t(ShellAction::Tree, None, &["src"])],
            ),
            ("fd main src", vec![t(ShellAction::Tree, None, &["src"])]),
            (
                "cd .worktrees/wt1 && rg foo src/",
                vec![search("foo", &[".worktrees/wt1/src/"])],
            ),
            (
                "cd .worktrees/wt1 && find . -name '*.rs'",
                vec![t(ShellAction::Tree, None, &[".worktrees/wt1"])],
            ),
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
