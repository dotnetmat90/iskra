//! Formula text to tokens.

use crate::model::ErrKind;

#[derive(Clone, Debug, PartialEq)]
pub enum Tok {
    Num(f64),
    Str(String),
    /// A name, a cell reference ($A$1), a column ($A), a function name, TRUE: told apart by the
    /// parser from what follows.
    Word(String),
    /// 'A sheet name'
    Quoted(String),
    Err(ErrKind),
    /// + - * / ^ & = <> < > <= >=
    Op(&'static str),
    Pct,
    LParen,
    RParen,
    LBrace,
    RBrace,
    /// , or ; between arguments (and ; between array rows is told apart by the parser).
    Comma,
    Semi,
    Colon,
    Bang,
}

const ERRORS: [&str; 8] = ["#DIV/0!", "#N/A", "#REF!", "#VALUE!", "#NAME?", "#NUM!", "#NULL!", "#CIRC!"];

pub fn lex(s: &str) -> Result<Vec<Tok>, String> {
    let c: Vec<char> = s.chars().collect();
    let mut out = vec![];
    let mut i = 0;
    while i < c.len() {
        let ch = c[i];
        match ch {
            ' ' | '\t' | '\n' | '\r' | '\u{a0}' => i += 1,
            '"' => {
                let mut t = String::new();
                i += 1;
                loop {
                    match c.get(i) {
                        None => return Err("a string is not closed".into()),
                        Some('"') if c.get(i + 1) == Some(&'"') => {
                            t.push('"');
                            i += 2;
                        }
                        Some('"') => {
                            i += 1;
                            break;
                        }
                        Some(x) => {
                            t.push(*x);
                            i += 1;
                        }
                    }
                }
                out.push(Tok::Str(t));
            }
            '\'' => {
                let mut t = String::new();
                i += 1;
                loop {
                    match c.get(i) {
                        None => return Err("a sheet name is not closed".into()),
                        Some('\'') if c.get(i + 1) == Some(&'\'') => {
                            t.push('\'');
                            i += 2;
                        }
                        Some('\'') => {
                            i += 1;
                            break;
                        }
                        Some(x) => {
                            t.push(*x);
                            i += 1;
                        }
                    }
                }
                out.push(Tok::Quoted(t));
            }
            '#' => {
                let rest: String = c[i..].iter().take(8).collect::<String>().to_uppercase();
                let e = ERRORS.iter().find(|e| rest.starts_with(*e)).ok_or("unknown error value")?;
                out.push(Tok::Err(ErrKind::parse(e).unwrap()));
                i += e.chars().count();
            }
            '0'..='9' | '.' if ch != '.' || c.get(i + 1).is_some_and(|d| d.is_ascii_digit()) => {
                let st = i;
                while i < c.len() && c[i].is_ascii_digit() {
                    i += 1;
                }
                if c.get(i) == Some(&'.') {
                    i += 1;
                    while i < c.len() && c[i].is_ascii_digit() {
                        i += 1;
                    }
                }
                if matches!(c.get(i), Some('e' | 'E')) {
                    let mut j = i + 1;
                    if matches!(c.get(j), Some('+' | '-')) {
                        j += 1;
                    }
                    if c.get(j).is_some_and(|d| d.is_ascii_digit()) {
                        while j < c.len() && c[j].is_ascii_digit() {
                            j += 1;
                        }
                        i = j;
                    }
                }
                let t: String = c[st..i].iter().collect();
                out.push(Tok::Num(t.parse().map_err(|_| format!("bad number {t}"))?));
            }
            '+' => {
                out.push(Tok::Op("+"));
                i += 1;
            }
            '-' => {
                out.push(Tok::Op("-"));
                i += 1;
            }
            '*' => {
                out.push(Tok::Op("*"));
                i += 1;
            }
            '/' => {
                out.push(Tok::Op("/"));
                i += 1;
            }
            '^' => {
                out.push(Tok::Op("^"));
                i += 1;
            }
            '&' => {
                out.push(Tok::Op("&"));
                i += 1;
            }
            '=' => {
                out.push(Tok::Op("="));
                i += 1;
            }
            '<' => match c.get(i + 1) {
                Some('>') => {
                    out.push(Tok::Op("<>"));
                    i += 2;
                }
                Some('=') => {
                    out.push(Tok::Op("<="));
                    i += 2;
                }
                _ => {
                    out.push(Tok::Op("<"));
                    i += 1;
                }
            },
            '>' => match c.get(i + 1) {
                Some('=') => {
                    out.push(Tok::Op(">="));
                    i += 2;
                }
                _ => {
                    out.push(Tok::Op(">"));
                    i += 1;
                }
            },
            '%' => {
                out.push(Tok::Pct);
                i += 1;
            }
            '(' => {
                out.push(Tok::LParen);
                i += 1;
            }
            ')' => {
                out.push(Tok::RParen);
                i += 1;
            }
            '{' => {
                out.push(Tok::LBrace);
                i += 1;
            }
            '}' => {
                out.push(Tok::RBrace);
                i += 1;
            }
            ',' => {
                out.push(Tok::Comma);
                i += 1;
            }
            ';' => {
                out.push(Tok::Semi);
                i += 1;
            }
            ':' => {
                out.push(Tok::Colon);
                i += 1;
            }
            '!' => {
                out.push(Tok::Bang);
                i += 1;
            }
            c0 if c0.is_alphabetic() || matches!(c0, '_' | '$' | '\\') => {
                let st = i;
                while i < c.len() && (c[i].is_alphanumeric() || matches!(c[i], '_' | '.' | '$' | '\\')) {
                    i += 1;
                }
                out.push(Tok::Word(c[st..i].iter().collect()));
            }
            other => return Err(format!("unexpected {other:?}")),
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tokens() {
        assert_eq!(lex("1.5E+3*A1").unwrap(), vec![Tok::Num(1500.0), Tok::Op("*"), Tok::Word("A1".into())]);
        assert_eq!(lex("\"a\"\"b\"&'My Sheet'!$B$2").unwrap(), vec![Tok::Str("a\"b".into()), Tok::Op("&"), Tok::Quoted("My Sheet".into()), Tok::Bang, Tok::Word("$B$2".into())]);
        assert_eq!(lex("IF(A1<>#N/A,.5,#DIV/0!)").unwrap().len(), 10);
        assert_eq!(lex("STDEV.S(A1:A3)%").unwrap()[0], Tok::Word("STDEV.S".into()));
        assert!(lex("\"open").is_err());
        assert!(lex("1 ? 2").is_err());
    }
}
