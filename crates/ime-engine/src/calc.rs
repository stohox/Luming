//! Tiny `v`-prefixed calculator (`v1+2*3`), dependency-free and fully offline.

/// Calc mode starts only after `v` followed by a digit, so normal pinyin
/// syllables and candidate digit selection are never hijacked.
pub fn is_calc_input(raw: &str) -> bool {
    let bytes = raw.as_bytes();
    bytes.len() >= 2 && bytes[0] == b'v' && bytes[1].is_ascii_digit()
}

pub fn is_calc_char(c: char) -> bool {
    c.is_ascii_digit() || matches!(c, '+' | '-' | '*' | '/' | '%' | '.' | '(' | ')')
}

/// `(result, expression)` display strings; result is `None` while incomplete.
pub fn evaluate_input(raw: &str) -> (Option<String>, String) {
    let expr = &raw[1..];
    (eval(expr).map(format_number), expr.to_string())
}

fn format_number(v: f64) -> String {
    if !v.is_finite() {
        return "错误".to_string();
    }
    if v.abs() < 1e15 && (v - v.round()).abs() < 1e-9 {
        return format!("{}", v.round() as i64);
    }
    let s = format!("{v:.10}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    s.to_string()
}

fn eval(expr: &str) -> Option<f64> {
    let mut parser = Parser {
        bytes: expr.as_bytes(),
        pos: 0,
    };
    let value = parser.expr()?;
    parser.skip_spaces();
    if parser.pos == parser.bytes.len() && value.is_finite() {
        Some(value)
    } else {
        None
    }
}

struct Parser<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl Parser<'_> {
    fn skip_spaces(&mut self) {
        while self.pos < self.bytes.len() && self.bytes[self.pos].is_ascii_whitespace() {
            self.pos += 1;
        }
    }

    fn peek(&mut self) -> Option<u8> {
        self.skip_spaces();
        self.bytes.get(self.pos).copied()
    }

    fn eat(&mut self, b: u8) -> bool {
        if self.peek() == Some(b) {
            self.pos += 1;
            true
        } else {
            false
        }
    }

    fn expr(&mut self) -> Option<f64> {
        let mut value = self.term()?;
        loop {
            if self.eat(b'+') {
                value += self.term()?;
            } else if self.eat(b'-') {
                value -= self.term()?;
            } else {
                return Some(value);
            }
        }
    }

    fn term(&mut self) -> Option<f64> {
        let mut value = self.factor()?;
        loop {
            if self.eat(b'*') {
                value *= self.factor()?;
            } else if self.eat(b'/') {
                let rhs = self.factor()?;
                if rhs.abs() < f64::EPSILON {
                    return None;
                }
                value /= rhs;
            } else if self.eat(b'%') {
                let rhs = self.factor()?;
                if rhs.abs() < f64::EPSILON {
                    return None;
                }
                value %= rhs;
            } else {
                return Some(value);
            }
        }
    }

    fn factor(&mut self) -> Option<f64> {
        if self.eat(b'-') {
            return Some(-self.factor()?);
        }
        if self.eat(b'+') {
            return self.factor();
        }
        if self.eat(b'(') {
            let value = self.expr()?;
            if self.eat(b')') {
                return Some(value);
            }
            return None;
        }
        self.number()
    }

    fn number(&mut self) -> Option<f64> {
        self.skip_spaces();
        let start = self.pos;
        while self.pos < self.bytes.len() && self.bytes[self.pos].is_ascii_digit() {
            self.pos += 1;
        }
        if self.pos < self.bytes.len() && self.bytes[self.pos] == b'.' {
            self.pos += 1;
            while self.pos < self.bytes.len() && self.bytes[self.pos].is_ascii_digit() {
                self.pos += 1;
            }
        }
        if start == self.pos {
            return None;
        }
        std::str::from_utf8(&self.bytes[start..self.pos])
            .ok()?
            .parse::<f64>()
            .ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn evaluates_precedence_parentheses_and_decimals() {
        assert_eq!(eval("1+2*3"), Some(7.0));
        assert_eq!(eval("(1+2)*3"), Some(9.0));
        assert_eq!(eval("10/4"), Some(2.5));
        assert_eq!(eval("-3+5"), Some(2.0));
        assert_eq!(eval("10%3"), Some(1.0));
        assert_eq!(eval("1/0"), None);
        assert_eq!(eval("1+"), None);
        assert_eq!(format_number(0.1 + 0.2), "0.3");
        assert_eq!(format_number(7.0), "7");
        assert!(is_calc_input("v1+2"));
        assert!(!is_calc_input("v"));
        assert!(!is_calc_input("nihao"));
    }
}
