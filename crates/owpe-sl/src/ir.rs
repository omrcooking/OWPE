use crate::lexer::{Token, TokenKind};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IrType {
    F32,
    Vec2,
    Vec3,
    Vec4,
    Bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BinOp {
    Add,
    Sub,
    Mul,
    Div,
    Lt,
    Le,
    Gt,
    Ge,
    Eq,
    Ne,
}

#[derive(Debug, Clone)]
pub enum IrExpr {
    Float(f32),
    Var(String),
    Neg(Box<IrExpr>),
    Binary {
        op: BinOp,
        lhs: Box<IrExpr>,
        rhs: Box<IrExpr>,
    },
    Call {
        name: String,
        args: Vec<IrExpr>,
    },
    Swizzle {
        base: Box<IrExpr>,
        mask: String,
    },
}

#[derive(Debug, Clone)]
pub enum IrStmt {
    Let {
        name: String,
        ty: Option<IrType>,
        value: IrExpr,
    },
    Assign {
        name: String,
        value: IrExpr,
    },
    If {
        cond: IrExpr,
        then_body: Vec<IrStmt>,
        else_body: Vec<IrStmt>,
    },
    Return(IrExpr),
}

#[derive(Debug, Clone)]
pub struct IrFunction {
    pub name: String,
    pub params: Vec<(String, IrType)>,
    pub ret_ty: IrType,
    pub body: Vec<IrStmt>,
}

#[derive(Debug, Clone)]
pub struct IrModule {
    pub functions: Vec<IrFunction>,
}

pub struct Parser {
    tokens: Vec<Token>,
    pos: usize,
}

impl Parser {
    pub fn new(tokens: Vec<Token>) -> Self {
        Self { tokens, pos: 0 }
    }

    fn peek(&self) -> &Token {
        &self.tokens[self.pos.min(self.tokens.len() - 1)]
    }

    fn advance(&mut self) -> Token {
        let tok = self.peek().clone();
        if self.pos + 1 < self.tokens.len() {
            self.pos += 1;
        }
        tok
    }

    fn expect(&mut self, expected: &TokenKind) -> Result<(), String> {
        let tok = self.advance();
        if &tok.kind == expected {
            Ok(())
        } else {
            Err(format!(
                "OWSL line {}: expected {:?}, found {:?}",
                tok.line, expected, tok.kind
            ))
        }
    }

    fn expect_ident(&mut self) -> Result<String, String> {
        let tok = self.advance();
        match tok.kind {
            TokenKind::Ident(s) => Ok(s),
            other => Err(format!(
                "OWSL line {}: expected identifier, found {:?}",
                tok.line, other
            )),
        }
    }

    fn parse_type(&mut self) -> Result<IrType, String> {
        let line = self.peek().line;
        let name = self.expect_ident()?;
        match name.as_str() {
            "f32" | "float" => Ok(IrType::F32),
            "vec2" | "float2" => Ok(IrType::Vec2),
            "vec3" | "float3" => Ok(IrType::Vec3),
            "vec4" | "float4" => Ok(IrType::Vec4),
            "bool" => Ok(IrType::Bool),
            _ => Err(format!("OWSL line {line}: unknown type '{name}'")),
        }
    }

    pub fn parse_module(&mut self) -> Result<IrModule, String> {
        let mut functions = Vec::new();
        while self.peek().kind != TokenKind::Eof {
            functions.push(self.parse_function()?);
        }
        if !functions.iter().any(|f| f.name == "shade") {
            return Err("OWSL module must define `fn shade(uv: vec2) -> vec4`".into());
        }
        Ok(IrModule { functions })
    }

    fn parse_function(&mut self) -> Result<IrFunction, String> {
        self.expect(&TokenKind::Fn)?;
        let name = self.expect_ident()?;
        self.expect(&TokenKind::LParen)?;
        let mut params = Vec::new();
        while self.peek().kind != TokenKind::RParen {
            let pname = self.expect_ident()?;
            self.expect(&TokenKind::Colon)?;
            let pty = self.parse_type()?;
            params.push((pname, pty));
            if self.peek().kind == TokenKind::Comma {
                self.advance();
            } else {
                break;
            }
        }
        self.expect(&TokenKind::RParen)?;
        self.expect(&TokenKind::Arrow)?;
        let ret_ty = self.parse_type()?;
        let body = self.parse_block()?;
        Ok(IrFunction {
            name,
            params,
            ret_ty,
            body,
        })
    }

    fn parse_block(&mut self) -> Result<Vec<IrStmt>, String> {
        self.expect(&TokenKind::LBrace)?;
        let mut stmts = Vec::new();
        while self.peek().kind != TokenKind::RBrace && self.peek().kind != TokenKind::Eof {
            stmts.push(self.parse_stmt()?);
        }
        self.expect(&TokenKind::RBrace)?;
        Ok(stmts)
    }

    fn parse_stmt(&mut self) -> Result<IrStmt, String> {
        match self.peek().kind.clone() {
            TokenKind::Let => {
                self.advance();
                let name = self.expect_ident()?;
                let ty = if self.peek().kind == TokenKind::Colon {
                    self.advance();
                    Some(self.parse_type()?)
                } else {
                    None
                };
                self.expect(&TokenKind::Eq)?;
                let value = self.parse_expr()?;
                self.expect(&TokenKind::Semi)?;
                Ok(IrStmt::Let { name, ty, value })
            }
            TokenKind::Return => {
                self.advance();
                let value = self.parse_expr()?;
                self.expect(&TokenKind::Semi)?;
                Ok(IrStmt::Return(value))
            }
            TokenKind::If => {
                self.advance();
                let cond = self.parse_expr()?;
                let then_body = self.parse_block()?;
                let else_body = if self.peek().kind == TokenKind::Else {
                    self.advance();
                    if self.peek().kind == TokenKind::If {
                        vec![self.parse_stmt()?]
                    } else {
                        self.parse_block()?
                    }
                } else {
                    Vec::new()
                };
                Ok(IrStmt::If {
                    cond,
                    then_body,
                    else_body,
                })
            }
            TokenKind::Ident(name) => {
                self.advance();
                self.expect(&TokenKind::Eq)?;
                let value = self.parse_expr()?;
                self.expect(&TokenKind::Semi)?;
                Ok(IrStmt::Assign { name, value })
            }
            other => Err(format!(
                "OWSL line {}: unexpected token in statement: {:?}",
                self.peek().line,
                other
            )),
        }
    }

    fn parse_expr(&mut self) -> Result<IrExpr, String> {
        self.parse_comparison()
    }

    fn parse_comparison(&mut self) -> Result<IrExpr, String> {
        let mut lhs = self.parse_add_sub()?;
        loop {
            let op = match self.peek().kind {
                TokenKind::Lt => BinOp::Lt,
                TokenKind::Le => BinOp::Le,
                TokenKind::Gt => BinOp::Gt,
                TokenKind::Ge => BinOp::Ge,
                TokenKind::EqEq => BinOp::Eq,
                TokenKind::NotEq => BinOp::Ne,
                _ => break,
            };
            self.advance();
            let rhs = self.parse_add_sub()?;
            lhs = IrExpr::Binary {
                op,
                lhs: Box::new(lhs),
                rhs: Box::new(rhs),
            };
        }
        Ok(lhs)
    }

    fn parse_add_sub(&mut self) -> Result<IrExpr, String> {
        let mut lhs = self.parse_mul_div()?;
        loop {
            let op = match self.peek().kind {
                TokenKind::Plus => BinOp::Add,
                TokenKind::Minus => BinOp::Sub,
                _ => break,
            };
            self.advance();
            let rhs = self.parse_mul_div()?;
            lhs = IrExpr::Binary {
                op,
                lhs: Box::new(lhs),
                rhs: Box::new(rhs),
            };
        }
        Ok(lhs)
    }

    fn parse_mul_div(&mut self) -> Result<IrExpr, String> {
        let mut lhs = self.parse_unary()?;
        loop {
            let op = match self.peek().kind {
                TokenKind::Star => BinOp::Mul,
                TokenKind::Slash => BinOp::Div,
                _ => break,
            };
            self.advance();
            let rhs = self.parse_unary()?;
            lhs = IrExpr::Binary {
                op,
                lhs: Box::new(lhs),
                rhs: Box::new(rhs),
            };
        }
        Ok(lhs)
    }

    fn parse_unary(&mut self) -> Result<IrExpr, String> {
        if self.peek().kind == TokenKind::Minus {
            self.advance();
            let inner = self.parse_unary()?;
            return Ok(IrExpr::Neg(Box::new(inner)));
        }
        self.parse_postfix()
    }

    fn parse_postfix(&mut self) -> Result<IrExpr, String> {
        let mut expr = self.parse_primary()?;
        while self.peek().kind == TokenKind::Dot {
            self.advance();
            let mask = self.expect_ident()?;
            expr = IrExpr::Swizzle {
                base: Box::new(expr),
                mask,
            };
        }
        Ok(expr)
    }

    fn parse_primary(&mut self) -> Result<IrExpr, String> {
        let tok = self.advance();
        match tok.kind {
            TokenKind::Float(v) => Ok(IrExpr::Float(v)),
            TokenKind::LParen => {
                let e = self.parse_expr()?;
                self.expect(&TokenKind::RParen)?;
                Ok(e)
            }
            TokenKind::Ident(name) => {
                if self.peek().kind == TokenKind::LParen {
                    self.advance();
                    let mut args = Vec::new();
                    while self.peek().kind != TokenKind::RParen {
                        args.push(self.parse_expr()?);
                        if self.peek().kind == TokenKind::Comma {
                            self.advance();
                        } else {
                            break;
                        }
                    }
                    self.expect(&TokenKind::RParen)?;
                    Ok(IrExpr::Call { name, args })
                } else {
                    Ok(IrExpr::Var(name))
                }
            }
            other => Err(format!(
                "OWSL line {}: unexpected token in expression: {:?}",
                tok.line, other
            )),
        }
    }
}
