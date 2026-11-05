//! A JSON-ish NBT text as `/summon` takes it (COMMANDS, the `modern_commands` extension; not vanilla): `{CustomName:"Bob",Health:10,
//! Riding:{id:Pig},Pos:[1.0,2.0,3.0]}`. Keys are bare words or quoted; values are strings (quoted with `"` or `'`, or a bare word), numbers (a suffix
//! `b` `s` `l` `f` `d` picks the type; a plain integer is an int, a number with a point a double), `true` / `false` (bytes), lists `[a,b]` and
//! the typed arrays `[B;1,2]` and `[I;1,2]`. A list of numbers of mixed types becomes doubles.

use mc_core::nbt::{Nbt, NbtCompound, NbtList};
use mc_jvm::JString;

/// Parses a compound; the error says what and where.
pub fn parse(text: &str) -> Result<NbtCompound, String> {
    let mut p = P { s: text.chars().collect(), i: 0 };
    p.ws();
    let v = p.value()?;
    p.ws();
    if p.i < p.s.len() {
        return Err(format!("unexpected '{}' at position {}", p.s[p.i], p.i));
    }
    match v {
        Nbt::Compound(c) => Ok(c),
        _ => Err("an NBT tag must be a compound like {Key:value}".to_string()),
    }
}

struct P {
    s: Vec<char>,
    i: usize,
}

impl P {
    fn ws(&mut self) {
        while self.i < self.s.len() && self.s[self.i].is_whitespace() {
            self.i += 1;
        }
    }

    fn peek(&self) -> Option<char> {
        self.s.get(self.i).copied()
    }

    fn expect(&mut self, c: char) -> Result<(), String> {
        self.ws();
        if self.peek() == Some(c) {
            self.i += 1;
            Ok(())
        } else {
            Err(match self.peek() {
                Some(o) => format!("expected '{c}' but found '{o}' at position {}", self.i),
                None => format!("expected '{c}' but the text ended"),
            })
        }
    }

    fn value(&mut self) -> Result<Nbt, String> {
        self.ws();
        match self.peek() {
            None => Err("the text ended where a value was expected".to_string()),
            Some('{') => self.compound(),
            Some('[') => self.list(),
            Some(q @ ('"' | '\'')) => Ok(Nbt::String(JString::from(self.quoted(q)?.as_str()))),
            Some(_) => {
                let w = self.bare(true);
                if w.is_empty() {
                    return Err(format!("unexpected '{}' at position {}", self.s[self.i], self.i));
                }
                Ok(scalar(&w))
            }
        }
    }

    /// A bare word; a value may hold `:` (`minecraft:zombie`), a key may not.
    fn bare(&mut self, value: bool) -> String {
        let start = self.i;
        while self.i < self.s.len() && (self.s[self.i].is_alphanumeric() || matches!(self.s[self.i], '_' | '.' | '+' | '-') || (value && self.s[self.i] == ':')) {
            self.i += 1;
        }
        self.s[start..self.i].iter().collect()
    }

    fn quoted(&mut self, q: char) -> Result<String, String> {
        self.i += 1;
        let mut out = String::new();
        while let Some(c) = self.peek() {
            self.i += 1;
            if c == q {
                return Ok(out);
            }
            if c == '\\' {
                match self.peek() {
                    Some(n @ ('\\' | '"' | '\'')) => {
                        out.push(n);
                        self.i += 1;
                    }
                    _ => out.push('\\'),
                }
            } else {
                out.push(c);
            }
        }
        Err("a quoted text is not closed".to_string())
    }

    fn key(&mut self) -> Result<String, String> {
        self.ws();
        match self.peek() {
            Some(q @ ('"' | '\'')) => self.quoted(q),
            _ => {
                let w = self.bare(false);
                if w.is_empty() {
                    Err(match self.peek() {
                        Some(c) => format!("expected a key but found '{c}' at position {}", self.i),
                        None => "expected a key but the text ended".to_string(),
                    })
                } else {
                    Ok(w)
                }
            }
        }
    }

    fn compound(&mut self) -> Result<Nbt, String> {
        self.expect('{')?;
        let mut c = NbtCompound::new();
        self.ws();
        if self.peek() == Some('}') {
            self.i += 1;
            return Ok(Nbt::Compound(c));
        }
        loop {
            let k = self.key()?;
            self.expect(':')?;
            let v = self.value()?;
            c.put(k.as_str(), v);
            self.ws();
            match self.peek() {
                Some(',') => self.i += 1,
                Some('}') => {
                    self.i += 1;
                    return Ok(Nbt::Compound(c));
                }
                Some(o) => return Err(format!("expected ',' or '}}' but found '{o}' at position {}", self.i)),
                None => return Err("the compound is not closed".to_string()),
            }
        }
    }

    fn list(&mut self) -> Result<Nbt, String> {
        self.expect('[')?;
        self.ws();
        // `[I;1,2]` / `[B;1,2]`
        let typed = match (self.s.get(self.i), self.s.get(self.i + 1)) {
            (Some(t @ ('I' | 'B')), Some(';')) => Some(*t),
            _ => None,
        };
        if typed.is_some() {
            self.i += 2;
        }
        let mut items: Vec<Nbt> = Vec::new();
        self.ws();
        if self.peek() == Some(']') {
            self.i += 1;
        } else {
            loop {
                items.push(self.value()?);
                self.ws();
                match self.peek() {
                    Some(',') => self.i += 1,
                    Some(']') => {
                        self.i += 1;
                        break;
                    }
                    Some(o) => return Err(format!("expected ',' or ']' but found '{o}' at position {}", self.i)),
                    None => return Err("the list is not closed".to_string()),
                }
            }
        }
        let num = |n: &Nbt| match n {
            Nbt::Byte(v) => Some(*v as i64),
            Nbt::Short(v) => Some(*v as i64),
            Nbt::Int(v) => Some(*v as i64),
            _ => None,
        };
        match typed {
            Some('I') => Ok(Nbt::IntArray(items.iter().map(|n| num(n).map(|v| v as i32).ok_or("an int array holds integers")).collect::<Result<_, _>>()?)),
            Some(_) => Ok(Nbt::ByteArray(items.iter().map(|n| num(n).map(|v| v as u8).ok_or("a byte array holds integers")).collect::<Result<_, _>>()?)),
            None => {
                let mut l = NbtList::new();
                // numbers of different types: all doubles
                let numeric = |n: &Nbt| matches!(n, Nbt::Byte(_) | Nbt::Short(_) | Nbt::Int(_) | Nbt::Long(_) | Nbt::Float(_) | Nbt::Double(_));
                let first = items.first().map(|n| n.type_id());
                if items.iter().all(numeric) && items.iter().any(|n| Some(n.type_id()) != first) {
                    for n in &items {
                        l.add(Nbt::Double(as_f64(n).unwrap_or(0.0)));
                    }
                } else {
                    for n in items {
                        if Some(n.type_id()) != first {
                            return Err("a list holds one kind of value".to_string());
                        }
                        l.add(n);
                    }
                }
                Ok(Nbt::List(l))
            }
        }
    }
}

/// The value of a number tag as a double.
pub fn as_f64(n: &Nbt) -> Option<f64> {
    Some(match n {
        Nbt::Byte(v) => *v as f64,
        Nbt::Short(v) => *v as f64,
        Nbt::Int(v) => *v as f64,
        Nbt::Long(v) => *v as f64,
        Nbt::Float(v) => *v as f64,
        Nbt::Double(v) => *v,
        _ => return None,
    })
}

/// A bare word: a number with its suffix, `true` / `false`, else a string.
fn scalar(w: &str) -> Nbt {
    match w {
        "true" => return Nbt::Byte(1),
        "false" => return Nbt::Byte(0),
        _ => {}
    }
    let (body, suffix) = match w.chars().last() {
        Some(c) if matches!(c.to_ascii_lowercase(), 'b' | 's' | 'l' | 'f' | 'd') && w.len() > 1 => (&w[..w.len() - 1], Some(c.to_ascii_lowercase())),
        _ => (w, None),
    };
    let is_int = !body.is_empty() && body.strip_prefix(['-', '+']).unwrap_or(body).chars().all(|c| c.is_ascii_digit()) && body.chars().any(|c| c.is_ascii_digit());
    let is_float = !is_int && body.parse::<f64>().is_ok() && body.chars().any(|c| c.is_ascii_digit()) && !body.chars().any(|c| c.is_alphabetic() && c != 'e' && c != 'E');
    match suffix {
        Some('b') if is_int => body.parse::<i8>().map(Nbt::Byte).unwrap_or_else(|_| Nbt::String(JString::from(w))),
        Some('s') if is_int => body.parse::<i16>().map(Nbt::Short).unwrap_or_else(|_| Nbt::String(JString::from(w))),
        Some('l') if is_int => body.parse::<i64>().map(Nbt::Long).unwrap_or_else(|_| Nbt::String(JString::from(w))),
        Some('f') if is_int || is_float => body.parse::<f32>().map(Nbt::Float).unwrap_or_else(|_| Nbt::String(JString::from(w))),
        Some('d') if is_int || is_float => body.parse::<f64>().map(Nbt::Double).unwrap_or_else(|_| Nbt::String(JString::from(w))),
        _ if is_int => w.parse::<i32>().map(Nbt::Int).or_else(|_| w.parse::<i64>().map(Nbt::Long)).unwrap_or_else(|_| Nbt::String(JString::from(w))),
        _ if is_float => w.parse::<f64>().map(Nbt::Double).unwrap_or_else(|_| Nbt::String(JString::from(w))),
        _ => Nbt::String(JString::from(w)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_compound_of_the_common_tags() {
        let c = parse(r#"{CustomName:"Big Bob",Health:10,NoGravity:true,Riding:{id:Pig},Pos:[1.5,2,3],Motion:[0.0d,1.0d,0.0d]}"#).unwrap();
        assert!(matches!(c.get("CustomName"), Some(Nbt::String(s)) if s.to_string_lossy() == "Big Bob"));
        assert!(matches!(c.get("Health"), Some(Nbt::Int(10))));
        assert!(matches!(c.get("NoGravity"), Some(Nbt::Byte(1))));
        let Some(Nbt::Compound(r)) = c.get("Riding") else { panic!("Riding") };
        assert!(matches!(r.get("id"), Some(Nbt::String(s)) if s.to_string_lossy() == "Pig"));
        let Some(Nbt::List(p)) = c.get("Pos") else { panic!("Pos") };
        assert!(p.elements.iter().all(|e| matches!(e, Nbt::Double(_))), "mixed numbers become doubles: {p:?}");
        assert!(matches!(&p.elements[1], Nbt::Double(v) if *v == 2.0));
    }

    #[test]
    fn suffixes_quotes_arrays_and_empty_values() {
        let c = parse("{a:1b,b:2s,c:3l,d:4f,e:5d,f:'x y',\"g h\":-7,i:[I;1,2,3],j:[],k:{},l:1.5e2}").unwrap();
        assert!(matches!(c.get("a"), Some(Nbt::Byte(1))));
        assert!(matches!(c.get("b"), Some(Nbt::Short(2))));
        assert!(matches!(c.get("c"), Some(Nbt::Long(3))));
        assert!(matches!(c.get("d"), Some(Nbt::Float(v)) if *v == 4.0));
        assert!(matches!(c.get("e"), Some(Nbt::Double(v)) if *v == 5.0));
        assert!(matches!(c.get("f"), Some(Nbt::String(s)) if s.to_string_lossy() == "x y"));
        assert!(matches!(c.get("g h"), Some(Nbt::Int(-7))));
        assert!(matches!(c.get("i"), Some(Nbt::IntArray(v)) if v == &[1, 2, 3]));
        assert!(matches!(c.get("j"), Some(Nbt::List(l)) if l.elements.is_empty()));
        assert!(matches!(c.get("k"), Some(Nbt::Compound(_))));
        assert!(matches!(c.get("l"), Some(Nbt::Double(v)) if *v == 150.0));
        assert!(parse("{}").unwrap().is_empty());
        assert!(parse(" { a : 1 } ").is_ok());
    }

    #[test]
    fn errors_say_what_is_wrong() {
        for bad in ["", "{", "{a:}", "{a:1", "{a 1}", "[1]", "{a:[1,\"x\"]}", "{a:\"x}", "{a:1} x", "5"] {
            assert!(parse(bad).is_err(), "{bad:?}");
        }
        assert!(parse("{a:1").unwrap_err().contains("not closed"));
    }
}
