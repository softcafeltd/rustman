//! Recursive-descent parser: tokens -> AST.

use crate::ast::{BinOp, Expr, Stmt, UnaryOp};
use crate::lexer::Token;

/// How deep blocks and expressions may nest. The parser, the evaluator and the
/// AST's destructor each recurse once per level, so this bounds their stack
/// use, with room to spare on a 1 MiB thread stack.
const MAX_DEPTH: usize = 256;

#[derive(Debug, Clone)]
pub struct ParseError {
    pub message: String,
    pub line: usize,
}

pub fn parse(tokens: &[(Token, usize)]) -> Result<Vec<Stmt>, ParseError> {
    let mut parser = Parser {
        tokens,
        pos: 0,
        depth: 0,
    };
    let mut statements = Vec::new();
    while !parser.is_at_end() {
        statements.push(parser.statement()?);
    }
    Ok(statements)
}

struct Parser<'a> {
    tokens: &'a [(Token, usize)],
    pos: usize,
    /// Open blocks, parentheses, call argument lists and `!` operands around
    /// the current token.
    depth: usize,
}

/// A parsed expression and the height of its tree.
struct Node {
    expr: Expr,
    height: usize,
}

impl<'a> Parser<'a> {
    fn is_at_end(&self) -> bool {
        matches!(self.peek(), Token::Eof)
    }

    fn peek(&self) -> &Token {
        &self.tokens[self.pos].0
    }

    fn line(&self) -> usize {
        self.tokens[self.pos].1
    }

    fn advance(&mut self) -> Token {
        let tok = self.tokens[self.pos].0.clone();
        if !self.is_at_end() {
            self.pos += 1;
        }
        tok
    }

    fn check(&self, expected: &Token) -> bool {
        std::mem::discriminant(self.peek()) == std::mem::discriminant(expected)
    }

    fn eat(&mut self, expected: &Token, what: &str) -> Result<Token, ParseError> {
        if self.check(expected) {
            Ok(self.advance())
        } else {
            Err(ParseError {
                message: format!("expected {what}, found {:?}", self.peek()),
                line: self.line(),
            })
        }
    }

    /// Consumes a single optional statement terminator (`;` or nothing —
    /// newlines aren't tracked as tokens, so statements are simply
    /// terminated by the next statement/brace starting).
    fn eat_optional_semi(&mut self) {
        if matches!(self.peek(), Token::Semicolon) {
            self.advance();
        }
    }

    fn too_deep(&self) -> ParseError {
        ParseError {
            message: format!("nesting is deeper than {MAX_DEPTH} levels"),
            line: self.line(),
        }
    }

    /// Parses one level further in.
    fn nested<T>(
        &mut self,
        parse: impl FnOnce(&mut Self) -> Result<T, ParseError>,
    ) -> Result<T, ParseError> {
        if self.depth == MAX_DEPTH {
            return Err(self.too_deep());
        }
        self.depth += 1;
        let parsed = parse(self);
        self.depth -= 1;
        parsed
    }

    /// `expr` as a node one taller than its tallest child. Chains such as
    /// `a + b + c` and `a.b.c` grow their tree without recursing in the
    /// parser, so the height has to be counted here too.
    fn node(&self, expr: Expr, child_height: usize) -> Result<Node, ParseError> {
        let height = child_height + 1;
        if self.depth + height > MAX_DEPTH {
            return Err(self.too_deep());
        }
        Ok(Node { expr, height })
    }

    fn binary(&self, left: Node, op: BinOp, right: Node) -> Result<Node, ParseError> {
        let height = left.height.max(right.height);
        self.node(
            Expr::Binary(Box::new(left.expr), op, Box::new(right.expr)),
            height,
        )
    }

    fn statement(&mut self) -> Result<Stmt, ParseError> {
        match self.peek() {
            Token::Let => {
                self.advance();
                let name = match self.advance() {
                    Token::Ident(name) => name,
                    other => {
                        return Err(ParseError {
                            message: format!("expected identifier after 'let', found {other:?}"),
                            line: self.line(),
                        });
                    }
                };
                self.eat(&Token::Eq, "'='")?;
                let value = self.expr()?.expr;
                self.eat_optional_semi();
                Ok(Stmt::Let { name, value })
            }
            Token::If => {
                self.advance();
                let cond = self.expr()?.expr;
                self.eat(&Token::LBrace, "'{'")?;
                let then_branch = self.nested(Self::block)?;
                let else_branch = if matches!(self.peek(), Token::Else) {
                    self.advance();
                    self.eat(&Token::LBrace, "'{' after 'else'")?;
                    self.nested(Self::block)?
                } else {
                    Vec::new()
                };
                Ok(Stmt::If {
                    cond,
                    then_branch,
                    else_branch,
                })
            }
            _ => {
                let expr = self.expr()?.expr;
                self.eat_optional_semi();
                Ok(Stmt::Expr(expr))
            }
        }
    }

    fn block(&mut self) -> Result<Vec<Stmt>, ParseError> {
        let mut statements = Vec::new();
        while !matches!(self.peek(), Token::RBrace) && !self.is_at_end() {
            statements.push(self.statement()?);
        }
        self.eat(&Token::RBrace, "'}'")?;
        Ok(statements)
    }

    fn expr(&mut self) -> Result<Node, ParseError> {
        self.or_expr()
    }

    fn or_expr(&mut self) -> Result<Node, ParseError> {
        let mut left = self.and_expr()?;
        while matches!(self.peek(), Token::OrOr) {
            self.advance();
            let right = self.and_expr()?;
            left = self.binary(left, BinOp::Or, right)?;
        }
        Ok(left)
    }

    fn and_expr(&mut self) -> Result<Node, ParseError> {
        let mut left = self.equality()?;
        while matches!(self.peek(), Token::AndAnd) {
            self.advance();
            let right = self.equality()?;
            left = self.binary(left, BinOp::And, right)?;
        }
        Ok(left)
    }

    fn equality(&mut self) -> Result<Node, ParseError> {
        let mut left = self.comparison()?;
        loop {
            let op = match self.peek() {
                Token::EqEq => BinOp::Eq,
                Token::NotEq => BinOp::NotEq,
                _ => break,
            };
            self.advance();
            let right = self.comparison()?;
            left = self.binary(left, op, right)?;
        }
        Ok(left)
    }

    fn comparison(&mut self) -> Result<Node, ParseError> {
        let mut left = self.additive()?;
        loop {
            let op = match self.peek() {
                Token::Lt => BinOp::Lt,
                Token::Gt => BinOp::Gt,
                Token::LtEq => BinOp::LtEq,
                Token::GtEq => BinOp::GtEq,
                _ => break,
            };
            self.advance();
            let right = self.additive()?;
            left = self.binary(left, op, right)?;
        }
        Ok(left)
    }

    fn additive(&mut self) -> Result<Node, ParseError> {
        let mut left = self.unary()?;
        loop {
            let op = match self.peek() {
                Token::Plus => BinOp::Add,
                Token::Minus => BinOp::Sub,
                _ => break,
            };
            self.advance();
            let right = self.unary()?;
            left = self.binary(left, op, right)?;
        }
        Ok(left)
    }

    fn unary(&mut self) -> Result<Node, ParseError> {
        if matches!(self.peek(), Token::Bang) {
            self.advance();
            let operand = self.nested(Self::unary)?;
            return self.node(
                Expr::Unary(UnaryOp::Not, Box::new(operand.expr)),
                operand.height,
            );
        }
        self.postfix()
    }

    fn postfix(&mut self) -> Result<Node, ParseError> {
        let mut node = self.primary()?;
        loop {
            match self.peek() {
                Token::Dot => {
                    self.advance();
                    let name = match self.advance() {
                        Token::Ident(name) => name,
                        other => {
                            return Err(ParseError {
                                message: format!("expected field name after '.', found {other:?}"),
                                line: self.line(),
                            });
                        }
                    };
                    node = self.node(Expr::Field(Box::new(node.expr), name), node.height)?;
                }
                Token::LParen => {
                    self.advance();
                    let (args, args_height) = self.nested(Self::arguments)?;
                    let height = node.height.max(args_height);
                    node = self.node(Expr::Call(Box::new(node.expr), args), height)?;
                }
                _ => break,
            }
        }
        Ok(node)
    }

    /// A call's arguments after its `(`, and the height of the tallest one.
    fn arguments(&mut self) -> Result<(Vec<Expr>, usize), ParseError> {
        let mut args = Vec::new();
        let mut height = 0;
        if !matches!(self.peek(), Token::RParen) {
            loop {
                let arg = self.expr()?;
                height = height.max(arg.height);
                args.push(arg.expr);
                if !matches!(self.peek(), Token::Comma) {
                    break;
                }
                self.advance();
            }
        }
        self.eat(&Token::RParen, "')'")?;
        Ok((args, height))
    }

    fn primary(&mut self) -> Result<Node, ParseError> {
        let expr = match self.advance() {
            Token::Number(n) => Expr::Number(n),
            Token::String(s) => Expr::String(s),
            Token::True => Expr::Bool(true),
            Token::False => Expr::Bool(false),
            Token::Null => Expr::Null,
            Token::Ident(name) => Expr::Ident(name),
            Token::LParen => {
                let inner = self.nested(Self::expr)?;
                self.eat(&Token::RParen, "')'")?;
                return Ok(inner);
            }
            other => {
                return Err(ParseError {
                    message: format!("unexpected token {other:?} in expression"),
                    line: self.line(),
                });
            }
        };
        self.node(expr, 0)
    }
}
