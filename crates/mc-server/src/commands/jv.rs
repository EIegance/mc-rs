//! The bits of `java.lang` / `java.util` the commands lean on: `String.trim`, `String.split(" ")`, `Integer.parseInt`,
//! `Double.parseDouble`, `Double.toString`, `String.regionMatches(true, ...)` and `Collections.shuffle`.

use mc_jvm::JavaRandom;

/// `String.trim()`: characters up to and including U+0020 are cut from both ends.
pub fn trim(s: &str) -> &str {
    s.trim_matches(|c: char| c <= ' ')
}

/// The lines `BufferedReader.readLine()` returns: a line ends at `\n`, `\r` or `\r\n`; the end of the text ends the last one (a text ending
/// in a line end has no empty line after it).
pub fn read_lines(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut chars = text.chars().peekable();
    let mut pending = false;
    while let Some(c) = chars.next() {
        match c {
            '\n' => {
                out.push(std::mem::take(&mut cur));
                pending = false;
            }
            '\r' => {
                if chars.peek() == Some(&'\n') {
                    chars.next();
                }
                out.push(std::mem::take(&mut cur));
                pending = false;
            }
            c => {
                cur.push(c);
                pending = true;
            }
        }
    }
    if pending {
        out.push(cur);
    }
    out
}

/// `s.split(" ")`: the empty strings at the end are dropped (so are all of them when nothing else is there, except for the
/// empty input, which gives one empty string).
pub fn split_space(s: &str) -> Vec<String> {
    if s.is_empty() {
        return vec![String::new()];
    }
    let mut v: Vec<String> = s.split(' ').map(|x| x.to_string()).collect();
    while v.last().is_some_and(|x| x.is_empty()) {
        v.pop();
    }
    v
}

/// `s.split(" ", -1)`: every piece, empty ones at the end included.
pub fn split_space_all(s: &str) -> Vec<String> {
    s.split(' ').map(|x| x.to_string()).collect()
}

/// `Integer.parseInt(s)` (decimal, an optional sign; the Unicode digits Java also takes are not).
pub fn parse_int(s: &str) -> Option<i32> {
    s.parse::<i32>().ok()
}

/// `Double.parseDouble(s)` as `AbstractCommand.parseDouble` uses it: the value when it parses and is finite. Java trims
/// the string, accepts one trailing `f`, `F`, `d` or `D`, and the words `NaN` / `Infinity` (not finite: refused as well).
pub fn parse_double(s: &str) -> Option<f64> {
    let t = trim(s);
    if t.is_empty() {
        return None;
    }
    let body = match t.chars().last() {
        Some('f' | 'F' | 'd' | 'D') if t.len() > 1 => &t[..t.len() - 1],
        _ => t,
    };
    // (Rust accepts `inf`, `nan` and `infinity` in any case; none of them is finite)
    let ok = body.chars().all(|c| c.is_ascii_digit() || matches!(c, '+' | '-' | '.' | 'e' | 'E'));
    if !ok {
        return None;
    }
    body.parse::<f64>().ok().filter(|v| v.is_finite())
}

/// `Double.toString(v)`.
pub fn double_to_string(v: f64) -> String {
    if v.is_nan() {
        return "NaN".into();
    }
    if v.is_infinite() {
        return if v > 0.0 { "Infinity".into() } else { "-Infinity".into() };
    }
    if v == 0.0 {
        return if v.is_sign_negative() { "-0.0".into() } else { "0.0".into() };
    }
    // the shortest digits that round-trip, as "d.ddde<exp>"
    let e = format!("{:e}", v.abs());
    let (mant, exp) = e.split_once('e').expect("an exponent");
    let exp: i32 = exp.parse().expect("an exponent");
    let digits: String = mant.chars().filter(|c| *c != '.').collect();
    let sign = if v < 0.0 { "-" } else { "" };
    let a = v.abs();
    if (1e-3..1e7).contains(&a) {
        // plain decimal, at least one digit on each side of the point
        if exp >= 0 {
            let int_len = exp as usize + 1;
            let mut d = digits.clone();
            while d.len() < int_len {
                d.push('0');
            }
            let (i, f) = d.split_at(int_len);
            format!("{sign}{i}.{}", if f.is_empty() { "0" } else { f })
        } else {
            let zeros = (-exp - 1) as usize;
            format!("{sign}0.{}{digits}", "0".repeat(zeros))
        }
    } else {
        let (first, rest) = digits.split_at(1);
        format!("{sign}{first}.{}E{exp}", if rest.is_empty() { "0" } else { rest })
    }
}

/// `Float.toString(v)` for the values the commands print (a float widened from a shortest decimal).
pub fn float_to_string(v: f32) -> String {
    if v.is_nan() {
        return "NaN".into();
    }
    if v == 0.0 {
        return if v.is_sign_negative() { "-0.0".into() } else { "0.0".into() };
    }
    let a = v.abs();
    let e = format!("{:e}", a);
    let (mant, exp) = e.split_once('e').expect("an exponent");
    let exp: i32 = exp.parse().expect("an exponent");
    let digits: String = mant.chars().filter(|c| *c != '.').collect();
    let sign = if v < 0.0 { "-" } else { "" };
    if (1e-3..1e7).contains(&a) {
        if exp >= 0 {
            let int_len = exp as usize + 1;
            let mut d = digits.clone();
            while d.len() < int_len {
                d.push('0');
            }
            let (i, f) = d.split_at(int_len);
            format!("{sign}{i}.{}", if f.is_empty() { "0" } else { f })
        } else {
            format!("{sign}0.{}{digits}", "0".repeat((-exp - 1) as usize))
        }
    } else {
        let (first, rest) = digits.split_at(1);
        format!("{sign}{first}.{}E{exp}", if rest.is_empty() { "0" } else { rest })
    }
}

/// `AbstractCommand.doesStringStartWith(region, s)`: `s.regionMatches(true, 0, region, 0, region.length())`.
pub fn starts_with_ignore_case(region: &str, s: &str) -> bool {
    let r: Vec<char> = region.chars().collect();
    let t: Vec<char> = s.chars().collect();
    if t.len() < r.len() {
        return false;
    }
    r.iter().zip(t.iter()).all(|(a, b)| a == b || a.to_uppercase().eq(b.to_uppercase()) || a.to_lowercase().eq(b.to_lowercase()))
}

/// `AbstractCommand.listArgs(args)`: `a, b and c`.
pub fn list_args(items: &[String]) -> String {
    let mut out = String::new();
    for (i, it) in items.iter().enumerate() {
        if i > 0 {
            out.push_str(if i == items.len() - 1 { " and " } else { ", " });
        }
        out.push_str(it);
    }
    out
}

/// `Collections.shuffle(list, rnd)`: from the end, each position swaps with a random one at or before it.
pub fn shuffle<T>(list: &mut [T], rnd: &JavaRandom) {
    let mut i = list.len();
    while i > 1 {
        let j = rnd.next_int_bounded(i as i32) as usize;
        list.swap(i - 1, j);
        i -= 1;
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn read_lines_is_buffered_reader_read_line() {
        assert_eq!(super::read_lines(""), Vec::<String>::new());
        assert_eq!(super::read_lines("a"), ["a"]);
        assert_eq!(super::read_lines("a\n"), ["a"]);
        assert_eq!(super::read_lines("a\n\n"), ["a", ""]);
        assert_eq!(super::read_lines("a\r\nb\rc\nd"), ["a", "b", "c", "d"]);
        assert_eq!(super::read_lines("\r\n\r\n"), ["", ""]);
        assert_eq!(super::read_lines("\n"), [""]);
    }

    use super::*;

    #[test]
    fn doubles() {
        assert_eq!(double_to_string(100.5), "100.5");
        assert_eq!(double_to_string(70.0), "70.0");
        assert_eq!(double_to_string(-3.25), "-3.25");
        assert_eq!(double_to_string(0.001), "0.001");
        assert_eq!(double_to_string(0.0001), "1.0E-4");
        assert_eq!(double_to_string(1.0e7), "1.0E7");
        assert_eq!(double_to_string(1234567.0), "1234567.0");
        assert_eq!(double_to_string(12345678.0), "1.2345678E7");
        assert_eq!(float_to_string(0.5), "0.5");
        assert_eq!(float_to_string(1.0), "1.0");
    }

    #[test]
    fn splits() {
        assert_eq!(split_space(""), vec![""]);
        assert_eq!(split_space("a  b "), vec!["a", "", "b"]);
        assert_eq!(split_space(" time"), vec!["", "time"]);
        assert_eq!(split_space_all("a b "), vec!["a", "b", ""]);
    }

    #[test]
    fn parsing() {
        assert_eq!(parse_double("1.5f"), Some(1.5));
        assert_eq!(parse_double("abc"), None);
        assert_eq!(parse_double("NaN"), None);
        assert_eq!(parse_double(".5"), Some(0.5));
        assert_eq!(parse_int("+5"), Some(5));
        assert_eq!(parse_int("99999999999"), None);
    }
}
