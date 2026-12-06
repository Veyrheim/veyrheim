//! Compile-time parser for declarative `#[api(security = "...")]` expressions.
//!
//! Compiles declarative security expressions such as
//! `"is_granted('ROLE_ADMIN') or is_granted('BOOK_EDIT', object)"` into `'static`
//! `veyrheim_core::SecurityExpr` AST trees with zero runtime parsing overhead.

use proc_macro2::{Span, TokenStream};
use quote::quote;
use syn::Path;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ParsedSecurityExpr {
    AllowAll,
    DenyAll,
    IsAuthenticated,
    IsGranted(String),
    And(Box<Self>, Box<Self>),
    Or(Box<Self>, Box<Self>),
    Not(Box<Self>),
}

impl ParsedSecurityExpr {
    pub fn to_tokens(&self, core: &Path) -> TokenStream {
        match self {
            Self::AllowAll => quote!(#core::SecurityExpr::AllowAll),
            Self::DenyAll => quote!(#core::SecurityExpr::DenyAll),
            Self::IsAuthenticated => quote!(#core::SecurityExpr::IsAuthenticated),
            Self::IsGranted(attr) => quote!(#core::SecurityExpr::IsGranted(#attr)),
            Self::And(lhs, rhs) => {
                let l = lhs.to_tokens(core);
                let r = rhs.to_tokens(core);
                quote!(#core::SecurityExpr::And(&#l, &#r))
            }
            Self::Or(lhs, rhs) => {
                let l = lhs.to_tokens(core);
                let r = rhs.to_tokens(core);
                quote!(#core::SecurityExpr::Or(&#l, &#r))
            }
            Self::Not(inner) => {
                let i = inner.to_tokens(core);
                quote!(#core::SecurityExpr::Not(&#i))
            }
        }
    }
}

pub fn parse_security_expr(input: &str, span: Span) -> syn::Result<ParsedSecurityExpr> {
    let tokens = tokenize(input, span)?;
    if tokens.is_empty() {
        return Err(syn::Error::new(
            span,
            "security expression cannot be empty; expected e.g. `\"is_authenticated()\"` or `\"is_granted('ROLE_ADMIN')\"`",
        ));
    }
    let mut parser = Parser {
        tokens: &tokens,
        pos: 0,
        span,
    };
    let expr = parser.parse_or()?;
    if parser.pos < parser.tokens.len() {
        return Err(syn::Error::new(
            span,
            format!(
                "unexpected trailing token `{}` in security expression",
                parser.tokens[parser.pos].describe()
            ),
        ));
    }
    Ok(expr)
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Tok {
    Ident(String),
    Str(String),
    LParen,
    RParen,
    Comma,
    And,
    Or,
    Not,
}

impl Tok {
    fn describe(&self) -> String {
        match self {
            Self::Ident(s) => s.clone(),
            Self::Str(s) => format!("'{s}'"),
            Self::LParen => "(".to_owned(),
            Self::RParen => ")".to_owned(),
            Self::Comma => ",".to_owned(),
            Self::And => "&&".to_owned(),
            Self::Or => "||".to_owned(),
            Self::Not => "!".to_owned(),
        }
    }
}

fn tokenize(input: &str, span: Span) -> syn::Result<Vec<Tok>> {
    let mut out = Vec::new();
    let bytes = input.as_bytes();
    let mut i = 0;

    while i < bytes.len() {
        let ch = bytes[i] as char;
        if ch.is_ascii_whitespace() {
            i += 1;
            continue;
        }
        match ch {
            '(' => {
                out.push(Tok::LParen);
                i += 1;
            }
            ')' => {
                out.push(Tok::RParen);
                i += 1;
            }
            ',' => {
                out.push(Tok::Comma);
                i += 1;
            }
            '!' => {
                out.push(Tok::Not);
                i += 1;
            }
            '&' if bytes.get(i + 1) == Some(&b'&') => {
                out.push(Tok::And);
                i += 2;
            }
            '|' if bytes.get(i + 1) == Some(&b'|') => {
                out.push(Tok::Or);
                i += 2;
            }
            '\'' | '"' => {
                let quote_ch = ch;
                i += 1;
                let start = i;
                while i < bytes.len() && bytes[i] as char != quote_ch {
                    i += 1;
                }
                if i >= bytes.len() {
                    return Err(syn::Error::new(
                        span,
                        "unterminated string literal in security expression",
                    ));
                }
                let text = input[start..i].to_owned();
                out.push(Tok::Str(text));
                i += 1;
            }
            c if c.is_ascii_alphabetic() || c == '_' => {
                let start = i;
                while i < bytes.len() {
                    let cur = bytes[i] as char;
                    if cur.is_ascii_alphanumeric() || cur == '_' {
                        i += 1;
                    } else {
                        break;
                    }
                }
                let word = &input[start..i];
                match word {
                    "and" | "AND" => out.push(Tok::And),
                    "or" | "OR" => out.push(Tok::Or),
                    "not" | "NOT" => out.push(Tok::Not),
                    _ => out.push(Tok::Ident(word.to_owned())),
                }
            }
            other => {
                return Err(syn::Error::new(
                    span,
                    format!("unexpected character `{other}` in security expression"),
                ));
            }
        }
    }

    Ok(out)
}

struct Parser<'a> {
    tokens: &'a [Tok],
    pos: usize,
    span: Span,
}

impl Parser<'_> {
    fn peek(&self) -> Option<&Tok> {
        self.tokens.get(self.pos)
    }

    fn next(&mut self) -> Option<Tok> {
        let tok = self.tokens.get(self.pos)?.clone();
        self.pos += 1;
        Some(tok)
    }

    fn expect(&mut self, expected: &Tok) -> syn::Result<()> {
        match self.next() {
            Some(ref tok) if tok == expected => Ok(()),
            Some(other) => Err(syn::Error::new(
                self.span,
                format!(
                    "expected `{}` in security expression, found `{}`",
                    expected.describe(),
                    other.describe()
                ),
            )),
            None => Err(syn::Error::new(
                self.span,
                format!(
                    "expected `{}` before end of security expression",
                    expected.describe()
                ),
            )),
        }
    }

    fn parse_or(&mut self) -> syn::Result<ParsedSecurityExpr> {
        let mut lhs = self.parse_and()?;
        while matches!(self.peek(), Some(Tok::Or)) {
            self.pos += 1;
            let rhs = self.parse_and()?;
            lhs = ParsedSecurityExpr::Or(Box::new(lhs), Box::new(rhs));
        }
        Ok(lhs)
    }

    fn parse_and(&mut self) -> syn::Result<ParsedSecurityExpr> {
        let mut lhs = self.parse_unary()?;
        while matches!(self.peek(), Some(Tok::And)) {
            self.pos += 1;
            let rhs = self.parse_unary()?;
            lhs = ParsedSecurityExpr::And(Box::new(lhs), Box::new(rhs));
        }
        Ok(lhs)
    }

    fn parse_unary(&mut self) -> syn::Result<ParsedSecurityExpr> {
        if matches!(self.peek(), Some(Tok::Not)) {
            self.pos += 1;
            let inner = self.parse_unary()?;
            return Ok(ParsedSecurityExpr::Not(Box::new(inner)));
        }
        self.parse_primary()
    }

    fn parse_primary(&mut self) -> syn::Result<ParsedSecurityExpr> {
        match self.next() {
            Some(Tok::LParen) => {
                let inner = self.parse_or()?;
                self.expect(&Tok::RParen)?;
                Ok(inner)
            }
            Some(Tok::Ident(name)) => match name.as_str() {
                "true" => Ok(ParsedSecurityExpr::AllowAll),
                "false" => Ok(ParsedSecurityExpr::DenyAll),
                "is_authenticated" => {
                    self.expect(&Tok::LParen)?;
                    self.expect(&Tok::RParen)?;
                    Ok(ParsedSecurityExpr::IsAuthenticated)
                }
                "is_granted" => {
                    self.expect(&Tok::LParen)?;
                    let attr = match self.next() {
                        Some(Tok::Str(s)) if !s.is_empty() => s,
                        _ => {
                            return Err(syn::Error::new(
                                self.span,
                                "`is_granted(...)` expects a non-empty string attribute such as `is_granted('ROLE_ADMIN')`",
                            ));
                        }
                    };
                    if matches!(self.peek(), Some(Tok::Comma)) {
                        self.pos += 1;
                        match self.next() {
                            Some(Tok::Ident(arg))
                                if arg == "object" || arg == "previous_object" => {}
                            _ => {
                                return Err(syn::Error::new(
                                    self.span,
                                    "second argument to `is_granted(...)` must be `object` or `previous_object`",
                                ));
                            }
                        }
                    }
                    self.expect(&Tok::RParen)?;
                    Ok(ParsedSecurityExpr::IsGranted(attr))
                }
                other => Err(syn::Error::new(
                    self.span,
                    format!(
                        "unknown identifier `{other}` in security expression; supported forms are \
                         `is_authenticated()`, `is_granted('ROLE_...')`, `true`, `false`, `and`, `or`, `not` \
                         (use `security_fn = ...` for custom Rust predicates)"
                    ),
                )),
            },
            Some(other) => Err(syn::Error::new(
                self.span,
                format!("unexpected `{}` in security expression", other.describe()),
            )),
            None => Err(syn::Error::new(
                self.span,
                "unexpected end of security expression",
            )),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_literals_predicates_and_boolean_precedence() {
        let span = Span::call_site();
        assert_eq!(
            parse_security_expr("true", span).unwrap(),
            ParsedSecurityExpr::AllowAll
        );
        assert_eq!(
            parse_security_expr("false", span).unwrap(),
            ParsedSecurityExpr::DenyAll
        );
        assert_eq!(
            parse_security_expr("is_authenticated()", span).unwrap(),
            ParsedSecurityExpr::IsAuthenticated
        );
        assert_eq!(
            parse_security_expr("is_granted('ROLE_ADMIN')", span).unwrap(),
            ParsedSecurityExpr::IsGranted("ROLE_ADMIN".into())
        );
        assert_eq!(
            parse_security_expr("is_granted('BOOK_EDIT', object)", span).unwrap(),
            ParsedSecurityExpr::IsGranted("BOOK_EDIT".into())
        );
        assert_eq!(
            parse_security_expr("is_granted(\"BOOK_EDIT\", previous_object)", span).unwrap(),
            ParsedSecurityExpr::IsGranted("BOOK_EDIT".into())
        );

        let expr = parse_security_expr(
            "is_granted('ROLE_ADMIN') or not is_granted('ROLE_BANNED') and is_authenticated()",
            span,
        )
        .unwrap();
        assert_eq!(
            expr,
            ParsedSecurityExpr::Or(
                Box::new(ParsedSecurityExpr::IsGranted("ROLE_ADMIN".into())),
                Box::new(ParsedSecurityExpr::And(
                    Box::new(ParsedSecurityExpr::Not(Box::new(
                        ParsedSecurityExpr::IsGranted("ROLE_BANNED".into())
                    ))),
                    Box::new(ParsedSecurityExpr::IsAuthenticated),
                )),
            )
        );

        let sym = parse_security_expr("(true || false) && !false", span).unwrap();
        let core: Path = syn::parse_quote!(::veyrheim_core);
        let tokens = sym.to_tokens(&core).to_string();
        assert!(tokens.contains("SecurityExpr :: And"));
        assert!(tokens.contains("SecurityExpr :: Or"));
        assert!(tokens.contains("SecurityExpr :: Not"));
    }

    #[test]
    fn rejects_invalid_security_expressions() {
        let span = Span::call_site();
        for bad in [
            "",
            "   ",
            "is_granted('unterminated",
            "is_granted('')",
            "is_granted('ROLE_USER', unknown_arg)",
            "unknown_fn()",
            "true false",
            "(true",
            "true &&",
            "@",
        ] {
            assert!(
                parse_security_expr(bad, span).is_err(),
                "expected `{bad}` to fail"
            );
        }
    }
}
