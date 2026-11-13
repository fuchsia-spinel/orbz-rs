use crate::lexer::AssignKind;
use std::rc::Rc;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BinOp {
    Add,
    Sub,
    Mul,
    Div,
    Mod,
    BitAnd,
    BitOr,
    BitXor,
    Shl,
    Shr,
    Lt,
    Gt,
    Le,
    Ge,
    Eq,
    Ne,
    StrEq,
    StrNe,
    And,
    Or,
    /// `@` (no separator), `SPC`, `TAB`, `NL`
    Cat(Option<char>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnOp {
    Neg,
    Not,
    BitNot,
}

#[derive(Debug, Clone)]
pub enum Expr {
    Num(f64),
    Str(Rc<str>),
    Tag(Rc<str>),
    /// bare word: `true`/`false` are folded to numbers by the parser; otherwise
    /// a string that may be used as an object name
    Ident(Rc<str>),
    Var(VarRef),
    Field(Box<Expr>, Rc<str>, Vec<Expr>),
    /// `name(args)` or `Ns::name(args)`
    Call(Rc<str>, Vec<Expr>),
    Method(Box<Expr>, Rc<str>, Vec<Expr>),
    Unary(UnOp, Box<Expr>),
    Bin(BinOp, Box<Expr>, Box<Expr>),
    Assign(Box<Expr>, Option<AssignKind>, Box<Expr>),
    IncDec { target: Box<Expr>, inc: bool, prefix: bool },
    Ternary(Box<Expr>, Box<Expr>, Box<Expr>),
    New(Box<NewObj>),
}

#[derive(Debug, Clone)]
pub struct VarRef {
    pub global: bool,
    pub name: Rc<str>,
    pub index: Vec<Expr>,
}

#[derive(Debug, Clone)]
pub struct NewObj {
    pub class: Expr,
    pub name: Option<Expr>,
    pub parent: Option<Rc<str>>,
    pub args: Vec<Expr>,
    pub items: Vec<ObjItem>,
    pub datablock: bool,
}

#[derive(Debug, Clone)]
pub enum ObjItem {
    Field(Rc<str>, Vec<Expr>, Expr),
    Child(Expr),
}

#[derive(Debug, Clone)]
pub struct SwitchCase {
    pub labels: Vec<Expr>,
    pub body: Vec<Stmt>,
}

#[derive(Debug)]
pub struct FuncDef {
    /// namespace (lower-case) or empty for global functions
    pub ns: String,
    pub name: String,
    pub params: Vec<String>,
    pub body: Vec<Stmt>,
    pub file: Rc<str>,
    pub line: u32,
}

#[derive(Debug, Clone)]
pub enum Stmt {
    Expr(Expr),
    If(Expr, Vec<Stmt>, Vec<Stmt>),
    While(Expr, Vec<Stmt>),
    For(Option<Expr>, Option<Expr>, Option<Expr>, Vec<Stmt>),
    Switch { string: bool, subject: Expr, cases: Vec<SwitchCase>, default: Option<Vec<Stmt>> },
    Return(Option<Expr>),
    Break,
    Continue,
    Function(Rc<FuncDef>),
    Package(Rc<str>, Vec<Rc<FuncDef>>),
}
