//! Lexer and recursive-descent parser for `Clipen-Pipe`.

use std::fmt;

/// Parse error with 1-based line and column.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParseError {
    pub line: usize,
    pub col: usize,
    pub message: String,
}

impl fmt::Display for ParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "line {}:{}: {}", self.line, self.col, self.message)
    }
}

impl std::error::Error for ParseError {}

#[derive(Debug, Clone, PartialEq)]
pub enum Stmt {
    Binding { name: String, stages: Vec<Call> },
    Pipeline { stages: Vec<Call> },
}

#[derive(Debug, Clone, PartialEq)]
pub struct Call {
    pub name: String,
    pub args: Vec<Arg>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Arg {
    pub name: Option<String>,
    pub expr: Expr,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Expr {
    Num(f64),
    Bool(bool),
    Str(String),
    Ident(String),
    Tuple(Vec<Expr>),
    List(Vec<Expr>),
    Call(Call),
    UnaryNeg(Box<Expr>),
    Binary {
        op: BinOp,
        lhs: Box<Expr>,
        rhs: Box<Expr>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BinOp {
    Add,
    Sub,
    Mul,
    Div,
}

#[derive(Debug, Clone, PartialEq)]
enum TokKind {
    Ident(String),
    Num(f64),
    Str(String),
    LParen,
    RParen,
    LBracket,
    RBracket,
    Comma,
    Eq,
    Pipe,
    Semi,
    Newline,
    Plus,
    Minus,
    Star,
    Slash,
    Eof,
}

#[derive(Debug, Clone)]
struct Token {
    kind: TokKind,
    line: usize,
    col: usize,
}

fn tokenize(src: &str) -> Result<Vec<Token>, ParseError> {
    let bytes = src.as_bytes();
    let mut i = 0usize;
    let mut line = 1usize;
    let mut col = 1usize;
    let mut tokens = Vec::new();

    while i < bytes.len() {
        let b = bytes[i];
        match b {
            b' ' | b'\t' | b'\r' => {
                i += 1;
                col += 1;
            }
            b'\n' => {
                tokens.push(Token {
                    kind: TokKind::Newline,
                    line,
                    col,
                });
                i += 1;
                line += 1;
                col = 1;
            }
            b'#' => {
                while i < bytes.len() && bytes[i] != b'\n' {
                    i += 1;
                }
            }
            b'/' if i + 1 < bytes.len() && bytes[i + 1] == b'/' => {
                while i < bytes.len() && bytes[i] != b'\n' {
                    i += 1;
                }
            }
            b'(' => {
                tokens.push(Token { kind: TokKind::LParen, line, col });
                i += 1;
                col += 1;
            }
            b')' => {
                tokens.push(Token { kind: TokKind::RParen, line, col });
                i += 1;
                col += 1;
            }
            b'[' => {
                tokens.push(Token { kind: TokKind::LBracket, line, col });
                i += 1;
                col += 1;
            }
            b']' => {
                tokens.push(Token { kind: TokKind::RBracket, line, col });
                i += 1;
                col += 1;
            }
            b',' => {
                tokens.push(Token { kind: TokKind::Comma, line, col });
                i += 1;
                col += 1;
            }
            b'=' => {
                tokens.push(Token { kind: TokKind::Eq, line, col });
                i += 1;
                col += 1;
            }
            b'|' => {
                tokens.push(Token { kind: TokKind::Pipe, line, col });
                i += 1;
                col += 1;
            }
            b';' => {
                tokens.push(Token { kind: TokKind::Semi, line, col });
                i += 1;
                col += 1;
            }
            b'+' => {
                tokens.push(Token { kind: TokKind::Plus, line, col });
                i += 1;
                col += 1;
            }
            b'-' => {
                tokens.push(Token { kind: TokKind::Minus, line, col });
                i += 1;
                col += 1;
            }
            b'*' => {
                tokens.push(Token { kind: TokKind::Star, line, col });
                i += 1;
                col += 1;
            }
            b'/' => {
                tokens.push(Token { kind: TokKind::Slash, line, col });
                i += 1;
                col += 1;
            }
            b'"' | b'\'' => {
                let quote = b;
                let start_col = col;
                i += 1;
                col += 1;
                let mut s = String::new();
                while i < bytes.len() && bytes[i] != quote {
                    if bytes[i] == b'\\' && i + 1 < bytes.len() {
                        i += 1;
                        col += 1;
                        match bytes[i] {
                            b'n' => s.push('\n'),
                            b't' => s.push('\t'),
                            other => s.push(other as char),
                        }
                        i += 1;
                        col += 1;
                    } else {
                        let ch = src[i..].chars().next().expect("valid utf8");
                        s.push(ch);
                        i += ch.len_utf8();
                        col += 1;
                    }
                }
                if i >= bytes.len() {
                    return Err(ParseError {
                        line,
                        col: start_col,
                        message: "unterminated string literal".to_owned(),
                    });
                }
                i += 1;
                col += 1;
                tokens.push(Token {
                    kind: TokKind::Str(s),
                    line,
                    col: start_col,
                });
            }
            b'0'..=b'9' => {
                let start = i;
                let start_col = col;
                while i < bytes.len() && bytes[i].is_ascii_digit() {
                    i += 1;
                    col += 1;
                }
                if i < bytes.len() && bytes[i] == b'.' && i + 1 < bytes.len() && bytes[i + 1].is_ascii_digit() {
                    i += 1;
                    col += 1;
                    while i < bytes.len() && bytes[i].is_ascii_digit() {
                        i += 1;
                        col += 1;
                    }
                }
                let num: f64 = src[start..i].parse().map_err(|_| ParseError {
                    line,
                    col: start_col,
                    message: format!("invalid number literal: {}", &src[start..i]),
                })?;
                tokens.push(Token {
                    kind: TokKind::Num(num),
                    line,
                    col: start_col,
                });
            }
            b'a'..=b'z' | b'A'..=b'Z' | b'_' => {
                let start = i;
                let start_col = col;
                while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
                    i += 1;
                    col += 1;
                }
                tokens.push(Token {
                    kind: TokKind::Ident(src[start..i].to_owned()),
                    line,
                    col: start_col,
                });
            }
            other => {
                return Err(ParseError {
                    line,
                    col,
                    message: format!("unexpected character '{}'", other as char),
                });
            }
        }
    }
    tokens.push(Token {
        kind: TokKind::Eof,
        line,
        col,
    });
    Ok(tokens)
}

struct Parser {
    tokens: Vec<Token>,
    pos: usize,
}

impl Parser {
    fn peek(&self) -> &Token {
        &self.tokens[self.pos.min(self.tokens.len() - 1)]
    }

    fn peek_non_nl(&self) -> &Token {
        let mut p = self.pos;
        while p < self.tokens.len() && matches!(self.tokens[p].kind, TokKind::Newline) {
            p += 1;
        }
        &self.tokens[p.min(self.tokens.len() - 1)]
    }

    fn bump(&mut self) -> Token {
        let t = self.peek().clone();
        if self.pos + 1 < self.tokens.len() {
            self.pos += 1;
        }
        t
    }

    fn skip_seps(&mut self) {
        while matches!(self.peek().kind, TokKind::Newline | TokKind::Semi) {
            self.bump();
        }
    }

    fn skip_newlines(&mut self) {
        while matches!(self.peek().kind, TokKind::Newline) {
            self.bump();
        }
    }

    fn parse_program(&mut self) -> Result<Vec<Stmt>, ParseError> {
        let mut stmts = Vec::new();
        self.skip_seps();
        while !matches!(self.peek().kind, TokKind::Eof) {
            stmts.push(self.parse_stmt()?);
            self.skip_seps();
        }
        Ok(stmts)
    }

    fn parse_stmt(&mut self) -> Result<Stmt, ParseError> {
        // Check `ident = pipeline`
        if let TokKind::Ident(name) = &self.peek().kind {
            if self.pos + 1 < self.tokens.len() && matches!(self.tokens[self.pos + 1].kind, TokKind::Eq) {
                let name = name.clone();
                self.bump(); // ident
                self.bump(); // =
                self.skip_newlines();
                let stages = self.parse_pipeline()?;
                return Ok(Stmt::Binding { name, stages });
            }
        }
        let stages = self.parse_pipeline()?;
        Ok(Stmt::Pipeline { stages })
    }

    fn parse_pipeline(&mut self) -> Result<Vec<Call>, ParseError> {
        let mut stages = vec![self.parse_stage_call()?];
        while matches!(self.peek_non_nl().kind, TokKind::Pipe) {
            self.skip_newlines();
            self.bump(); // |
            self.skip_newlines();
            stages.push(self.parse_stage_call()?);
        }
        Ok(stages)
    }

    fn parse_stage_call(&mut self) -> Result<Call, ParseError> {
        let tok = self.bump();
        let TokKind::Ident(name) = tok.kind else {
            return Err(ParseError {
                line: tok.line,
                col: tok.col,
                message: format!("expected stage name, found {:?}", tok.kind),
            });
        };
        if matches!(self.peek().kind, TokKind::LParen) {
            self.bump();
            let args = self.parse_arg_list()?;
            Ok(Call { name, args })
        } else {
            // Allow referencing an existing binding at start of pipeline: `foo | move(10, 0)`
            Ok(Call {
                name: "__ref".to_owned(),
                args: vec![Arg {
                    name: None,
                    expr: Expr::Ident(name),
                }],
            })
        }
    }

    fn parse_arg_list(&mut self) -> Result<Vec<Arg>, ParseError> {
        let mut args = Vec::new();
        self.skip_newlines();
        if matches!(self.peek().kind, TokKind::RParen) {
            self.bump();
            return Ok(args);
        }
        loop {
            self.skip_newlines();
            let arg = if let TokKind::Ident(k) = &self.peek().kind {
                if self.pos + 1 < self.tokens.len() && matches!(self.tokens[self.pos + 1].kind, TokKind::Eq) {
                    let key = k.clone();
                    self.bump();
                    self.bump();
                    self.skip_newlines();
                    Arg {
                        name: Some(key),
                        expr: self.parse_expr()?,
                    }
                } else {
                    Arg {
                        name: None,
                        expr: self.parse_expr()?,
                    }
                }
            } else {
                Arg {
                    name: None,
                    expr: self.parse_expr()?,
                }
            };
            args.push(arg);
            self.skip_newlines();
            match self.peek().kind {
                TokKind::Comma => {
                    self.bump();
                    self.skip_newlines();
                    if matches!(self.peek().kind, TokKind::RParen) {
                        self.bump();
                        break;
                    }
                }
                TokKind::RParen => {
                    self.bump();
                    break;
                }
                _ => {
                    let t = self.peek();
                    return Err(ParseError {
                        line: t.line,
                        col: t.col,
                        message: format!("expected ',' or ')', found {:?}", t.kind),
                    });
                }
            }
        }
        Ok(args)
    }

    fn parse_expr(&mut self) -> Result<Expr, ParseError> {
        let mut lhs = self.parse_term()?;
        loop {
            let op = match self.peek().kind {
                TokKind::Plus => BinOp::Add,
                TokKind::Minus => BinOp::Sub,
                _ => break,
            };
            self.bump();
            let rhs = self.parse_term()?;
            lhs = Expr::Binary {
                op,
                lhs: Box::new(lhs),
                rhs: Box::new(rhs),
            };
        }
        Ok(lhs)
    }

    fn parse_term(&mut self) -> Result<Expr, ParseError> {
        let mut lhs = self.parse_factor()?;
        loop {
            let op = match self.peek().kind {
                TokKind::Star => BinOp::Mul,
                TokKind::Slash => BinOp::Div,
                _ => break,
            };
            self.bump();
            let rhs = self.parse_factor()?;
            lhs = Expr::Binary {
                op,
                lhs: Box::new(lhs),
                rhs: Box::new(rhs),
            };
        }
        Ok(lhs)
    }

    fn parse_factor(&mut self) -> Result<Expr, ParseError> {
        match self.peek().kind {
            TokKind::Minus => {
                self.bump();
                Ok(Expr::UnaryNeg(Box::new(self.parse_factor()?)))
            }
            TokKind::Plus => {
                self.bump();
                self.parse_factor()
            }
            _ => self.parse_primary(),
        }
    }

    fn parse_primary(&mut self) -> Result<Expr, ParseError> {
        let tok = self.bump();
        match tok.kind {
            TokKind::Num(v) => Ok(Expr::Num(v)),
            TokKind::Str(s) => Ok(Expr::Str(s)),
            TokKind::Ident(s) => {
                if s == "true" {
                    Ok(Expr::Bool(true))
                } else if s == "false" {
                    Ok(Expr::Bool(false))
                } else if matches!(self.peek().kind, TokKind::LParen) {
                    self.bump();
                    let args = self.parse_arg_list()?;
                    Ok(Expr::Call(Call { name: s, args }))
                } else {
                    Ok(Expr::Ident(s))
                }
            }
            TokKind::LParen => {
                self.skip_newlines();
                let first = self.parse_expr()?;
                self.skip_newlines();
                if matches!(self.peek().kind, TokKind::Comma) {
                    let mut items = vec![first];
                    while matches!(self.peek().kind, TokKind::Comma) {
                        self.bump();
                        self.skip_newlines();
                        if matches!(self.peek().kind, TokKind::RParen) {
                            break;
                        }
                        items.push(self.parse_expr()?);
                        self.skip_newlines();
                    }
                    if !matches!(self.bump().kind, TokKind::RParen) {
                        return Err(ParseError {
                            line: tok.line,
                            col: tok.col,
                            message: "unclosed tuple '('".to_owned(),
                        });
                    }
                    Ok(Expr::Tuple(items))
                } else {
                    if !matches!(self.bump().kind, TokKind::RParen) {
                        return Err(ParseError {
                            line: tok.line,
                            col: tok.col,
                            message: "unclosed '('".to_owned(),
                        });
                    }
                    Ok(first)
                }
            }
            TokKind::LBracket => {
                let mut items = Vec::new();
                self.skip_newlines();
                if matches!(self.peek().kind, TokKind::RBracket) {
                    self.bump();
                    return Ok(Expr::List(items));
                }
                loop {
                    self.skip_newlines();
                    items.push(self.parse_expr()?);
                    self.skip_newlines();
                    match self.peek().kind {
                        TokKind::Comma => {
                            self.bump();
                            self.skip_newlines();
                            if matches!(self.peek().kind, TokKind::RBracket) {
                                self.bump();
                                break;
                            }
                        }
                        TokKind::RBracket => {
                            self.bump();
                            break;
                        }
                        _ => {
                            let t = self.peek();
                            return Err(ParseError {
                                line: t.line,
                                col: t.col,
                                message: format!("expected ',' or ']', found {:?}", t.kind),
                            });
                        }
                    }
                }
                Ok(Expr::List(items))
            }
            other => Err(ParseError {
                line: tok.line,
                col: tok.col,
                message: format!("unexpected token {other:?}"),
            }),
        }
    }
}

pub fn parse_program(src: &str) -> Result<Vec<Stmt>, ParseError> {
    let tokens = tokenize(src)?;
    let mut parser = Parser { tokens, pos: 0 };
    parser.parse_program()
}
