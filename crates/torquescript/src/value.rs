use std::rc::Rc;

/// A TorqueScript value. Everything is conceptually a string; numbers are kept
/// as `f64` so arithmetic does not round-trip through text.
#[derive(Clone, Debug)]
pub enum Value {
    Str(Rc<str>),
    Num(f64),
}

impl Default for Value {
    fn default() -> Self {
        Value::Str(Rc::from(""))
    }
}

impl From<&str> for Value {
    fn from(s: &str) -> Self {
        Value::Str(Rc::from(s))
    }
}
impl From<String> for Value {
    fn from(s: String) -> Self {
        Value::Str(Rc::from(s.as_str()))
    }
}
impl From<f64> for Value {
    fn from(n: f64) -> Self {
        Value::Num(n)
    }
}
impl From<i64> for Value {
    fn from(n: i64) -> Self {
        Value::Num(n as f64)
    }
}
impl From<u32> for Value {
    fn from(n: u32) -> Self {
        Value::Num(n as f64)
    }
}
impl From<i32> for Value {
    fn from(n: i32) -> Self {
        Value::Num(n as f64)
    }
}
impl From<usize> for Value {
    fn from(n: usize) -> Self {
        Value::Num(n as f64)
    }
}
impl From<bool> for Value {
    fn from(b: bool) -> Self {
        Value::Num(if b { 1.0 } else { 0.0 })
    }
}

impl Value {
    pub fn empty() -> Value {
        Value::default()
    }
    pub fn as_string(&self) -> String {
        match self {
            Value::Str(s) => s.to_string(),
            Value::Num(n) => fmt_num(*n),
        }
    }
    pub fn as_rc(&self) -> Rc<str> {
        match self {
            Value::Str(s) => s.clone(),
            Value::Num(n) => Rc::from(fmt_num(*n).as_str()),
        }
    }
    pub fn as_num(&self) -> f64 {
        match self {
            Value::Num(n) => *n,
            Value::Str(s) => str_to_num(s),
        }
    }
    pub fn as_int(&self) -> i64 {
        let n = self.as_num();
        if n.is_nan() {
            0
        } else {
            n as i64
        }
    }
    pub fn as_bool(&self) -> bool {
        self.as_num() != 0.0
    }
    pub fn is_empty_str(&self) -> bool {
        matches!(self, Value::Str(s) if s.is_empty())
    }
}

/// `atof`-style prefix parse: leading whitespace, optional sign, digits,
/// optional fraction and exponent. Anything else yields 0.
pub fn str_to_num(s: &str) -> f64 {
    let b = s.as_bytes();
    let mut i = 0;
    while i < b.len() && (b[i] == b' ' || b[i] == b'\t' || b[i] == b'\n' || b[i] == b'\r') {
        i += 1;
    }
    let st = i;
    if i < b.len() && (b[i] == b'-' || b[i] == b'+') {
        i += 1;
    }
    let ds = i;
    while i < b.len() && b[i].is_ascii_digit() {
        i += 1;
    }
    let mut digits = i - ds;
    if i < b.len() && b[i] == b'.' {
        let save = i;
        i += 1;
        let fs = i;
        while i < b.len() && b[i].is_ascii_digit() {
            i += 1;
        }
        digits += i - fs;
        if i == fs && digits == 0 {
            i = save;
        }
    }
    if digits == 0 {
        return 0.0;
    }
    if i < b.len() && (b[i] == b'e' || b[i] == b'E') {
        let mut j = i + 1;
        if j < b.len() && (b[j] == b'+' || b[j] == b'-') {
            j += 1;
        }
        if j < b.len() && b[j].is_ascii_digit() {
            while j < b.len() && b[j].is_ascii_digit() {
                j += 1;
            }
            i = j;
        }
    }
    s[st..i].parse::<f64>().unwrap_or(0.0)
}

/// Format like the engine does: integral values as integers, otherwise `%g`
/// (6 significant digits).
pub fn fmt_num(n: f64) -> String {
    if n.is_nan() {
        return "nan".into();
    }
    if n.is_infinite() {
        return if n > 0.0 { "inf".into() } else { "-inf".into() };
    }
    if n.fract() == 0.0 && n.abs() < 1.0e10 {
        return format!("{}", n as i64);
    }
    fmt_g(n, 6)
}

pub fn fmt_g(n: f64, prec: usize) -> String {
    if n == 0.0 {
        return "0".into();
    }
    let e = format!("{:.*e}", prec - 1, n);
    let (mant, exp) = e.split_once('e').unwrap();
    let exp: i32 = exp.parse().unwrap();
    if exp < -4 || exp >= prec as i32 {
        let mut m = mant.to_string();
        if m.contains('.') {
            while m.ends_with('0') {
                m.pop();
            }
            if m.ends_with('.') {
                m.pop();
            }
        }
        format!("{}e{}{:02}", m, if exp < 0 { '-' } else { '+' }, exp.abs())
    } else {
        let decimals = (prec as i32 - 1 - exp).max(0) as usize;
        let mut s = format!("{:.*}", decimals, n);
        if s.contains('.') {
            while s.ends_with('0') {
                s.pop();
            }
            if s.ends_with('.') {
                s.pop();
            }
        }
        s
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn numbers() {
        assert_eq!(fmt_num(5.0), "5");
        assert_eq!(fmt_num(2.5), "2.5");
        assert_eq!(fmt_num(3.14159265), "3.14159");
        assert_eq!(fmt_num(1234567.5), "1.23457e+06");
        assert_eq!(fmt_num(0.0001), "0.0001");
        assert_eq!(fmt_num(0.00001), "1e-05");
        assert_eq!(str_to_num("  -12.5abc"), -12.5);
        assert_eq!(str_to_num("abc"), 0.0);
        assert_eq!(str_to_num("1e3"), 1000.0);
        assert_eq!(str_to_num(".5"), 0.5);
        assert_eq!(str_to_num("-"), 0.0);
    }
}
