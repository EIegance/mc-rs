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

/// The code points (all in the BMP: `Integer.parseInt` reads `char`s) that start a run of ten decimal digits (Unicode category Nd, Java 8's Unicode 6.2).
const DIGIT_ZEROS: [u32; 35] = [
    0x0030, 0x0660, 0x06F0, 0x07C0, 0x0966, 0x09E6, 0x0A66, 0x0AE6, 0x0B66, 0x0BE6, 0x0C66, 0x0CE6, 0x0D66, 0x0E50, 0x0ED0, 0x0F20, 0x1040, 0x1090, 0x17E0,
    0x1810, 0x1946, 0x19D0, 0x1A80, 0x1A90, 0x1B50, 0x1BB0, 0x1C40, 0x1C50, 0xA620, 0xA8D0, 0xA900, 0xA9D0, 0xAA50, 0xABF0, 0xFF10,
];

/// `Character.digit(c, 10)`: the value of a decimal digit of any script, else None.
fn char_digit(c: char) -> Option<u32> {
    let u = c as u32;
    DIGIT_ZEROS.iter().find(|&&z| (z..z + 10).contains(&u)).map(|&z| u - z)
}

/// `Integer.parseInt(s)`: an optional sign, then decimal digits of any script (`Character.digit`); no whitespace, at least one digit.
pub fn parse_int(s: &str) -> Option<i32> {
    let (negative, digits) = match s.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, s.strip_prefix('+').unwrap_or(s)),
    };
    if digits.is_empty() {
        return None;
    }
    let mut value: i64 = 0;
    for c in digits.chars() {
        value = value * 10 + char_digit(c)? as i64;
        if value > 1 << 31 {
            return None;
        }
    }
    i32::try_from(if negative { -value } else { value }).ok()
}

/// A hex floating-point literal as `Double.parseDouble` takes it (`[+-]?0[xX](hex+.?|hex*.hex+)[pP][+-]?digits`; the suffix is cut by the caller): the
/// value, correctly rounded wherever the result is a normal number.
fn parse_hex_double(body: &str) -> Option<f64> {
    let (negative, rest) = match body.strip_prefix('-') {
        Some(r) => (true, r),
        None => (false, body.strip_prefix('+').unwrap_or(body)),
    };
    let rest = rest.strip_prefix("0x").or_else(|| rest.strip_prefix("0X"))?;
    let (mantissa, exponent) = rest.split_once(['p', 'P'])?;
    let (exp_negative, exp_digits) = match exponent.strip_prefix('-') {
        Some(r) => (true, r),
        None => (false, exponent.strip_prefix('+').unwrap_or(exponent)),
    };
    if exp_digits.is_empty() || !exp_digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let (int_part, frac_part) = mantissa.split_once('.').unwrap_or((mantissa, ""));
    if (int_part.is_empty() && frac_part.is_empty()) || !int_part.bytes().chain(frac_part.bytes()).all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let exp_value = exp_digits.bytes().fold(0i64, |a, b| (a * 10 + (b - b'0') as i64).min(1 << 20));
    let mut bin_exp = if exp_negative { -exp_value } else { exp_value } - 4 * frac_part.len() as i64;
    // up to 15 significant hex digits in `m`; the rest only count in the exponent and the sticky low bit
    let mut m: u64 = 0;
    let mut sticky = false;
    for b in int_part.bytes().chain(frac_part.bytes()) {
        let d = (b as char).to_digit(16).expect("a hex digit") as u64;
        if m < 1 << 56 {
            m = m << 4 | d;
        } else {
            sticky |= d != 0;
            bin_exp += 4;
        }
    }
    let mut v = if sticky { (m | 1) as f64 } else { m as f64 };
    while bin_exp > 0 && v.is_finite() {
        let step = bin_exp.min(1000);
        v *= 2f64.powi(step as i32);
        bin_exp -= step;
    }
    while bin_exp < 0 && v != 0.0 {
        let step = (-bin_exp).min(1000);
        v *= 2f64.powi(-(step as i32));
        bin_exp += step;
    }
    Some(if negative { -v } else { v })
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
    // (a hex floating-point literal: `0x1p8`, `0x1.8p1`)
    if body.contains(['x', 'X']) {
        return parse_hex_double(body).filter(|v| v.is_finite());
    }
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

    #[test]
    fn unicode_digits_and_hex_floats() {
        // Integer.parseInt: Character.digit takes the digits of every script
        assert_eq!(parse_int("\u{FF11}\u{FF10}\u{FF10}\u{FF10}"), Some(1000));
        assert_eq!(parse_int("-\u{0661}\u{0662}"), Some(-12));
        assert_eq!(parse_int("\u{0967}5"), Some(15));
        assert_eq!(parse_int("-2147483648"), Some(i32::MIN));
        assert_eq!(parse_int("2147483648"), None);
        assert_eq!(parse_int("-2147483649"), None);
        assert_eq!(parse_int("-"), None);
        assert_eq!(parse_int(""), None);
        assert_eq!(parse_int(" 5"), None);
        assert_eq!(parse_int("\u{00B2}"), None);
        assert_eq!(parse_int("\u{1D7D8}"), None); // (a supplementary digit: Java reads chars)
        // Double.parseDouble: hex floating-point literals
        assert_eq!(parse_double("0x1p8"), Some(256.0));
        assert_eq!(parse_double("0x1.8p1"), Some(3.0));
        assert_eq!(parse_double("0x1.8p1d"), Some(3.0));
        assert_eq!(parse_double("-0X1P-2"), Some(-0.25));
        assert_eq!(parse_double("0x.8p1"), Some(1.0));
        assert_eq!(parse_double("0x1.p0"), Some(1.0));
        assert_eq!(parse_double("0x1"), None);
        assert_eq!(parse_double("0xp1"), None);
        assert_eq!(parse_double("0x1p"), None);
        assert_eq!(parse_double("0x1p99999"), None, "infinite");
        assert_eq!(parse_double("0x1.fffffffffffffp1023"), Some(f64::MAX));
        assert_eq!(parse_double("0x123456789abcdef01p-4"), Some(0x1_2345_6789_abcd_ef01u128 as f64 / 16.0));
    }
}
