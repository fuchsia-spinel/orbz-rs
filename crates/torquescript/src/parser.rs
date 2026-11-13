use crate::ast::*;
use crate::lexer::{lex, AssignKind, Tok, Token};
use std::rc::Rc;

pub struct ParseError {
    pub line: u32,
    pub msg: String,
}

impl std::fmt::Display for ParseError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "line {}: {}", self.line, self.msg)
    }
}

type PResult<T> = Result<T, ParseError>;

pub struct Parser {
    toks: Vec<Token>,
    pos: usize,
    file: Rc<str>,
}

/// Parse a complete script file into a list of top-level statements.
pub fn parse_script(src: &str, file: &str) -> Result<Vec<Stmt>, ParseError> {
    let toks = lex(src).map_err(|e| ParseError { line: e.line, msg: e.msg })?;
    let mut p = Parser { toks, pos: 0, file: Rc::from(file) };
    let mut out = Vec::new();
    while !p.at_eof() {
        out.push(p.statement()?);
    }
    Ok(out)
}

fn is_kw(t: &Tok, kw: &str) -> bool {
    matches!(t, Tok::Ident(s) if s.eq_ignore_ascii_case(kw))
}

impl Parser {
    fn peek(&self) -> &Tok {
        &self.toks[self.pos].tok
    }
    fn peek_at(&self, n: usize) -> &Tok {
        &self.toks[(self.pos + n).min(self.toks.len() - 1)].tok
    }
    fn line(&self) -> u32 {
        self.toks[self.pos].line
    }
    fn at_eof(&self) -> bool {
        matches!(self.peek(), Tok::Eof)
    }
    fn bump(&mut self) -> Tok {
        let t = self.toks[self.pos].tok.clone();
        if self.pos < self.toks.len() - 1 {
            self.pos += 1;
        }
        t
    }
    fn err<T>(&self, msg: impl Into<String>) -> PResult<T> {
        Err(ParseError { line: self.line(), msg: msg.into() })
    }
    fn eat(&mut self, t: &Tok) -> bool {
        if self.peek() == t {
            self.bump();
            true
        } else {
            false
        }
    }
    fn expect(&mut self, t: Tok) -> PResult<()> {
        if self.peek() == &t {
            self.bump();
            Ok(())
        } else {
            self.err(format!("expected {:?}, found {:?}", t, self.peek()))
        }
    }
    fn eat_kw(&mut self, kw: &str) -> bool {
        if is_kw(self.peek(), kw) {
            self.bump();
            true
        } else {
            false
        }
    }
    fn ident(&mut self) -> PResult<String> {
        match self.bump() {
            Tok::Ident(s) => Ok(s),
            t => self.err(format!("expected identifier, found {:?}", t)),
        }
    }

    // ---------------------------------------------------------------- statements

    fn block_or_stmt(&mut self) -> PResult<Vec<Stmt>> {
        if self.peek() == &Tok::LBrace {
            self.block()
        } else {
            Ok(vec![self.statement()?])
        }
    }

    fn block(&mut self) -> PResult<Vec<Stmt>> {
        self.expect(Tok::LBrace)?;
        let mut v = Vec::new();
        while self.peek() != &Tok::RBrace {
            if self.at_eof() {
                return self.err("unexpected end of file in block");
            }
            v.push(self.statement()?);
        }
        self.expect(Tok::RBrace)?;
        Ok(v)
    }

    fn function_def(&mut self) -> PResult<Rc<FuncDef>> {
        let line = self.line();
        self.bump(); // function
        let full = self.ident()?;
        let (ns, name) = match full.rfind("::") {
            Some(p) => (full[..p].to_ascii_lowercase(), full[p + 2..].to_string()),
            None => (String::new(), full.clone()),
        };
        self.expect(Tok::LParen)?;
        let mut params = Vec::new();
        while self.peek() != &Tok::RParen {
            match self.bump() {
                Tok::Local(n) => params.push(n),
                t => return self.err(format!("expected parameter name, found {:?}", t)),
            }
            if !self.eat(&Tok::Comma) {
                break;
            }
        }
        self.expect(Tok::RParen)?;
        let body = self.block()?;
        Ok(Rc::new(FuncDef { ns, name, params, body, file: self.file.clone(), line }))
    }

    pub fn statement(&mut self) -> PResult<Stmt> {
        let t = self.peek().clone();
        if let Tok::Ident(kw) = &t {
            let k = kw.to_ascii_lowercase();
            match k.as_str() {
                "function" => {
                    let f = self.function_def()?;
                    self.eat(&Tok::Semi);
                    return Ok(Stmt::Function(f));
                }
                "package" => {
                    self.bump();
                    let name = self.ident()?;
                    self.expect(Tok::LBrace)?;
                    let mut funcs = Vec::new();
                    while self.peek() != &Tok::RBrace {
                        if !is_kw(self.peek(), "function") {
                            return self.err("only functions are allowed inside a package");
                        }
                        funcs.push(self.function_def()?);
                        self.eat(&Tok::Semi);
                    }
                    self.expect(Tok::RBrace)?;
                    self.eat(&Tok::Semi);
                    return Ok(Stmt::Package(Rc::from(name.as_str()), funcs));
                }
                "datablock" if matches!(self.peek_at(1), Tok::Ident(_)) => {
                    let n = self.new_object(true)?;
                    self.eat(&Tok::Semi);
                    return Ok(Stmt::Expr(n));
                }
                "if" => {
                    self.bump();
                    self.expect(Tok::LParen)?;
                    let c = self.expr()?;
                    self.expect(Tok::RParen)?;
                    let then = self.block_or_stmt()?;
                    let els = if self.eat_kw("else") { self.block_or_stmt()? } else { Vec::new() };
                    return Ok(Stmt::If(c, then, els));
                }
                "while" => {
                    self.bump();
                    self.expect(Tok::LParen)?;
                    let c = self.expr()?;
                    self.expect(Tok::RParen)?;
                    let body = self.block_or_stmt()?;
                    return Ok(Stmt::While(c, body));
                }
                "for" => {
                    self.bump();
                    self.expect(Tok::LParen)?;
                    let init = if self.peek() == &Tok::Semi { None } else { Some(self.expr()?) };
                    self.expect(Tok::Semi)?;
                    let cond = if self.peek() == &Tok::Semi { None } else { Some(self.expr()?) };
                    self.expect(Tok::Semi)?;
                    let step = if self.peek() == &Tok::RParen { None } else { Some(self.expr()?) };
                    self.expect(Tok::RParen)?;
                    let body = self.block_or_stmt()?;
                    return Ok(Stmt::For(init, cond, step, body));
                }
                "switch" | "switch$" => {
                    self.bump();
                    self.expect(Tok::LParen)?;
                    let subject = self.expr()?;
                    self.expect(Tok::RParen)?;
                    self.expect(Tok::LBrace)?;
                    let mut cases = Vec::new();
                    let mut default = None;
                    while self.peek() != &Tok::RBrace {
                        if self.eat_kw("case") {
                            let mut labels = vec![self.binary(0)?];
                            while self.eat_kw("or") {
                                labels.push(self.binary(0)?);
                            }
                            self.expect(Tok::Colon)?;
                            let body = self.case_body()?;
                            cases.push(SwitchCase { labels, body });
                        } else if self.eat_kw("default") {
                            self.expect(Tok::Colon)?;
                            default = Some(self.case_body()?);
                        } else {
                            return self.err("expected case or default");
                        }
                    }
                    self.expect(Tok::RBrace)?;
                    return Ok(Stmt::Switch { string: k == "switch$", subject, cases, default });
                }
                "return" => {
                    self.bump();
                    let e = if self.peek() == &Tok::Semi { None } else { Some(self.expr()?) };
                    self.expect(Tok::Semi)?;
                    return Ok(Stmt::Return(e));
                }
                "break" => {
                    self.bump();
                    self.expect(Tok::Semi)?;
                    return Ok(Stmt::Break);
                }
                "continue" => {
                    self.bump();
                    self.expect(Tok::Semi)?;
                    return Ok(Stmt::Continue);
                }
                _ => {}
            }
        }
        if self.peek() == &Tok::LBrace {
            // bare block: flatten into an always-true if
            let b = self.block()?;
            return Ok(Stmt::If(Expr::Num(1.0), b, Vec::new()));
        }
        if self.eat(&Tok::Semi) {
            return Ok(Stmt::Expr(Expr::Num(0.0)));
        }
        let e = self.expr()?;
        // a trailing `;` is required by the language but be lenient before `}`
        if !self.eat(&Tok::Semi) && self.peek() != &Tok::RBrace && !self.at_eof() {
            return self.err(format!("expected ';', found {:?}", self.peek()));
        }
        Ok(Stmt::Expr(e))
    }

    fn case_body(&mut self) -> PResult<Vec<Stmt>> {
        let mut v = Vec::new();
        while !is_kw(self.peek(), "case") && !is_kw(self.peek(), "default") && self.peek() != &Tok::RBrace {
            if self.at_eof() {
                return self.err("unexpected end of file in switch");
            }
            v.push(self.statement()?);
        }
        Ok(v)
    }

    // --------------------------------------------------------------- expressions

    pub fn expr(&mut self) -> PResult<Expr> {
        self.assignment()
    }

    fn is_lvalue(e: &Expr) -> bool {
        matches!(e, Expr::Var(_) | Expr::Field(..))
    }

    fn assignment(&mut self) -> PResult<Expr> {
        let lhs = self.ternary()?;
        match self.peek().clone() {
            Tok::Assign if Self::is_lvalue(&lhs) => {
                self.bump();
                let rhs = self.assignment()?;
                Ok(Expr::Assign(Box::new(lhs), None, Box::new(rhs)))
            }
            Tok::AssignOp(k) if Self::is_lvalue(&lhs) => {
                self.bump();
                let rhs = self.assignment()?;
                Ok(Expr::Assign(Box::new(lhs), Some(k), Box::new(rhs)))
            }
            _ => Ok(lhs),
        }
    }

    fn ternary(&mut self) -> PResult<Expr> {
        let c = self.binary(0)?;
        if self.eat(&Tok::Question) {
            let a = self.assignment()?;
            self.expect(Tok::Colon)?;
            let b = self.assignment()?;
            return Ok(Expr::Ternary(Box::new(c), Box::new(a), Box::new(b)));
        }
        Ok(c)
    }

    /// Binary operator table: (precedence, op). Higher binds tighter.
    fn binop_here(&self) -> Option<(u8, BinOp)> {
        Some(match self.peek() {
            Tok::OrOr => (1, BinOp::Or),
            Tok::AndAnd => (2, BinOp::And),
            Tok::Pipe => (3, BinOp::BitOr),
            Tok::Caret => (4, BinOp::BitXor),
            Tok::Amp => (5, BinOp::BitAnd),
            Tok::EqEq => (6, BinOp::Eq),
            Tok::Ne => (6, BinOp::Ne),
            Tok::StrEq => (6, BinOp::StrEq),
            Tok::StrNe => (6, BinOp::StrNe),
            Tok::Lt => (7, BinOp::Lt),
            Tok::Gt => (7, BinOp::Gt),
            Tok::Le => (7, BinOp::Le),
            Tok::Ge => (7, BinOp::Ge),
            Tok::Shl => (8, BinOp::Shl),
            Tok::Shr => (8, BinOp::Shr),
            Tok::At => (9, BinOp::Cat(None)),
            Tok::Ident(s) if s == "SPC" => (9, BinOp::Cat(Some(' '))),
            Tok::Ident(s) if s == "TAB" => (9, BinOp::Cat(Some('\t'))),
            Tok::Ident(s) if s == "NL" => (9, BinOp::Cat(Some('\n'))),
            Tok::Plus => (10, BinOp::Add),
            Tok::Minus => (10, BinOp::Sub),
            Tok::Star => (11, BinOp::Mul),
            Tok::Slash => (11, BinOp::Div),
            Tok::Percent => (11, BinOp::Mod),
            _ => return None,
        })
    }

    fn binary(&mut self, min_prec: u8) -> PResult<Expr> {
        let mut lhs = self.unary()?;
        while let Some((prec, op)) = self.binop_here() {
            if prec < min_prec {
                break;
            }
            self.bump();
            let rhs = self.binary(prec + 1)?;
            lhs = Expr::Bin(op, Box::new(lhs), Box::new(rhs));
        }
        Ok(lhs)
    }

    fn unary(&mut self) -> PResult<Expr> {
        match self.peek() {
            Tok::Minus => {
                self.bump();
                let e = self.unary()?;
                if let Expr::Num(n) = e {
                    return Ok(Expr::Num(-n));
                }
                Ok(Expr::Unary(UnOp::Neg, Box::new(e)))
            }
            Tok::Bang => {
                self.bump();
                Ok(Expr::Unary(UnOp::Not, Box::new(self.unary()?)))
            }
            Tok::Tilde => {
                self.bump();
                Ok(Expr::Unary(UnOp::BitNot, Box::new(self.unary()?)))
            }
            Tok::PlusPlus | Tok::MinusMinus => {
                let inc = self.bump() == Tok::PlusPlus;
                let t = self.unary()?;
                if !Self::is_lvalue(&t) {
                    return self.err("++/-- needs a variable");
                }
                Ok(Expr::IncDec { target: Box::new(t), inc, prefix: true })
            }
            _ => self.postfix(),
        }
    }

    fn index_list(&mut self) -> PResult<Vec<Expr>> {
        let mut idx = Vec::new();
        if self.eat(&Tok::LBracket) {
            loop {
                idx.push(self.expr()?);
                if !self.eat(&Tok::Comma) {
                    break;
                }
            }
            self.expect(Tok::RBracket)?;
        }
        Ok(idx)
    }

    fn args(&mut self) -> PResult<Vec<Expr>> {
        self.expect(Tok::LParen)?;
        let mut a = Vec::new();
        while self.peek() != &Tok::RParen {
            a.push(self.expr()?);
            if !self.eat(&Tok::Comma) {
                break;
            }
        }
        self.expect(Tok::RParen)?;
        Ok(a)
    }

    fn postfix(&mut self) -> PResult<Expr> {
        let mut e = self.primary()?;
        loop {
            match self.peek() {
                Tok::Dot => {
                    self.bump();
                    let name = self.ident()?;
                    if self.peek() == &Tok::LParen {
                        let a = self.args()?;
                        e = Expr::Method(Box::new(e), Rc::from(name.to_ascii_lowercase().as_str()), a);
                    } else {
                        let idx = self.index_list()?;
                        e = Expr::Field(Box::new(e), Rc::from(name.to_ascii_lowercase().as_str()), idx);
                    }
                }
                Tok::PlusPlus | Tok::MinusMinus if Self::is_lvalue(&e) => {
                    let inc = self.bump() == Tok::PlusPlus;
                    e = Expr::IncDec { target: Box::new(e), inc, prefix: false };
                }
                _ => break,
            }
        }
        Ok(e)
    }

    fn primary(&mut self) -> PResult<Expr> {
        let line = self.line();
        match self.bump() {
            Tok::Num(n) => Ok(Expr::Num(n)),
            Tok::Str(s) => Ok(Expr::Str(s)),
            Tok::Tag(s) => Ok(Expr::Tag(s)),
            Tok::Local(n) => {
                let index = self.index_list()?;
                Ok(Expr::Var(VarRef { global: false, name: Rc::from(n.to_ascii_lowercase().as_str()), index }))
            }
            Tok::Global(n) => {
                let index = self.index_list()?;
                Ok(Expr::Var(VarRef { global: true, name: Rc::from(n.to_ascii_lowercase().as_str()), index }))
            }
            Tok::LParen => {
                let e = self.expr()?;
                self.expect(Tok::RParen)?;
                Ok(e)
            }
            Tok::Ident(id) => {
                let l = id.to_ascii_lowercase();
                match l.as_str() {
                    "true" => return Ok(Expr::Num(1.0)),
                    "false" => return Ok(Expr::Num(0.0)),
                    "new" => {
                        self.pos -= 1;
                        return self.new_object(false);
                    }
                    _ => {}
                }
                if self.peek() == &Tok::LParen {
                    let a = self.args()?;
                    Ok(Expr::Call(Rc::from(l.as_str()), a))
                } else {
                    Ok(Expr::Ident(Rc::from(id.as_str())))
                }
            }
            t => Err(ParseError { line, msg: format!("unexpected token {:?} in expression", t) }),
        }
    }

    /// `new Class(name : parent, args...) { fields; children }`
    /// `datablock Class(name : parent) { fields }`
    fn new_object(&mut self, datablock: bool) -> PResult<Expr> {
        self.bump(); // new | datablock
        let class = if self.eat(&Tok::LParen) {
            let e = self.expr()?;
            self.expect(Tok::RParen)?;
            e
        } else {
            Expr::Ident(Rc::from(self.ident()?.as_str()))
        };
        let mut name = None;
        let mut parent = None;
        let mut args = Vec::new();
        if self.eat(&Tok::LParen) {
            if self.peek() != &Tok::RParen && self.peek() != &Tok::Colon && self.peek() != &Tok::Comma {
                name = Some(self.binary(0)?);
            }
            if self.eat(&Tok::Colon) {
                parent = Some(Rc::from(self.ident()?.as_str()));
            }
            while self.eat(&Tok::Comma) {
                args.push(self.expr()?);
            }
            self.expect(Tok::RParen)?;
        }
        if parent.is_none() && self.peek() == &Tok::Colon {
            self.bump();
            parent = Some(Rc::from(self.ident()?.as_str()));
        }
        let mut items = Vec::new();
        if self.eat(&Tok::LBrace) {
            while self.peek() != &Tok::RBrace {
                if self.at_eof() {
                    return self.err("unexpected end of file in object body");
                }
                if is_kw(self.peek(), "new") {
                    let c = self.new_object(false)?;
                    self.eat(&Tok::Semi);
                    items.push(ObjItem::Child(c));
                } else if is_kw(self.peek(), "datablock") && matches!(self.peek_at(1), Tok::Ident(_)) {
                    let c = self.new_object(true)?;
                    self.eat(&Tok::Semi);
                    items.push(ObjItem::Child(c));
                } else {
                    let fname = self.ident()?;
                    let idx = self.index_list()?;
                    self.expect(Tok::Assign)?;
                    let v = self.expr()?;
                    self.expect(Tok::Semi)?;
                    items.push(ObjItem::Field(Rc::from(fname.to_ascii_lowercase().as_str()), idx, v));
                }
            }
            self.expect(Tok::RBrace)?;
        }
        Ok(Expr::New(Box::new(NewObj { class, name, parent, args, items, datablock })))
    }
}

#[allow(dead_code)]
fn _unused(_: AssignKind) {}
