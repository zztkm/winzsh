use std::{ops::Range, path::Path};

pub mod input;

#[derive(Clone, Debug, PartialEq, Eq)]
enum Part {
    Literal(String),
    Variable(String),
    Home(Option<char>),
    Substitution(Program),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Word(Vec<Part>);

impl Word {
    // Completion must not execute commands while inspecting a word.
    pub fn expand(&self, home: &str, get: impl FnMut(&str) -> String) -> Option<String> {
        self.expand_with(home, get, |_| Err(())).ok()
    }

    pub fn expand_with<E>(
        &self,
        home: &str,
        mut get: impl FnMut(&str) -> String,
        mut substitute: impl FnMut(&Program) -> Result<String, E>,
    ) -> Result<String, E> {
        let mut value = String::new();
        for part in &self.0 {
            match part {
                Part::Literal(s) => value.push_str(s),
                Part::Variable(s) => value.push_str(&get(s)),
                Part::Home(separator) => {
                    value.push_str(if home.is_empty() { "~" } else { home });
                    if let Some(ch) = separator.filter(|_| !home.ends_with(['\\', '/'])) {
                        value.push(ch);
                    }
                }
                Part::Substitution(program) => value.push_str(&substitute(program)?),
            }
        }
        Ok(value)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Redirect {
    Input,
    Output { append: bool },
    Error { append: bool },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Operator {
    Redirect(Redirect),
    Pipe,
    And,
    Or,
    Next,
    Ampersand, // Incomplete && while editing; rejected when executing.
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Lexeme {
    Word,
    Operator(Operator),
    Comment,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Token {
    Word(Word),
    Operator(Operator),
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Command {
    pub words: Vec<Word>,
    pub redirects: Vec<(Redirect, Word)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Condition {
    Always,
    Success,
    Failure,
}

pub type Pipeline = Vec<Command>;
pub type Program = Vec<(Condition, Pipeline)>;
pub type SyntaxResult<T> = Result<T, &'static str>;

fn literal(parts: &mut Vec<Part>, ch: char) {
    if let Some(Part::Literal(s)) = parts.last_mut() {
        s.push(ch);
    } else {
        parts.push(Part::Literal(ch.to_string()));
    }
}

fn name_start(ch: char) -> bool {
    ch.is_ascii_alphabetic() || ch == '_'
}

fn name_char(ch: char) -> bool {
    name_start(ch) || ch.is_ascii_digit()
}

pub(crate) fn identifier(name: &str) -> bool {
    name.starts_with(name_start) && name.chars().all(name_char)
}

fn variable(parts: &mut Vec<Part>, chars: &mut std::str::Chars<'_>) -> SyntaxResult<()> {
    let rest = chars.as_str();
    if let Some(braced) = rest.strip_prefix('{') {
        let (name, tail) = braced
            .split_once('}')
            .filter(|(name, _)| identifier(name))
            .ok_or("invalid ${NAME} expansion")?;
        parts.push(Part::Variable(name.into()));
        *chars = tail.chars();
    } else if rest.starts_with(name_start) {
        let end = rest.find(|ch| !name_char(ch)).unwrap_or(rest.len());
        parts.push(Part::Variable(rest[..end].into()));
        *chars = rest[end..].chars();
    } else {
        literal(parts, '$');
    }
    Ok(())
}

pub(crate) fn word_boundary(ch: char) -> bool {
    ch.is_whitespace() || matches!(ch, ';' | '|' | '&' | '<' | '>')
}

// Call only at a token boundary: the 2 in "word2>" belongs to the word.
pub(crate) fn leading_operator(input: &str) -> Option<(Operator, usize)> {
    Some(match input.as_bytes() {
        [b'2', b'>', rest @ ..] => {
            let append = rest.starts_with(b">");
            (
                Operator::Redirect(Redirect::Error { append }),
                2 + usize::from(append),
            )
        }
        [b'>', rest @ ..] => {
            let append = rest.starts_with(b">");
            (
                Operator::Redirect(Redirect::Output { append }),
                1 + usize::from(append),
            )
        }
        [b'<', ..] => (Operator::Redirect(Redirect::Input), 1),
        [b'|', b'|', ..] => (Operator::Or, 2),
        [b'|', ..] => (Operator::Pipe, 1),
        [b'&', b'&', ..] => (Operator::And, 2),
        [b'&', ..] => (Operator::Ampersand, 1),
        [b';', ..] => (Operator::Next, 1),
        _ => return None,
    })
}

fn quote_delimiter(quote: &mut Option<char>, ch: char) -> bool {
    if *quote == Some(ch) {
        *quote = None;
    } else if quote.is_none() && matches!(ch, '\'' | '"') {
        *quote = Some(ch);
    } else {
        return false;
    }
    true
}

const SUBSTITUTION_LIMIT: usize = 32;

// Parentheses are ordinary word characters except for $( and the closing )
// of its command list. An inner word has its own quote context.
fn word_end(input: &str, depth: usize) -> SyntaxResult<usize> {
    let mut chars = input.chars();
    let mut quote = None;
    while let Some(ch) = chars.next() {
        let rest = chars.as_str();
        if quote.is_none() && (word_boundary(ch) || (depth > 0 && ch == ')')) {
            return Ok(input.len() - rest.len() - ch.len_utf8());
        }
        if !quote_delimiter(&mut quote, ch)
            && quote != Some('\'')
            && ch == '$'
            && let Some(body) = rest.strip_prefix('(')
        {
            chars = body[substitution_end(body, depth + 1)? + 1..].chars();
        }
    }
    Ok(input.len())
}

fn substitution_end(body: &str, depth: usize) -> SyntaxResult<usize> {
    if depth > SUBSTITUTION_LIMIT {
        return Err("command substitution nesting limit exceeded");
    }
    let mut rest = body;
    loop {
        rest = rest.trim_start();
        if rest.starts_with(')') {
            return Ok(body.len() - rest.len());
        }
        if rest.is_empty() || rest.starts_with('#') {
            return Err("unclosed command substitution");
        }
        let len = match leading_operator(rest) {
            Some((_, len)) => len,
            None => word_end(rest, depth)?,
        };
        rest = &rest[len..];
    }
}

/// Scan byte ranges without requiring a complete command or a closing quote.
pub(crate) fn lexemes(line: &str) -> impl Iterator<Item = (Lexeme, Range<usize>)> + '_ {
    let mut rest = line;
    std::iter::from_fn(move || {
        rest = rest.trim_start();
        if rest.is_empty() {
            return None;
        }
        let start = line.len() - rest.len();
        let (kind, len) = if rest.starts_with('#') {
            (Lexeme::Comment, rest.len())
        } else if let Some((op, len)) = leading_operator(rest) {
            (Lexeme::Operator(op), len)
        } else {
            (Lexeme::Word, word_end(rest, 0).unwrap_or(rest.len()))
        };
        rest = &rest[len..];
        Some((kind, start..start + len))
    })
}

fn decode_word(raw: &str) -> SyntaxResult<(Word, Option<char>)> {
    let mut chars = raw.chars();
    let mut parts = Vec::new();
    if raw
        .strip_prefix('~')
        .is_some_and(|tail| tail.is_empty() || tail.starts_with(['\\', '/']))
    {
        chars.next();
        parts.push(Part::Home(chars.next()));
    }
    let mut quote = None;
    while let Some(ch) = chars.next() {
        if quote_delimiter(&mut quote, ch) {
            continue;
        }
        if ch == '$' && quote != Some('\'') {
            if let Some(body) = chars.as_str().strip_prefix('(') {
                let end = substitution_end(body, 1)?;
                let program = parse(&body[..end])?;
                if program.is_empty() {
                    return Err("expected a command inside $(...)");
                }
                parts.push(Part::Substitution(program));
                chars = body[end + 1..].chars();
            } else {
                variable(&mut parts, &mut chars)?;
            }
        } else {
            literal(&mut parts, ch);
        }
    }
    Ok((Word(parts), quote))
}

/// Decode the slice up to the caret and report the quote (if any) still open there.
pub(crate) fn decode_word_prefix(raw: &str) -> SyntaxResult<(Word, Option<char>)> {
    decode_word(raw)
}

fn lex(line: &str) -> SyntaxResult<Vec<Token>> {
    let mut tokens = Vec::new();
    for (kind, span) in lexemes(line) {
        match kind {
            Lexeme::Comment => break,
            Lexeme::Operator(Operator::Ampersand) => {
                return Err("expected && (background jobs are not supported)");
            }
            Lexeme::Operator(op) => tokens.push(Token::Operator(op)),
            Lexeme::Word => {
                let (word, quote) = decode_word(&line[span])?;
                if quote.is_some() {
                    return Err("unclosed quote");
                }
                tokens.push(Token::Word(word));
            }
        }
    }
    Ok(tokens)
}

pub fn alias_words(value: &str) -> SyntaxResult<Vec<Word>> {
    let words = lex(value)?
        .into_iter()
        .map(|t| match t {
            Token::Word(word) => Ok(word),
            _ => Err("an alias may only contain a command and its arguments"),
        })
        .collect::<SyntaxResult<Vec<_>>>()?;
    if words.is_empty() {
        return Err("an alias may not be empty");
    }
    Ok(words)
}

pub fn parse(line: &str) -> SyntaxResult<Program> {
    let mut tokens = lex(line)?.into_iter().peekable();
    let mut program = Vec::new();
    let mut condition = Condition::Always;
    while tokens.peek().is_some() {
        let mut pipeline = Vec::new();
        loop {
            let mut command = Command::default();
            loop {
                match tokens.peek() {
                    Some(Token::Word(_)) => {
                        if let Some(Token::Word(word)) = tokens.next() {
                            command.words.push(word);
                        }
                    }
                    Some(Token::Operator(Operator::Redirect(_))) => {
                        if let Some(Token::Operator(Operator::Redirect(op))) = tokens.next() {
                            let Some(Token::Word(path)) = tokens.next() else {
                                return Err("expected a path after redirection");
                            };
                            command.redirects.push((op, path));
                        }
                    }
                    _ => break,
                }
            }
            if command.words.is_empty() {
                return Err("expected a command");
            }
            pipeline.push(command);
            if tokens
                .next_if_eq(&Token::Operator(Operator::Pipe))
                .is_none()
            {
                break;
            }
        }
        program.push((condition, pipeline));
        condition = match tokens.next() {
            Some(Token::Operator(Operator::Next)) => Condition::Always,
            Some(Token::Operator(Operator::And)) if tokens.peek().is_some() => Condition::Success,
            Some(Token::Operator(Operator::Or)) if tokens.peek().is_some() => Condition::Failure,
            Some(Token::Operator(Operator::And | Operator::Or)) => {
                return Err("expected a command after && or ||");
            }
            None => break,
            _ => unreachable!(),
        };
    }
    Ok(program)
}

pub fn explicit_path(name: &str) -> bool {
    name.contains(['\\', '/', ':']) || Path::new(name).has_root()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spans_distinguish_operators_from_digits_and_quotes_in_words() {
        use Lexeme::{Comment, Word};
        let line = r#"echo x2>"出 力" 2>>'err|log' && echo '#' # 2>"#;
        let actual: Vec<_> = lexemes(line)
            .map(|(kind, span)| (kind, &line[span]))
            .collect();
        assert_eq!(
            actual,
            [
                (Word, "echo"),
                (Word, "x2"),
                (
                    Lexeme::Operator(Operator::Redirect(Redirect::Output { append: false })),
                    ">"
                ),
                (Word, r#""出 力""#),
                (
                    Lexeme::Operator(Operator::Redirect(Redirect::Error { append: true })),
                    "2>>"
                ),
                (Word, "'err|log'"),
                (Lexeme::Operator(Operator::And), "&&"),
                (Word, "echo"),
                (Word, "'#'"),
                (Comment, "# 2>"),
            ]
        );
    }

    #[test]
    fn windows_paths_and_quoting() {
        let p = parse(r#"cd "C:\Program Files\日本語\" '\\server\share' "" a" b"c"#).unwrap();
        let args: Vec<_> = p[0].1[0]
            .words
            .iter()
            .map(|w| w.expand("", |_| unreachable!()).unwrap())
            .collect();
        assert_eq!(
            args,
            [
                "cd",
                "C:\\Program Files\\日本語\\",
                r"\\server\share",
                "",
                "a bc"
            ]
        );
    }

    #[test]
    fn variables_are_not_split_or_reparsed() {
        let p = parse(r#"tool $NAME "${NAME}" '$NAME' $MISSING # comment"#).unwrap();
        let args: Vec<_> = p[0].1[0]
            .words
            .iter()
            .map(|w| {
                w.expand("", |k| {
                    if k == "NAME" {
                        "foo | bar".into()
                    } else {
                        String::new()
                    }
                })
                .unwrap()
            })
            .collect();
        assert_eq!(args, ["tool", "foo | bar", "foo | bar", "$NAME", ""]);
    }

    #[test]
    fn tilde_expands_only_at_an_unquoted_word_start() {
        let words =
            alias_words(r#"~ ~\dir ~/dir ~\"a b" "~" '~/dir' ~other a~ ""~ $TILDE"#).unwrap();
        let home = r"C:\My Home";
        let args: Vec<_> = words
            .iter()
            .map(|w| w.expand(home, |_| "~".into()).unwrap())
            .collect();
        assert_eq!(
            args,
            [
                home,
                r"C:\My Home\dir",
                "C:\\My Home/dir",
                r"C:\My Home\a b",
                "~",
                "~/dir",
                "~other",
                "a~",
                "~",
                "~"
            ]
        );
        assert_eq!(words[1].expand("", |_| unreachable!()).unwrap(), r"~\dir");
        assert_eq!(
            words[1].expand(r"C:\", |_| unreachable!()).unwrap(),
            r"C:\dir"
        );
    }

    #[test]
    fn rejects_malformed_braced_variable_names_but_keeps_literal_dollars() {
        for bad in ["${0}", "${A-B}", "${A B}", "${é}", "${A", "${A'}", "${}"] {
            assert!(parse(&format!("echo {bad}")).is_err(), "{bad}");
        }
        let words = alias_words(r#"$_A0 ${A0} $ $1 '${0}'"#).unwrap();
        let args: Vec<_> = words
            .iter()
            .map(|w| w.expand("", str::to_owned).unwrap())
            .collect();
        assert_eq!(args, ["_A0", "A0", "$", "$1", "${0}"]);
    }

    proptest::proptest! {
        #[test]
        fn generated_program_preserves_structure_and_expands_only_words(
            clauses in proptest::collection::vec(
                (0u8..3, proptest::collection::vec(
                    (proptest::arbitrary::any::<bool>(), proptest::arbitrary::any::<bool>()),
                    1..5,
                )),
                1..8,
            ),
            value in proptest::collection::vec(proptest::arbitrary::any::<char>(), 0..64),
        ) {
            let value: String = value.into_iter().collect();
            let mut line = String::new();
            for (i, (condition, stages)) in clauses.iter().enumerate() {
                if i != 0 {
                    line.push_str([";", "&&", "||"][usize::from(*condition)]);
                }
                for (j, (stdout_append, stderr_append)) in stages.iter().copied().enumerate() {
                    if j != 0 {
                        line.push('|');
                    }
                    line.push_str(if stderr_append { "2>>" } else { "2>" });
                    line.push_str(r#"'error | log' tool "before${A0}after" '' <'in file'"#);
                    line.push_str(if stdout_append { ">>" } else { ">" });
                    line.push_str(r#""out file""#);
                }
            }
            line.push_str(" # ignored && '");
            let program = parse(&line).unwrap();
            proptest::prop_assert_eq!(program.len(), clauses.len());
            for (i, ((actual, pipeline), (condition, stages))) in program.iter().zip(clauses).enumerate() {
                let actual = match actual {
                    Condition::Always => 0,
                    Condition::Success => 1,
                    Condition::Failure => 2,
                };
                proptest::prop_assert_eq!(actual, if i == 0 { 0 } else { condition });
                proptest::prop_assert_eq!(pipeline.len(), stages.len());
                for (command, (stdout_append, stderr_append)) in pipeline.iter().zip(stages) {
                    let expand = |word: &Word| word.expand("", |name| {
                        assert_eq!(name, "A0");
                        value.clone()
                    }).unwrap();
                    proptest::prop_assert_eq!(
                        command.words.iter().map(expand).collect::<Vec<_>>(),
                        [String::from("tool"), format!("before{value}after"), String::new()],
                    );
                    proptest::prop_assert_eq!(
                        command.redirects.iter().map(|(op, path)| (*op, expand(path))).collect::<Vec<_>>(),
                        [
                            (Redirect::Error { append: stderr_append }, "error | log".into()),
                            (Redirect::Input, "in file".into()),
                            (Redirect::Output { append: stdout_append }, "out file".into()),
                        ],
                    );
                }
            }
        }
    }

    #[test]
    fn rejects_empty_unclosed_and_excessively_nested_substitutions() {
        for bad in [
            "echo $()",
            "echo $(echo",
            "echo $(echo # )",
            "echo $(echo |)",
        ] {
            assert!(parse(bad).is_err(), "{bad}");
        }
        let nested = SUBSTITUTION_LIMIT + 1;
        let input = format!("{}echo end{}", "echo $(".repeat(nested), ")".repeat(nested));
        assert_eq!(
            parse(&input),
            Err("command substitution nesting limit exceeded")
        );
    }

    #[test]
    fn syntax_and_errors() {
        let p = parse("a<x|b>>y 2>e && c || d; e;").unwrap();
        assert_eq!(p.len(), 4);
        assert_eq!(p[0].1.len(), 2);
        assert!(matches!(p[1].0, Condition::Success));
        assert!(matches!(p[2].0, Condition::Failure));
        assert!(matches!(p[3].0, Condition::Always));
        for bad in [
            "a|", "a&&", "a||", "a&b", "a >", "a '", "a ${}", "|a", ">out",
        ] {
            assert!(parse(bad).is_err(), "{bad}");
        }
    }
}
