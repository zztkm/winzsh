use std::path::Path;

#[derive(Clone, Debug, PartialEq, Eq)]
enum Part {
    Literal(String),
    Variable(String),
    Home(Option<char>),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Word(Vec<Part>);

impl Word {
    pub fn expand(&self, home: &str, mut get: impl FnMut(&str) -> String) -> String {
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
            }
        }
        value
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Redirect {
    Input,
    Output { append: bool },
    Error { append: bool },
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Token {
    Word(Word),
    Redirect(Redirect),
    Pipe,
    And,
    Or,
    Next,
}

#[derive(Clone, Debug, Default)]
pub struct Command {
    pub words: Vec<Word>,
    pub redirects: Vec<(Redirect, Word)>,
}

#[derive(Clone, Copy, Debug)]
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

fn variable(
    parts: &mut Vec<Part>,
    chars: &mut std::iter::Peekable<std::str::Chars<'_>>,
) -> SyntaxResult<()> {
    if chars.next_if_eq(&'{').is_some() {
        let mut name = String::new();
        loop {
            match chars.next() {
                Some('}') if !name.is_empty() => break,
                Some(ch) if name_char(ch) && (!name.is_empty() || name_start(ch)) => {
                    name.push(ch);
                }
                _ => return Err("invalid ${NAME} expansion"),
            }
        }
        parts.push(Part::Variable(name));
    } else if chars.peek().is_some_and(|&ch| name_start(ch)) {
        let mut name = String::new();
        while let Some(ch) = chars.next_if(|&ch| name_char(ch)) {
            name.push(ch);
        }
        parts.push(Part::Variable(name));
    } else {
        literal(parts, '$');
    }
    Ok(())
}

fn word_boundary(ch: char) -> bool {
    ch.is_whitespace() || matches!(ch, ';' | '|' | '&' | '<' | '>')
}

fn lex(line: &str) -> SyntaxResult<Vec<Token>> {
    let mut chars = line.chars().peekable();
    let mut tokens = Vec::new();
    while let Some(ch) = chars.next() {
        let token = match ch {
            '#' => break,
            ch if ch.is_whitespace() => continue,
            ';' => Token::Next,
            '|' if chars.next_if_eq(&'|').is_some() => Token::Or,
            '|' => Token::Pipe,
            '&' if chars.next_if_eq(&'&').is_some() => Token::And,
            '&' => return Err("expected && (background jobs are not supported)"),
            '<' => Token::Redirect(Redirect::Input),
            '>' => Token::Redirect(Redirect::Output {
                append: chars.next_if_eq(&'>').is_some(),
            }),
            '2' if chars.next_if_eq(&'>').is_some() => Token::Redirect(Redirect::Error {
                append: chars.next_if_eq(&'>').is_some(),
            }),
            _ => {
                let mut parts = Vec::new();
                let mut next = Some(ch);
                if ch == '~'
                    && chars
                        .peek()
                        .is_none_or(|&c| matches!(c, '\\' | '/') || word_boundary(c))
                {
                    parts.push(Part::Home(chars.next_if(|&c| matches!(c, '\\' | '/'))));
                    next = chars.next_if(|&c| !word_boundary(c));
                }
                let mut quote = None;
                while let Some(ch) = next {
                    match (quote, ch) {
                        (Some(q), ch) if q == ch => quote = None,
                        (None, '\'' | '"') => quote = Some(ch),
                        (None | Some('"'), '$') => variable(&mut parts, &mut chars)?,
                        _ => literal(&mut parts, ch),
                    }
                    if quote.is_none() && chars.peek().is_some_and(|&c| word_boundary(c)) {
                        break;
                    }
                    next = chars.next();
                }
                if quote.is_some() {
                    return Err("unclosed quote");
                }
                Token::Word(Word(parts))
            }
        };
        tokens.push(token);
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
                    Some(Token::Redirect(_)) => {
                        if let Some(Token::Redirect(op)) = tokens.next() {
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
            if tokens.next_if_eq(&Token::Pipe).is_none() {
                break;
            }
        }
        program.push((condition, pipeline));
        condition = match tokens.next() {
            Some(Token::Next) => Condition::Always,
            Some(Token::And) if tokens.peek().is_some() => Condition::Success,
            Some(Token::Or) if tokens.peek().is_some() => Condition::Failure,
            Some(Token::And | Token::Or) => return Err("expected a command after && or ||"),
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
    fn windows_paths_and_quoting() {
        let p = parse(r#"cd "C:\Program Files\日本語\" '\\server\share' "" a" b"c"#).unwrap();
        let args: Vec<_> = p[0].1[0]
            .words
            .iter()
            .map(|w| w.expand("", |_| unreachable!()))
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
            .map(|w| w.expand(home, |_| "~".into()))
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
        assert_eq!(words[1].expand("", |_| unreachable!()), r"~\dir");
        assert_eq!(words[1].expand(r"C:\", |_| unreachable!()), r"C:\dir");
    }

    #[test]
    fn rejects_malformed_braced_variable_names_but_keeps_literal_dollars() {
        for bad in ["${0}", "${A-B}", "${A B}", "${é}", "${A", "${A'}", "${}"] {
            assert!(parse(&format!("echo {bad}")).is_err(), "{bad}");
        }
        let words = alias_words(r#"$_A0 ${A0} $ $1 '${0}'"#).unwrap();
        let args: Vec<_> = words.iter().map(|w| w.expand("", str::to_owned)).collect();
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
                    });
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
