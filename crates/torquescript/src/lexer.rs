//! TorqueScript lexer.
//!
//! Notes on the language (as implemented by the Torque Game Engine 1.x scanner):
//! * identifiers, variables and namespaces are case-insensitive (we preserve the
//!   spelling in tokens and lower-case at lookup time),
//! * `%name` is a local variable, `$name` a global, both may contain `::`,
//! * `"..."` is a string with escapes, `'...'` is a tagged string,
//! * `SPC`, `TAB`, `NL` are word-operators that concatenate with a separator.

use std::rc::Rc;

#[derive(Debug, Clone, PartialEq)]
pub enum Tok {
    Ident(String),
    Local(String),
    Global(String),
    Num(f64),
    Str(Rc<str>),
    Tag(Rc<str>),
    // punctuation
    LParen,
    RParen,
    LBrace,
    RBrace,
    LBracket,
    RBracket,
    Semi,
    Comma,
    Dot,
    Colon,
    Question,
    // operators
    Plus,
    Minus,
    Star,
    Slash,
    Percent,
    Amp,
    Pipe,
    Caret,
    Tilde,
    Bang,
    Lt,
    Gt,
    Le,
    Ge,
    EqEq,
    Ne,
    AndAnd,
    OrOr,
    Shl,
    Shr,
    StrEq,
    StrNe,
    At,
    Assign,
    AssignOp(AssignKind),
    PlusPlus,
    MinusMinus,
    Eof,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AssignKind {
    Add,
    Sub,
    Mul,
    Div,
    Mod,
    And,
    Or,
    Xor,
    Shl,
    Shr,
    Cat,
}

#[derive(Debug, Clone)]
pub struct Token {
    pub tok: Tok,
    pub line: u32,
}

pub struct LexError {
    pub line: u32,
    pub msg: String,
}

pub fn lex(src: &str) -> Result<Vec<Token>, LexError> {
    let b: Vec<char> = src.chars().collect();
    let mut i = 0usize;
    let mut line = 1u32;
    let mut out: Vec<Token> = Vec::new();
    macro_rules! push {
        ($t:expr) => {
            out.push(Token { tok: $t, line })
        };
    }
    while i < b.len() {
        let c = b[i];
        match c {
            '\n' => {
                line += 1;
                i += 1;
            }
            ' ' | '\t' | '\r' | '\u{feff}' => i += 1,
            '/' if i + 1 < b.len() && b[i + 1] == '/' => {
                while i < b.len() && b[i] != '\n' {
                    i += 1;
                }
            }
            '/' if i + 1 < b.len() && b[i + 1] == '*' => {
                i += 2;
                while i + 1 < b.len() && !(b[i] == '*' && b[i + 1] == '/') {
                    if b[i] == '\n' {
                        line += 1;
                    }
                    i += 1;
                }
                i += 2;
            }
            '"' | '\'' => {
                let quote = c;
                i += 1;
                let mut s = String::new();
                let start_line = line;
                loop {
                    if i >= b.len() {
                        return Err(LexError { line: start_line, msg: "unterminated string".into() });
                    }
                    let ch = b[i];
                    if ch == quote {
                        i += 1;
                        break;
                    }
                    if ch == '\n' {
                        line += 1;
                    }
                    if ch == '\\' && i + 1 < b.len() {
                        i += 1;
                        let e = b[i];
                        i += 1;
                        match e {
                            'n' => s.push('\n'),
                            'r' => s.push('\r'),
                            't' => s.push('\t'),
                            '\\' => s.push('\\'),
                            '"' => s.push('"'),
                            '\'' => s.push('\''),
                            'x' => {
                                let mut v = 0u32;
                                let mut n = 0;
                                while n < 2 && i < b.len() && b[i].is_ascii_hexdigit() {
                                    v = v * 16 + b[i].to_digit(16).unwrap();
                                    i += 1;
                                    n += 1;
                                }
                                s.push(char::from_u32(v).unwrap_or('?'));
                            }
                            'c' => {
                                // colour escapes: \cr \cp \co \c0..\c9
                                if i < b.len() {
                                    let k = b[i];
                                    i += 1;
                                    s.push(match k {
                                        'r' => '\u{0f}',
                                        'p' => '\u{10}',
                                        'o' => '\u{11}',
                                        d if d.is_ascii_digit() => char::from_u32(1 + d.to_digit(10).unwrap()).unwrap(),
                                        other => other,
                                    });
                                }
                            }
                            other => s.push(other),
                        }
                        continue;
                    }
                    s.push(ch);
                    i += 1;
                }
                if quote == '"' {
                    push!(Tok::Str(Rc::from(s.as_str())));
                } else {
                    push!(Tok::Tag(Rc::from(s.as_str())));
                }
            }
            '%' | '$' if i + 1 < b.len() && (b[i + 1].is_alphabetic() || b[i + 1] == '_') => {
                let sigil = c;
                i += 1;
                let st = i;
                while i < b.len() {
                    if b[i].is_alphanumeric() || b[i] == '_' {
                        i += 1;
                    } else if b[i] == ':' && i + 2 < b.len() && b[i + 1] == ':' {
                        // `::` (and, as found in the shipped scripts, longer colon runs) inside a name
                        let mut j = i;
                        while j < b.len() && b[j] == ':' {
                            j += 1;
                        }
                        if j < b.len() && (b[j].is_alphanumeric() || b[j] == '_') {
                            i = j;
                        } else {
                            break;
                        }
                    } else {
                        break;
                    }
                }
                let name: String = b[st..i].iter().collect();
                if sigil == '%' {
                    push!(Tok::Local(name));
                } else {
                    push!(Tok::Global(name));
                }
            }
            c if c.is_ascii_digit() || (c == '.' && i + 1 < b.len() && b[i + 1].is_ascii_digit()) => {
                let st = i;
                if c == '0' && i + 1 < b.len() && (b[i + 1] == 'x' || b[i + 1] == 'X') {
                    i += 2;
                    let hs = i;
                    while i < b.len() && b[i].is_ascii_hexdigit() {
                        i += 1;
                    }
                    let h: String = b[hs..i].iter().collect();
                    push!(Tok::Num(u64::from_str_radix(&h, 16).unwrap_or(0) as f64));
                } else {
                    while i < b.len() && b[i].is_ascii_digit() {
                        i += 1;
                    }
                    if i < b.len() && b[i] == '.' && i + 1 < b.len() && b[i + 1].is_ascii_digit() {
                        i += 1;
                        while i < b.len() && b[i].is_ascii_digit() {
                            i += 1;
                        }
                    } else if i < b.len() && b[i] == '.' && !(i + 1 < b.len() && (b[i + 1].is_alphabetic() || b[i + 1] == '_')) {
                        i += 1; // "5." style literal
                    }
                    if i < b.len() && (b[i] == 'e' || b[i] == 'E') {
                        let mut j = i + 1;
                        if j < b.len() && (b[j] == '+' || b[j] == '-') {
                            j += 1;
                        }
                        if j < b.len() && b[j].is_ascii_digit() {
                            while j < b.len() && b[j].is_ascii_digit() {
                                j += 1;
                            }
                            i = j;
                        }
                    }
                    let t: String = b[st..i].iter().collect();
                    push!(Tok::Num(t.parse::<f64>().unwrap_or(0.0)));
                }
            }
            c if c.is_alphabetic() || c == '_' => {
                let st = i;
                while i < b.len() {
                    if b[i].is_alphanumeric() || b[i] == '_' {
                        i += 1;
                    } else if b[i] == ':' && i + 2 < b.len() && b[i + 1] == ':' && (b[i + 2].is_alphanumeric() || b[i + 2] == '_') {
                        i += 2;
                    } else {
                        break;
                    }
                }
                let mut name: String = b[st..i].iter().collect();
                // `switch$`
                if name.eq_ignore_ascii_case("switch") && i < b.len() && b[i] == '$' {
                    i += 1;
                    name.push('$');
                }
                push!(Tok::Ident(name));
            }
            _ => {
                let two: String = b[i..(i + 2).min(b.len())].iter().collect();
                let three: String = b[i..(i + 3).min(b.len())].iter().collect();
                let (tok, n) = match three.as_str() {
                    "<<=" => (Tok::AssignOp(AssignKind::Shl), 3),
                    ">>=" => (Tok::AssignOp(AssignKind::Shr), 3),
                    "!$=" => (Tok::StrNe, 3),
                    _ => match two.as_str() {
                        "==" => (Tok::EqEq, 2),
                        "!=" => (Tok::Ne, 2),
                        "<=" => (Tok::Le, 2),
                        ">=" => (Tok::Ge, 2),
                        "&&" => (Tok::AndAnd, 2),
                        "||" => (Tok::OrOr, 2),
                        "<<" => (Tok::Shl, 2),
                        ">>" => (Tok::Shr, 2),
                        "$=" => (Tok::StrEq, 2),
                        "++" => (Tok::PlusPlus, 2),
                        "--" => (Tok::MinusMinus, 2),
                        "+=" => (Tok::AssignOp(AssignKind::Add), 2),
                        "-=" => (Tok::AssignOp(AssignKind::Sub), 2),
                        "*=" => (Tok::AssignOp(AssignKind::Mul), 2),
                        "/=" => (Tok::AssignOp(AssignKind::Div), 2),
                        "%=" => (Tok::AssignOp(AssignKind::Mod), 2),
                        "&=" => (Tok::AssignOp(AssignKind::And), 2),
                        "|=" => (Tok::AssignOp(AssignKind::Or), 2),
                        "^=" => (Tok::AssignOp(AssignKind::Xor), 2),
                        "@=" => (Tok::AssignOp(AssignKind::Cat), 2),
                        _ => match c {
                            '(' => (Tok::LParen, 1),
                            ')' => (Tok::RParen, 1),
                            '{' => (Tok::LBrace, 1),
                            '}' => (Tok::RBrace, 1),
                            '[' => (Tok::LBracket, 1),
                            ']' => (Tok::RBracket, 1),
                            ';' => (Tok::Semi, 1),
                            ',' => (Tok::Comma, 1),
                            '.' => (Tok::Dot, 1),
                            ':' => (Tok::Colon, 1),
                            '?' => (Tok::Question, 1),
                            '+' => (Tok::Plus, 1),
                            '-' => (Tok::Minus, 1),
                            '*' => (Tok::Star, 1),
                            '/' => (Tok::Slash, 1),
                            '%' => (Tok::Percent, 1),
                            '&' => (Tok::Amp, 1),
                            '|' => (Tok::Pipe, 1),
                            '^' => (Tok::Caret, 1),
                            '~' => (Tok::Tilde, 1),
                            '!' => (Tok::Bang, 1),
                            '<' => (Tok::Lt, 1),
                            '>' => (Tok::Gt, 1),
                            '@' => (Tok::At, 1),
                            '=' => (Tok::Assign, 1),
                            other => {
                                return Err(LexError { line, msg: format!("unexpected character '{}'", other) });
                            }
                        },
                    },
                };
                push!(tok);
                i += n;
            }
        }
    }
    out.push(Token { tok: Tok::Eof, line });
    Ok(out)
}
