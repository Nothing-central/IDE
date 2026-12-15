//! Port of `lib/license.js`.
//!
//! `spdx-expression-parse` is not in the workspace. This is a syntax parser for
//! the SPDX expression grammar (`AND`, `OR`, `WITH`, parentheses, `+`,
//! `LicenseRef`/`DocumentRef`). FLAG: it does not check the expression against
//! the official SPDX license list, so an unknown but syntactically valid id is
//! accepted where JS would reject it.

#[derive(Debug, PartialEq, Eq)]
enum Token {
    Id(String),
    And,
    Or,
    With,
    Open,
    Close,
}

fn tokenize(input: &str) -> Option<Vec<Token>> {
    let mut tokens = Vec::new();
    let bytes = input.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        let c = bytes[i] as char;
        if c.is_ascii_whitespace() {
            i += 1;
            continue;
        }
        match c {
            '(' => {
                tokens.push(Token::Open);
                i += 1;
            }
            ')' => {
                tokens.push(Token::Close);
                i += 1;
            }
            _ => {
                let start = i;
                while i < bytes.len() {
                    let ch = bytes[i] as char;
                    if ch.is_ascii_whitespace() || ch == '(' || ch == ')' {
                        break;
                    }
                    i += 1;
                }
                let word = &input[start..i];
                tokens.push(match word {
                    "AND" => Token::And,
                    "OR" => Token::Or,
                    "WITH" => Token::With,
                    _ => {
                        if word.chars().all(|c| {
                            c.is_ascii_alphanumeric()
                                || matches!(c, '.' | '-' | '+' | ':' | '_')
                        }) {
                            Token::Id(word.trim_end_matches('+').to_string())
                        } else {
                            return None;
                        }
                    }
                });
            }
        }
    }
    Some(tokens)
}

fn uses_license_ref(id: &str) -> bool {
    id.starts_with("LicenseRef") || id.starts_with("DocumentRef")
}

struct Parser<'a> {
    tokens: &'a [Token],
    pos: usize,
    has_ref: bool,
}

impl<'a> Parser<'a> {
    fn peek(&self) -> Option<&'a Token> {
        self.tokens.get(self.pos)
    }

    fn parse_expr(&mut self) -> Option<()> {
        self.parse_term()?;
        while let Some(Token::Or) = self.peek() {
            self.pos += 1;
            self.parse_term()?;
        }
        Some(())
    }

    fn parse_term(&mut self) -> Option<()> {
        self.parse_factor()?;
        while let Some(Token::And) = self.peek() {
            self.pos += 1;
            self.parse_factor()?;
        }
        Some(())
    }

    fn parse_factor(&mut self) -> Option<()> {
        match self.peek()? {
            Token::Open => {
                self.pos += 1;
                self.parse_expr()?;
                if !matches!(self.peek()?, Token::Close) {
                    return None;
                }
                self.pos += 1;
            }
            Token::Id(id) => {
                if uses_license_ref(id) {
                    self.has_ref = true;
                }
                self.pos += 1;
            }
            _ => return None,
        }
        if let Some(Token::With) = self.peek() {
            self.pos += 1;
            match self.peek()? {
                Token::Id(_) => self.pos += 1,
                _ => return None,
            }
        }
        Some(())
    }
}

/// `licenseValidForNewPackage(argument)`
pub fn valid_for_new_package(argument: &str) -> bool {
    if argument == "UNLICENSED" || argument == "UNLICENCED" {
        return true;
    }
    if argument.starts_with("SEE LICENSE IN ") || argument.starts_with("SEE LICENCE IN ") {
        return true;
    }
    let Some(tokens) = tokenize(argument) else {
        return false;
    };
    let mut parser = Parser {
        tokens: &tokens,
        pos: 0,
        has_ref: false,
    };
    parser.parse_expr().is_some() && parser.pos == tokens.len() && !parser.has_ref
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_common_expressions() {
        assert!(valid_for_new_package("MIT"));
        assert!(valid_for_new_package("MIT OR Apache-2.0"));
        assert!(valid_for_new_package("(MIT AND ISC)"));
        assert!(valid_for_new_package("GPL-2.0+"));
        assert!(valid_for_new_package("UNLICENSED"));
        assert!(valid_for_new_package("SEE LICENSE IN LICENSE.txt"));
    }

    #[test]
    fn rejects_refs_and_garbage() {
        assert!(!valid_for_new_package("LicenseRef-foo"));
        assert!(!valid_for_new_package("MIT OR"));
        assert!(!valid_for_new_package(""));
    }
}
