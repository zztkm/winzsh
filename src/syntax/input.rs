use super::{Lexeme, Operator, Program, SyntaxResult, identifier, lexemes, parse};

pub enum Item {
    Pending,
    Program(Program),
    Function(String, Program),
}

struct Function {
    name: String,
    body: SyntaxResult<Program>,
    nested: usize,
}

#[derive(Default)]
pub struct Reader(Option<Function>);

impl Reader {
    pub fn pending(&self) -> bool {
        self.0.is_some()
    }

    pub fn cancel(&mut self) {
        self.0 = None;
    }

    pub fn push(&mut self, mut line: &str) -> SyntaxResult<Item> {
        if self.0.is_none() {
            let Some((name, body)) = header(line) else {
                return parse(line).map(Item::Program);
            };
            self.0 = Some(Function {
                name: name.into(),
                body: Ok(Vec::new()),
                nested: 0,
            });
            line = body;
        }
        let function = self.0.as_mut().unwrap();
        if let Some((_, body)) = header(line) {
            function.body = Err("nested function definitions are not supported");
            function.nested += 1;
            line = body;
        }
        let (code, closing) = body_line(line);
        if let Ok(body) = &mut function.body {
            match parse(code) {
                Ok(mut program) => body.append(&mut program),
                Err(e) => function.body = Err(e),
            }
        }
        if let Some(result) = closing {
            if function.nested != 0 {
                function.nested -= 1;
                return Ok(Item::Pending);
            }
            let function = self.0.take().unwrap();
            result?;
            return Ok(Item::Function(function.name, function.body?));
        }
        Ok(Item::Pending)
    }
}

pub fn starts_function(line: &str) -> bool {
    header(line).is_some()
}

fn header(line: &str) -> Option<(&str, &str)> {
    let (name, rest) = line.trim_start().split_once("()")?;
    let body = rest.trim_start().strip_prefix('{')?;
    (identifier(name) && (body.is_empty() || body.starts_with(|ch: char| ch.is_whitespace())))
        .then_some((name, body))
}

fn body_line(line: &str) -> (&str, Option<SyntaxResult<()>>) {
    let mut command_start = true;
    for (kind, range) in lexemes(line) {
        if command_start && kind == Lexeme::Word && &line[range.clone()] == "}" {
            let tail = line[range.end..].trim_start();
            let result = if tail.is_empty() || tail.starts_with('#') {
                Ok(())
            } else {
                Err("expected end of line after function definition")
            };
            return (&line[..range.start], Some(result));
        }
        command_start = kind == Lexeme::Operator(Operator::Next);
    }
    (line, None)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn braces_in_words_substitutions_and_comments_do_not_close_a_definition() {
        let mut reader = Reader::default();
        assert!(matches!(reader.push("pick() { # }"), Ok(Item::Pending)));
        assert!(matches!(
            reader.push(r#"echo } "$(echo '}')""#),
            Ok(Item::Pending)
        ));
        assert!(
            matches!(reader.push("} # done"), Ok(Item::Function(name, body)) if name == "pick" && body.len() == 1)
        );
        assert!(!reader.pending());
    }

    #[test]
    fn rejected_nested_definitions_do_not_expose_the_outer_body_as_commands() {
        let mut reader = Reader::default();
        for line in ["outer() {", "nested() {", "}", "echo not-run"] {
            assert!(matches!(reader.push(line), Ok(Item::Pending)));
        }
        assert!(reader.push("}").is_err());
        assert!(!reader.pending());
    }

    #[test]
    fn definitions_keep_parse_errors_until_the_closing_brace() {
        let mut reader = Reader::default();
        assert!(matches!(reader.push("pick() { echo >"), Ok(Item::Pending)));
        assert!(reader.push("}").is_err());
        assert!(!reader.pending());
    }
}
