//! Evaluador matemático de una sola pasada (descenso recursivo, sin AST ni asignaciones).
//!
//! Gramática (de menor a mayor precedencia):
//! `expr := term (('+'|'-') term)*`, `term := unary (('*'|'/') unary)*`,
//! `unary := ('-'|'+') unary | power`, `power := atom ('^' unary)?` (asociativo a la derecha),
//! `atom := número | ident | ident '(' args ')' | '(' expr ')'`.

use std::fmt;

/// Proporción áurea.
pub const PHI: f64 = 1.618_033_988_749_895;

/// Error de evaluación con posición (byte, base 0) dentro de la expresión.
#[derive(Debug, Clone, PartialEq)]
pub struct ExprError {
    pub pos: usize,
    pub msg: String,
}

impl fmt::Display for ExprError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.msg)
    }
}

/// Nombres reservados (constantes y funciones) que no pueden redefinirse con `let`.
pub const RESERVED: &[&str] = &[
    "w", "h", "pi", "tau", "phi", "sin", "cos", "tan", "sqrt", "abs", "min", "max", "rad", "deg",
    "px", "py",
];

/// Evalúa `src` resolviendo identificadores libres con `lookup`.
pub fn eval(src: &str, lookup: &dyn Fn(&str) -> Option<f64>) -> Result<f64, ExprError> {
    let mut p = Parser {
        s: src.as_bytes(),
        src,
        i: 0,
        lookup,
    };
    let v = p.expr()?;
    if p.peek().is_some() {
        return Err(p.err("unexpected character"));
    }
    Ok(v)
}

struct Parser<'a> {
    s: &'a [u8],
    src: &'a str,
    i: usize,
    lookup: &'a dyn Fn(&str) -> Option<f64>,
}

impl Parser<'_> {
    fn err(&self, m: &str) -> ExprError {
        ExprError {
            pos: self.i,
            msg: m.to_string(),
        }
    }

    fn peek(&mut self) -> Option<u8> {
        while self.i < self.s.len() && self.s[self.i].is_ascii_whitespace() {
            self.i += 1;
        }
        self.s.get(self.i).copied()
    }

    fn expr(&mut self) -> Result<f64, ExprError> {
        let mut v = self.term()?;
        loop {
            match self.peek() {
                Some(b'+') => {
                    self.i += 1;
                    v += self.term()?;
                }
                Some(b'-') => {
                    self.i += 1;
                    v -= self.term()?;
                }
                _ => return Ok(v),
            }
        }
    }

    fn term(&mut self) -> Result<f64, ExprError> {
        let mut v = self.unary()?;
        loop {
            match self.peek() {
                Some(b'*') => {
                    self.i += 1;
                    v *= self.unary()?;
                }
                Some(b'/') => {
                    let at = self.i;
                    self.i += 1;
                    let d = self.unary()?;
                    if d == 0.0 {
                        return Err(ExprError {
                            pos: at,
                            msg: "division by zero".into(),
                        });
                    }
                    v /= d;
                }
                _ => return Ok(v),
            }
        }
    }

    fn unary(&mut self) -> Result<f64, ExprError> {
        match self.peek() {
            Some(b'-') => {
                self.i += 1;
                Ok(-self.unary()?)
            }
            Some(b'+') => {
                self.i += 1;
                self.unary()
            }
            _ => self.power(),
        }
    }

    fn power(&mut self) -> Result<f64, ExprError> {
        let b = self.atom()?;
        if self.peek() == Some(b'^') {
            self.i += 1;
            let e = self.unary()?;
            return Ok(b.powf(e));
        }
        Ok(b)
    }

    fn atom(&mut self) -> Result<f64, ExprError> {
        match self.peek() {
            None => Err(self.err("unexpected end of expression")),
            Some(b'(') => {
                self.i += 1;
                let v = self.expr()?;
                if self.peek() != Some(b')') {
                    return Err(self.err("expected ')'"));
                }
                self.i += 1;
                Ok(v)
            }
            Some(c) if c.is_ascii_digit() || c == b'.' => self.number(),
            Some(c) if c.is_ascii_alphabetic() || c == b'_' => self.ident(),
            Some(_) => Err(self.err("unexpected character")),
        }
    }

    fn number(&mut self) -> Result<f64, ExprError> {
        let start = self.i;
        let s = self.s;
        while self.i < s.len() && (s[self.i].is_ascii_digit() || s[self.i] == b'.') {
            self.i += 1;
        }
        // Exponente solo si le siguen dígitos (evita comerse identificadores).
        if self.i < s.len() && (s[self.i] == b'e' || s[self.i] == b'E') {
            let mut j = self.i + 1;
            if j < s.len() && (s[j] == b'+' || s[j] == b'-') {
                j += 1;
            }
            if j < s.len() && s[j].is_ascii_digit() {
                while j < s.len() && s[j].is_ascii_digit() {
                    j += 1;
                }
                self.i = j;
            }
        }
        self.src[start..self.i].parse::<f64>().map_err(|_| ExprError {
            pos: start,
            msg: format!("bad number '{}'", &self.src[start..self.i]),
        })
    }

    fn ident(&mut self) -> Result<f64, ExprError> {
        let start = self.i;
        let s = self.s;
        while self.i < s.len() && (s[self.i].is_ascii_alphanumeric() || s[self.i] == b'_') {
            self.i += 1;
        }
        let name = &self.src[start..self.i];
        if self.peek() == Some(b'(') {
            self.i += 1;
            let mut args = [0.0f64; 8];
            let mut n = 0usize;
            if self.peek() == Some(b')') {
                self.i += 1;
            } else {
                loop {
                    let v = self.expr()?;
                    if n == args.len() {
                        return Err(self.err("too many arguments"));
                    }
                    args[n] = v;
                    n += 1;
                    match self.peek() {
                        Some(b',') => self.i += 1,
                        Some(b')') => {
                            self.i += 1;
                            break;
                        }
                        _ => return Err(self.err("expected ',' or ')'")),
                    }
                }
            }
            return call(name, &args[..n]).map_err(|msg| ExprError { pos: start, msg });
        }
        match name {
            "pi" => Ok(std::f64::consts::PI),
            "tau" => Ok(std::f64::consts::TAU),
            "phi" => Ok(PHI),
            _ => (self.lookup)(name).ok_or_else(|| ExprError {
                pos: start,
                msg: format!("unknown identifier '{name}'"),
            }),
        }
    }
}

fn call(name: &str, a: &[f64]) -> Result<f64, String> {
    let arity = |n: usize| -> Result<(), String> {
        if a.len() == n {
            Ok(())
        } else {
            Err(format!("{name}() takes {n} argument(s), got {}", a.len()))
        }
    };
    Ok(match name {
        "sin" | "cos" | "tan" | "sqrt" | "abs" | "rad" | "deg" => {
            arity(1)?;
            let x = a[0];
            match name {
                "sin" => x.sin(),
                "cos" => x.cos(),
                "tan" => x.tan(),
                "sqrt" => x.sqrt(),
                "abs" => x.abs(),
                "rad" => x.to_radians(),
                _ => x.to_degrees(),
            }
        }
        "min" | "max" => {
            if a.is_empty() {
                return Err(format!("{name}() needs at least 1 argument"));
            }
            let mut v = a[0];
            for &x in &a[1..] {
                v = if name == "min" { v.min(x) } else { v.max(x) };
            }
            v
        }
        "px" => {
            arity(3)?;
            a[0] + a[1] * a[2].to_radians().cos()
        }
        "py" => {
            arity(3)?;
            a[0] + a[1] * a[2].to_radians().sin()
        }
        _ => return Err(format!("unknown function '{name}'")),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ev(s: &str) -> Result<f64, ExprError> {
        eval(s, &|n| match n {
            "w" => Some(200.0),
            "h" => Some(100.0),
            "r" => Some(10.0),
            _ => None,
        })
    }
    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-9
    }

    #[test]
    fn precedence_and_assoc() {
        assert!(close(ev("1+2*3").unwrap(), 7.0));
        assert!(close(ev("(1+2)*3").unwrap(), 9.0));
        assert!(close(ev("2^3^2").unwrap(), 512.0));
        assert!(close(ev("-2^2").unwrap(), -4.0));
        assert!(close(ev("2^-1").unwrap(), 0.5));
        assert!(close(ev("10-4-3").unwrap(), 3.0));
        assert!(close(ev("8/4/2").unwrap(), 1.0));
        assert!(close(ev("--3").unwrap(), 3.0));
        assert!(close(ev(" w / 2 ").unwrap(), 100.0));
        assert!(close(ev("1.5e2").unwrap(), 150.0));
    }

    #[test]
    fn constants_and_functions() {
        assert!(close(ev("phi").unwrap(), PHI));
        assert!(close(ev("phi^2-phi").unwrap(), 1.0));
        assert!(close(ev("tau/pi").unwrap(), 2.0));
        assert!(close(ev("sin(rad(90))").unwrap(), 1.0));
        assert!(close(ev("deg(pi)").unwrap(), 180.0));
        assert!(close(ev("sqrt(16)+abs(-2)").unwrap(), 6.0));
        assert!(close(ev("min(3,1,2)").unwrap(), 1.0));
        assert!(close(ev("max(3,1,2)").unwrap(), 3.0));
        assert!(close(ev("r/phi").unwrap(), 10.0 / PHI));
    }

    #[test]
    fn polar_helpers() {
        assert!(close(ev("px(100,10,0)").unwrap(), 110.0));
        assert!(close(ev("py(50,10,90)").unwrap(), 60.0));
        assert!(close(ev("px(w/2,r,180)").unwrap(), 90.0));
        assert!(close(ev("py(h/2, r, 270)").unwrap(), 40.0));
    }

    #[test]
    fn errors() {
        assert_eq!(ev("1/0").unwrap_err().msg, "division by zero");
        assert_eq!(ev("1/(2-2)").unwrap_err().msg, "division by zero");
        assert!(ev("foo").unwrap_err().msg.contains("unknown identifier"));
        assert!(ev("1+").is_err());
        assert!(ev("(1+2").is_err());
        assert!(ev("1 2").is_err());
        assert!(ev("px(1,2)").is_err());
        assert!(ev("nope(1)").is_err());
        assert_eq!(ev("2+foo").unwrap_err().pos, 2);
    }
}
