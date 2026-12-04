//! A small calculator: recursive-descent over f64.
//!
//! Grammar (loosest first): `+ -`, `* / × ÷ x mod`, unary `-`, `^ **`
//! (right-assoc), postfix `%` and `!`, then atoms: numbers (`1,234.5`, `1e3`,
//! `.5`), `( )`, constants `pi π e tau`, and functions (`sqrt(2)`, `sin 30`...).
//! `a% of b` and implicit multiplication (`2pi`, `3(4+1)`) work.
//! Trig functions take radians; `deg(x)` and `rad(x)` convert.

#[derive(Debug, Clone, PartialEq)]
enum Tok {
    Num(f64),
    Ident(String),
    Op(char),
    LParen,
    RParen,
}

fn tokenize(s: &str) -> Option<Vec<Tok>> {
    let chars: Vec<char> = s.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c.is_whitespace() {
            i += 1;
        } else if c.is_ascii_digit()
            || (c == '.' && chars.get(i + 1).is_some_and(|d| d.is_ascii_digit()))
        {
            let start = i;
            let mut text = String::new();
            while i < chars.len() {
                let d = chars[i];
                if d.is_ascii_digit() || d == '.' {
                    text.push(d);
                    i += 1;
                } else if d == ',' && chars.get(i + 1).is_some_and(|n| n.is_ascii_digit())
                    // thousands separator: exactly three digits follow
                    && chars[i + 1..].iter().take_while(|n| n.is_ascii_digit()).count() == 3
                {
                    i += 1;
                } else if (d == 'e' || d == 'E')
                    && i > start
                    && (chars.get(i + 1).is_some_and(|n| n.is_ascii_digit())
                        || (matches!(chars.get(i + 1), Some('+' | '-'))
                            && chars.get(i + 2).is_some_and(|n| n.is_ascii_digit())))
                {
                    text.push('e');
                    text.push(chars[i + 1]);
                    i += 2;
                } else {
                    break;
                }
            }
            out.push(Tok::Num(text.parse().ok()?));
        } else if c.is_alphabetic() {
            let mut id = String::new();
            while i < chars.len() && chars[i].is_alphabetic() {
                id.push(chars[i]);
                i += 1;
            }
            out.push(Tok::Ident(id.to_lowercase()));
        } else {
            i += 1;
            out.push(match c {
                '(' => Tok::LParen,
                ')' => Tok::RParen,
                '*' if chars.get(i) == Some(&'*') => {
                    i += 1;
                    Tok::Op('^')
                }
                '×' | '·' => Tok::Op('*'),
                '÷' => Tok::Op('/'),
                '−' => Tok::Op('-'),
                '+' | '-' | '*' | '/' | '^' | '%' | '!' => Tok::Op(c),
                _ => return None,
            });
        }
    }
    Some(out)
}

struct Parser {
    toks: Vec<Tok>,
    pos: usize,
    /// Saw an operator, function or constant (a bare number isn't an "answer").
    computed: bool,
}

const FUNCS: &[&str] = &[
    "sqrt", "cbrt", "sin", "cos", "tan", "asin", "acos", "atan", "sinh", "cosh", "tanh", "ln",
    "log", "lg", "log2", "exp", "abs", "round", "floor", "ceil", "deg", "rad",
];

impl Parser {
    fn peek(&self) -> Option<&Tok> {
        self.toks.get(self.pos)
    }
    fn next(&mut self) -> Option<Tok> {
        let t = self.toks.get(self.pos).cloned();
        self.pos += 1;
        t
    }
    fn is_op(&self, c: char) -> bool {
        self.peek() == Some(&Tok::Op(c))
    }
    fn is_ident(&self, s: &str) -> bool {
        matches!(self.peek(), Some(Tok::Ident(i)) if i == s)
    }

    fn expr(&mut self) -> Option<f64> {
        let mut v = self.term()?;
        loop {
            if self.is_op('+') {
                self.pos += 1;
                self.computed = true;
                v += self.term()?;
            } else if self.is_op('-') {
                self.pos += 1;
                self.computed = true;
                v -= self.term()?;
            } else {
                return Some(v);
            }
        }
    }

    fn term(&mut self) -> Option<f64> {
        let mut v = self.unary()?;
        loop {
            if self.is_op('*') || self.is_ident("x") {
                self.pos += 1;
                self.computed = true;
                v *= self.unary()?;
            } else if self.is_op('/') {
                self.pos += 1;
                self.computed = true;
                let d = self.unary()?;
                v /= d;
            } else if self.is_ident("mod") {
                self.pos += 1;
                self.computed = true;
                let d = self.unary()?;
                v = v.rem_euclid(d);
            } else if self.is_ident("of") {
                // "20% of 150"
                self.pos += 1;
                self.computed = true;
                v *= self.unary()?;
            } else if matches!(self.peek(), Some(Tok::Num(_) | Tok::LParen))
                || matches!(self.peek(), Some(Tok::Ident(i)) if is_atom_ident(i))
            {
                // Implicit multiplication: 2pi, 3(4+1), 2 sqrt(9)
                self.computed = true;
                v *= self.unary()?;
            } else {
                return Some(v);
            }
        }
    }

    fn unary(&mut self) -> Option<f64> {
        if self.is_op('-') {
            self.pos += 1;
            return Some(-self.unary()?);
        }
        if self.is_op('+') {
            self.pos += 1;
            return self.unary();
        }
        self.power()
    }

    fn power(&mut self) -> Option<f64> {
        let base = self.postfix()?;
        if self.is_op('^') {
            self.pos += 1;
            self.computed = true;
            let exp = self.unary()?; // right-assoc, allows 2^-1
            return Some(base.powf(exp));
        }
        Some(base)
    }

    fn postfix(&mut self) -> Option<f64> {
        let mut v = self.atom()?;
        loop {
            if self.is_op('%') {
                self.pos += 1;
                self.computed = true;
                v /= 100.0;
            } else if self.is_op('!') {
                self.pos += 1;
                self.computed = true;
                if v < 0.0 || v.fract() != 0.0 || v > 170.0 {
                    return None;
                }
                v = (1..=v as u64).map(|n| n as f64).product();
            } else {
                return Some(v);
            }
        }
    }

    fn atom(&mut self) -> Option<f64> {
        match self.next()? {
            Tok::Num(n) => Some(n),
            Tok::LParen => {
                let v = self.expr()?;
                // Tolerate a missing final ")" while typing.
                if self.peek() == Some(&Tok::RParen) {
                    self.pos += 1;
                }
                Some(v)
            }
            Tok::Ident(id) => {
                self.computed = true;
                match id.as_str() {
                    "pi" | "π" => Some(std::f64::consts::PI),
                    "tau" | "τ" => Some(std::f64::consts::TAU),
                    "e" => Some(std::f64::consts::E),
                    f if FUNCS.contains(&f) => {
                        let a = self.postfix_or_power()?;
                        Some(match f {
                            "sqrt" => a.sqrt(),
                            "cbrt" => a.cbrt(),
                            "sin" => a.sin(),
                            "cos" => a.cos(),
                            "tan" => a.tan(),
                            "asin" => a.asin(),
                            "acos" => a.acos(),
                            "atan" => a.atan(),
                            "sinh" => a.sinh(),
                            "cosh" => a.cosh(),
                            "tanh" => a.tanh(),
                            "ln" => a.ln(),
                            "log" | "lg" => a.log10(),
                            "log2" => a.log2(),
                            "exp" => a.exp(),
                            "abs" => a.abs(),
                            "round" => a.round(),
                            "floor" => a.floor(),
                            "ceil" => a.ceil(),
                            "deg" => a.to_degrees(),
                            "rad" => a.to_radians(),
                            _ => return None,
                        })
                    }
                    _ => None,
                }
            }
            _ => None,
        }
    }

    /// A function argument: `sqrt(2)`, `sqrt 2`, `sin -1`.
    fn postfix_or_power(&mut self) -> Option<f64> {
        self.unary()
    }
}

fn is_atom_ident(i: &str) -> bool {
    matches!(i, "pi" | "π" | "tau" | "τ" | "e") || FUNCS.contains(&i)
}

/// Evaluate `s` if it is a calculation (not a lone number, not a word).
pub fn eval(s: &str) -> Option<f64> {
    let s = s.trim().trim_end_matches('=').trim();
    if s.is_empty() || !s.chars().any(|c| c.is_ascii_digit()) {
        return None;
    }
    let toks = tokenize(s)?;
    let mut p = Parser {
        toks,
        pos: 0,
        computed: false,
    };
    let v = p.expr()?;
    if p.pos != p.toks.len() || !p.computed || !v.is_finite() {
        return None;
    }
    Some(v)
}

/// Plain number text for copying: up to 12 significant digits, no grouping.
pub fn plain(v: f64) -> String {
    plain_n(v, 12)
}

/// Plain number text with at most `sig` significant digits.
pub fn plain_n(v: f64, sig: i32) -> String {
    if v == 0.0 {
        return "0".into();
    }
    let a = v.abs();
    if !(1e-9..1e15).contains(&a) {
        let s = format!("{v:.6e}");
        // 1.230000e5 → 1.23e5
        if let Some((m, e)) = s.split_once('e') {
            let m = m.trim_end_matches('0').trim_end_matches('.');
            return format!("{m}e{e}");
        }
        return s;
    }
    let digits = sig - (a.log10().floor() as i32 + 1);
    let s = format!("{:.*}", digits.clamp(0, 15) as usize, v);
    let s = if s.contains('.') {
        s.trim_end_matches('0').trim_end_matches('.').to_owned()
    } else {
        s
    };
    if s == "-0" { "0".into() } else { s }
}

/// Display text: `plain` with thousands separators in the integer part.
pub fn pretty(v: f64) -> String {
    pretty_n(v, 12)
}

/// `plain_n` with thousands separators.
pub fn pretty_n(v: f64, sig: i32) -> String {
    let p = plain_n(v, sig);
    if p.contains('e') {
        return p;
    }
    let (sign, rest) = match p.strip_prefix('-') {
        Some(r) => ("-", r),
        None => ("", p.as_str()),
    };
    let (int, frac) = match rest.split_once('.') {
        Some((i, f)) => (i, Some(f)),
        None => (rest, None),
    };
    let mut grouped = String::new();
    for (i, c) in int.chars().enumerate() {
        if i > 0 && (int.len() - i) % 3 == 0 {
            grouped.push(',');
        }
        grouped.push(c);
    }
    match frac {
        Some(f) => format!("{sign}{grouped}.{f}"),
        None => format!("{sign}{grouped}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(s: &str, want: f64) {
        let got = eval(s).unwrap_or_else(|| panic!("{s:?} didn't evaluate"));
        assert!((got - want).abs() < 1e-9, "{s:?} = {got}, want {want}");
    }

    #[test]
    fn arithmetic() {
        close("1+2*3", 7.0);
        close("(1+2)*3", 9.0);
        close("2^3^2", 512.0);
        close("-2^2", -4.0);
        close("2^-1", 0.5);
        close("10 / 4", 2.5);
        close("7 mod 3", 1.0);
        close("6 x 7", 42.0);
        close("6 × 7", 42.0);
        close("1,234 + 1", 1235.0);
        close("1.5e3 * 2", 3000.0);
        close("5!", 120.0);
        close("(1+2", 3.0);
        close("1+2 =", 3.0);
    }

    #[test]
    fn percent_functions_constants() {
        close("20% of 150", 30.0);
        close("50%", 0.5);
        close("2pi", std::f64::consts::TAU);
        close("sqrt(16) + 1", 5.0);
        close("sqrt 16", 4.0);
        close("3(4+1)", 15.0);
        close("log(1000)", 3.0);
        close("deg(pi/2)", 90.0);
    }

    #[test]
    fn not_answers() {
        for s in [
            "",
            "42",
            "1password",
            "safari",
            "e",
            "pi",
            "3d",
            "1 + ",
            "hello 2",
            "2 to 3",
        ] {
            assert_eq!(eval(s), None, "{s:?} should not evaluate");
        }
    }

    #[test]
    fn formatting() {
        assert_eq!(plain(0.1 + 0.2), "0.3");
        assert_eq!(plain(1234567.0), "1234567");
        assert_eq!(pretty(1234567.25), "1,234,567.25");
        assert_eq!(pretty(-1234.0), "-1,234");
        assert_eq!(plain(1e20), "1e20");
        assert_eq!(plain(2.0 / 3.0), "0.666666666667");
    }
}
