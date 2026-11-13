//! `Double.toString` / `Float.toString` of JDK 8: `sun.misc.FloatingDecimal.BinaryToASCIIBuffer.dtoa` and `getChars`, digit for digit.
//!
//! JDK 8 does not print the shortest digits that round-trip: integers that need more than 53 bits print all their digits
//! (`2.82879384806159008E17`), the stop test is symmetric (`Double.MIN_VALUE` is `4.9E-324`), the first quotient digit of the
//! small-number paths uses `b + m > tens` where the `FDBigInteger` path uses `>=`, and a round-up keeps its trailing zeros.

use std::cmp::Ordering;

const EXP_SHIFT: i32 = 52;
const FRACT_HOB: u64 = 1 << 52;
const SIGNIF_BIT_MASK: u64 = FRACT_HOB - 1;
const MAX_SMALL_BIN_EXP: i32 = 62;
const MIN_SMALL_BIN_EXP: i32 = -(63 / 3);

/// `FloatingDecimal.N_5_BITS`: the bit length of 5^i (0 for i = 0).
const N_5_BITS: [i32; 27] = [0, 3, 5, 7, 10, 12, 14, 17, 19, 21, 24, 26, 28, 31, 33, 35, 38, 40, 42, 45, 47, 49, 52, 54, 56, 59, 61];

/// `FloatingDecimal.insignificantDigitsNumber`.
const INSIGNIFICANT_DIGITS: [i32; 64] = [
    0, 0, 0, 0, 1, 1, 1, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 5, 5, 5, 6, 6, 6, 6, 7, 7, 7, 8, 8, 8, 9, 9, 9, 9, 10, 10, 10, 11, 11, 11, 12, 12, 12, 12, 13,
    13, 13, 14, 14, 14, 15, 15, 15, 15, 16, 16, 16, 17, 17, 17, 18, 18, 18, 19,
];

fn long_5_pow(i: usize) -> i64 {
    5i64.pow(i as u32)
}

fn insignificant_digits_for_pow2(p2: i32) -> i32 {
    if p2 > 1 && (p2 as usize) < INSIGNIFICANT_DIGITS.len() {
        INSIGNIFICANT_DIGITS[p2 as usize]
    } else {
        0
    }
}

/// The digits (ASCII) and the decimal exponent `BinaryToASCIIBuffer` holds after `dtoa`.
struct Conv {
    digits: Vec<u8>,
    dec_exponent: i32,
}

impl Conv {
    /// `BinaryToASCIIBuffer.roundup()`.
    fn roundup(&mut self) {
        let mut i = self.digits.len() - 1;
        let mut q = self.digits[i];
        if q == b'9' {
            while q == b'9' && i > 0 {
                self.digits[i] = b'0';
                i -= 1;
                q = self.digits[i];
            }
            if q == b'9' {
                // carry out: a high-order 1, the rest zeros, a larger exponent
                self.dec_exponent += 1;
                self.digits[0] = b'1';
                return;
            }
        }
        self.digits[i] = q + 1;
    }

    /// The end of `dtoa`: the last digit is rounded by the stopping condition.
    fn finish(&mut self, low: bool, high: bool, low_digit_difference: i64) {
        if high {
            if low {
                if low_digit_difference == 0 {
                    // a tie: the even digit
                    if self.digits[self.digits.len() - 1] & 1 != 0 {
                        self.roundup();
                    }
                } else if low_digit_difference > 0 {
                    self.roundup();
                }
            } else {
                self.roundup();
            }
        }
    }
}

/// A non-negative big integer (little-endian 32-bit words), the little of `FDBigInteger` `dtoa` needs. The normalising shift of
/// `FDBigInteger` scales every operand alike, so it is left out.
#[derive(Clone)]
struct Big(Vec<u32>);

impl Big {
    fn from_u64(v: u64) -> Big {
        let mut b = Big(vec![v as u32, (v >> 32) as u32]);
        b.trim();
        b
    }

    fn trim(&mut self) {
        while self.0.last() == Some(&0) {
            self.0.pop();
        }
    }

    fn mul_small(&mut self, k: u32) {
        let mut carry = 0u64;
        for w in self.0.iter_mut() {
            let p = *w as u64 * k as u64 + carry;
            *w = p as u32;
            carry = p >> 32;
        }
        if carry != 0 {
            self.0.push(carry as u32);
        }
    }

    fn mul_pow5(&mut self, mut n: i32) {
        while n >= 13 {
            self.mul_small(1_220_703_125);
            n -= 13;
        }
        if n > 0 {
            self.mul_small(5u32.pow(n as u32));
        }
    }

    fn shl(&mut self, n: i32) {
        if n <= 0 || self.0.is_empty() {
            return;
        }
        let words = (n / 32) as usize;
        let bits = (n % 32) as u32;
        if bits != 0 {
            let mut carry = 0u32;
            for w in self.0.iter_mut() {
                let v = *w;
                *w = v << bits | carry;
                carry = v >> (32 - bits);
            }
            if carry != 0 {
                self.0.push(carry);
            }
        }
        if words > 0 {
            let mut v = vec![0u32; words];
            v.extend_from_slice(&self.0);
            self.0 = v;
        }
    }

    /// `FDBigInteger.valueOfPow52(p5, p2)` times `mult`.
    fn mul_pow52(mult: u64, p5: i32, p2: i32) -> Big {
        let mut b = Big::from_u64(mult);
        b.mul_pow5(p5);
        b.shl(p2);
        b
    }

    fn cmp(&self, o: &Big) -> Ordering {
        if self.0.len() != o.0.len() {
            return self.0.len().cmp(&o.0.len());
        }
        for (a, b) in self.0.iter().zip(&o.0).rev() {
            if a != b {
                return a.cmp(b);
            }
        }
        Ordering::Equal
    }

    fn add(&self, o: &Big) -> Big {
        let n = self.0.len().max(o.0.len());
        let mut out = Vec::with_capacity(n + 1);
        let mut carry = 0u64;
        for i in 0..n {
            let s = *self.0.get(i).unwrap_or(&0) as u64 + *o.0.get(i).unwrap_or(&0) as u64 + carry;
            out.push(s as u32);
            carry = s >> 32;
        }
        if carry != 0 {
            out.push(carry as u32);
        }
        let mut b = Big(out);
        b.trim();
        b
    }

    /// `self -= o` (`self >= o`).
    fn sub_assign(&mut self, o: &Big) {
        let mut borrow = 0i64;
        for (i, w) in self.0.iter_mut().enumerate() {
            let d = *w as i64 - *o.0.get(i).unwrap_or(&0) as i64 - borrow;
            if d < 0 {
                *w = (d + (1i64 << 32)) as u32;
                borrow = 1;
            } else {
                *w = d as u32;
                borrow = 0;
            }
        }
        self.trim();
    }

    /// `FDBigInteger.quoRemIteration(S)`: the quotient digit, and `self = 10 * (self mod S)`.
    fn quo_rem_iteration(&mut self, s: &Big) -> u32 {
        let mut q = 0u32;
        while self.cmp(s) != Ordering::Less {
            self.sub_assign(s);
            q += 1;
        }
        self.mul_small(10);
        q
    }
}

/// `FloatingDecimal.estimateDecExp(fractBits, binExp)`.
// (the literals are the JDK's, not `LOG10_2`: 0.301029995663981 is another double)
#[allow(clippy::approx_constant)]
fn estimate_dec_exp(fract_bits: u64, bin_exp: i32) -> i32 {
    let d2 = f64::from_bits(0x3ff0_0000_0000_0000 | (fract_bits & SIGNIF_BIT_MASK));
    let d = (d2 - 1.5) * 0.289529654 + 0.176091259 + (bin_exp as f64) * 0.301029995663981;
    let d_bits = d.to_bits();
    let exponent = ((d_bits & 0x7ff0_0000_0000_0000) >> EXP_SHIFT) as i32 - 1023;
    let is_negative = d_bits & (1 << 63) != 0;
    if (0..52).contains(&exponent) {
        let mask = SIGNIF_BIT_MASK >> exponent;
        let r = (((d_bits & SIGNIF_BIT_MASK) | FRACT_HOB) >> (EXP_SHIFT - exponent)) as i32;
        if is_negative {
            if mask & d_bits == 0 {
                -r
            } else {
                -r - 1
            }
        } else {
            r
        }
    } else if exponent < 0 {
        if d_bits & !(1 << 63) == 0 || !is_negative {
            0
        } else {
            -1
        }
    } else {
        d as i32
    }
}

/// `BinaryToASCIIBuffer.developLongDigits(decExponent, lvalue, insignificantDigits)`.
fn develop_long_digits(mut dec_exponent: i32, mut lvalue: i64, insignificant: i32) -> Conv {
    if insignificant != 0 {
        // discard non-significant low-order bits, while rounding, up to the insignificant value
        let pow10 = long_5_pow(insignificant as usize) << insignificant;
        let residue = lvalue % pow10;
        lvalue /= pow10;
        dec_exponent += insignificant;
        if residue >= pow10 >> 1 {
            lvalue += 1;
        }
    }
    // (the digits are produced from the last to the first)
    let mut rev: Vec<u8> = Vec::new();
    let mut c = (lvalue % 10) as i32;
    lvalue /= 10;
    while c == 0 {
        dec_exponent += 1;
        c = (lvalue % 10) as i32;
        lvalue /= 10;
    }
    while lvalue != 0 {
        rev.push(c as u8 + b'0');
        dec_exponent += 1;
        c = (lvalue % 10) as i32;
        lvalue /= 10;
    }
    rev.push(c as u8 + b'0');
    rev.reverse();
    Conv { digits: rev, dec_exponent: dec_exponent + 1 }
}

/// The digit loop of `dtoa` when everything fits an `int` / a `long` (Java integer arithmetic: wrapping).
macro_rules! small_digits {
    ($t:ty, $b:expr, $s:expr, $m:expr, $dec_exp:ident) => {{
        let mut b: $t = $b;
        let s: $t = $s;
        let mut m: $t = $m;
        let tens: $t = s.wrapping_mul(10);
        let mut digits: Vec<u8> = Vec::new();
        // the first iteration: when the estimate was too high the quotient is zero and is discarded
        let mut q = b.wrapping_div(s);
        b = b.wrapping_rem(s).wrapping_mul(10);
        m = m.wrapping_mul(10);
        let mut low = b < m;
        let mut high = b.wrapping_add(m) > tens;
        if q == 0 && !high {
            $dec_exp -= 1;
        } else {
            digits.push(b'0'.wrapping_add(q as u8));
        }
        // (the Java format needs a digit after the point: E-form needs two digits)
        if !(-3..8).contains(&$dec_exp) {
            high = false;
            low = false;
        }
        while !low && !high {
            q = b.wrapping_div(s);
            b = b.wrapping_rem(s).wrapping_mul(10);
            m = m.wrapping_mul(10);
            if m > 0 {
                low = b < m;
                high = b.wrapping_add(m) > tens;
            } else {
                // m overflowed
                low = true;
                high = true;
            }
            digits.push(b'0'.wrapping_add(q as u8));
        }
        let diff = b.wrapping_shl(1).wrapping_sub(tens) as i64;
        (digits, low, high, diff)
    }};
}

/// `BinaryToASCIIBuffer.dtoa(binExp, fractBits, nSignificantBits, true)`.
fn dtoa(bin_exp: i32, mut fract_bits: u64, n_significant_bits: i32) -> Conv {
    let tail_zeros = fract_bits.trailing_zeros() as i32;
    // number of significant bits to the right of the point
    let n_fract_bits = EXP_SHIFT + 1 - tail_zeros;
    let n_tiny_bits = 0.max(n_fract_bits - bin_exp - 1);
    if (MIN_SMALL_BIN_EXP..=MAX_SMALL_BIN_EXP).contains(&bin_exp)
        && (n_tiny_bits as usize) < N_5_BITS.len()
        && n_fract_bits + N_5_BITS[n_tiny_bits as usize] < 64
        && n_tiny_bits == 0
    {
        // an integer: its digits, the insignificant low ones rounded off
        let insignificant = if bin_exp > n_significant_bits { insignificant_digits_for_pow2(bin_exp - n_significant_bits - 1) } else { 0 };
        if bin_exp >= EXP_SHIFT {
            fract_bits <<= bin_exp - EXP_SHIFT;
        } else {
            fract_bits >>= EXP_SHIFT - bin_exp;
        }
        return develop_long_digits(0, fract_bits as i64, insignificant);
    }
    // the hard case: d = (B / S) * 10^decExp, 1 <= B / S < 10; M is half an ulp scaled like B
    let mut dec_exp = estimate_dec_exp(fract_bits, bin_exp);
    let b5 = 0.max(-dec_exp);
    let mut b2 = b5 + n_tiny_bits + bin_exp;
    let s5 = 0.max(dec_exp);
    let mut s2 = s5 + n_tiny_bits;
    let m5 = b5;
    let mut m2 = b2 - n_significant_bits;
    // (the trailing zero bits are shifted out)
    fract_bits >>= tail_zeros;
    b2 -= n_fract_bits - 1;
    let common2 = b2.min(s2);
    b2 -= common2;
    s2 -= common2;
    m2 -= common2;
    // (for an exact power of two the next smaller number is only half as far away)
    if n_fract_bits == 1 {
        m2 -= 1;
    }
    if m2 < 0 {
        // M cannot be scaled down far enough: the others are scaled up
        b2 -= m2;
        s2 -= m2;
        m2 = 0;
    }
    let b_bits = n_fract_bits + b2 + if (b5 as usize) < N_5_BITS.len() { N_5_BITS[b5 as usize] } else { b5 * 3 };
    let ten_s_bits = s2 + 1 + if ((s5 + 1) as usize) < N_5_BITS.len() { N_5_BITS[(s5 + 1) as usize] } else { (s5 + 1) * 3 };
    let (digits, low, high, diff, dec_exp) = if b_bits < 64 && ten_s_bits < 64 {
        let (digits, l, h, d) = if b_bits < 32 && ten_s_bits < 32 {
            let b = (fract_bits as i32).wrapping_mul(5i32.pow(b5 as u32)).wrapping_shl(b2 as u32);
            let s = 5i32.pow(s5 as u32).wrapping_shl(s2 as u32);
            let m = 5i32.pow(m5 as u32).wrapping_shl(m2 as u32);
            small_digits!(i32, b, s, m, dec_exp)
        } else {
            let b = (fract_bits as i64).wrapping_mul(long_5_pow(b5 as usize)).wrapping_shl(b2 as u32);
            let s = long_5_pow(s5 as usize).wrapping_shl(s2 as u32);
            let m = long_5_pow(m5 as usize).wrapping_shl(m2 as u32);
            small_digits!(i64, b, s, m, dec_exp)
        };
        (digits, l, h, d, dec_exp)
    } else {
        // FDBigInteger arithmetic
        let s = Big::mul_pow52(1, s5, s2);
        let mut b = Big::mul_pow52(fract_bits, b5, b2);
        let mut m = Big::mul_pow52(1, m5 + 1, m2 + 1);
        let ten_s = Big::mul_pow52(1, s5 + 1, s2 + 1);
        let mut digits: Vec<u8> = Vec::new();
        let mut q = b.quo_rem_iteration(&s);
        let mut l = b.cmp(&m) == Ordering::Less;
        // (`tenSval.addAndCmp(Bval, Mval) <= 0`: tens <= b + m)
        let mut h = ten_s.cmp(&b.add(&m)) != Ordering::Greater;
        if q == 0 && !h {
            dec_exp -= 1;
        } else {
            digits.push(b'0'.wrapping_add(q as u8));
        }
        if !(-3..8).contains(&dec_exp) {
            h = false;
            l = false;
        }
        while !l && !h {
            q = b.quo_rem_iteration(&s);
            m.mul_small(10);
            l = b.cmp(&m) == Ordering::Less;
            h = ten_s.cmp(&b.add(&m)) != Ordering::Greater;
            digits.push(b'0'.wrapping_add(q as u8));
        }
        let mut d = 0i64;
        if h && l {
            b.shl(1);
            d = match b.cmp(&ten_s) {
                Ordering::Less => -1,
                Ordering::Equal => 0,
                Ordering::Greater => 1,
            };
        }
        (digits, l, h, d, dec_exp)
    };
    let mut conv = Conv { digits, dec_exponent: dec_exp + 1 };
    conv.finish(low, high, diff);
    conv
}

/// `FloatingDecimal.BinaryToASCIIBuffer.getChars` (the Java format of `toJavaFormatString`).
fn java_format(negative: bool, conv: &Conv) -> String {
    let mut out = String::new();
    if negative {
        out.push('-');
    }
    let digits = std::str::from_utf8(&conv.digits).expect("ascii digits");
    let n = digits.len();
    let e = conv.dec_exponent;
    if (1..8).contains(&e) {
        // digits.digits
        let eu = e as usize;
        let char_length = n.min(eu);
        out.push_str(&digits[..char_length]);
        if char_length < eu {
            out.push_str(&"0".repeat(eu - char_length));
            out.push_str(".0");
        } else {
            out.push('.');
            if char_length < n {
                out.push_str(&digits[char_length..]);
            } else {
                out.push('0');
            }
        }
    } else if (-2..=0).contains(&e) {
        out.push_str("0.");
        out.push_str(&"0".repeat((-e) as usize));
        out.push_str(digits);
    } else {
        out.push_str(&digits[..1]);
        out.push('.');
        if n > 1 {
            out.push_str(&digits[1..]);
        } else {
            out.push('0');
        }
        out.push('E');
        out.push_str(&(e - 1).to_string());
    }
    out
}

/// `Double.toString(d)`.
pub fn double_to_string(d: f64) -> String {
    let bits = d.to_bits();
    let negative = bits >> 63 != 0;
    let mut fract_bits = bits & SIGNIF_BIT_MASK;
    let mut bin_exp = ((bits >> EXP_SHIFT) & 0x7ff) as i32;
    if bin_exp == 0x7ff {
        return if fract_bits != 0 {
            "NaN".into()
        } else if negative {
            "-Infinity".into()
        } else {
            "Infinity".into()
        };
    }
    let n_significant_bits;
    if bin_exp == 0 {
        if fract_bits == 0 {
            return if negative { "-0.0".into() } else { "0.0".into() };
        }
        let leading_zeros = fract_bits.leading_zeros() as i32;
        let shift = leading_zeros - (63 - EXP_SHIFT);
        fract_bits <<= shift;
        bin_exp = 1 - shift;
        n_significant_bits = 64 - leading_zeros;
    } else {
        fract_bits |= FRACT_HOB;
        n_significant_bits = EXP_SHIFT + 1;
    }
    bin_exp -= 1023;
    java_format(negative, &dtoa(bin_exp, fract_bits, n_significant_bits))
}

/// `Float.toString(f)`.
pub fn float_to_string(f: f32) -> String {
    const SINGLE_EXP_SHIFT: i32 = 23;
    let bits = f.to_bits();
    let negative = bits >> 31 != 0;
    let mut fract_bits = (bits & 0x7f_ffff) as u64;
    let mut bin_exp = ((bits >> SINGLE_EXP_SHIFT) & 0xff) as i32;
    if bin_exp == 0xff {
        return if fract_bits != 0 {
            "NaN".into()
        } else if negative {
            "-Infinity".into()
        } else {
            "Infinity".into()
        };
    }
    let n_significant_bits;
    if bin_exp == 0 {
        if fract_bits == 0 {
            return if negative { "-0.0".into() } else { "0.0".into() };
        }
        let leading_zeros = (fract_bits as u32).leading_zeros() as i32;
        let shift = leading_zeros - (31 - SINGLE_EXP_SHIFT);
        fract_bits <<= shift;
        bin_exp = 1 - shift;
        n_significant_bits = 32 - leading_zeros;
    } else {
        fract_bits |= 1 << SINGLE_EXP_SHIFT;
        n_significant_bits = SINGLE_EXP_SHIFT + 1;
    }
    bin_exp -= 127;
    java_format(negative, &dtoa(bin_exp, fract_bits << (EXP_SHIFT - SINGLE_EXP_SHIFT), n_significant_bits))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn doubles_print_as_jdk8() {
        for (v, s) in [
            (1.0, "1.0"),
            (0.1, "0.1"),
            (100.0, "100.0"),
            (1234567.0, "1234567.0"),
            (1.0e7, "1.0E7"),
            (12345678.9, "1.23456789E7"),
            (0.001, "0.001"),
            (0.0001, "1.0E-4"),
            (1.234e-5, "1.234E-5"),
            (-2.5, "-2.5"),
            (3.25, "3.25"),
            (1.5e23, "1.5E23"),
            (9.223372036854776e18, "9.223372036854776E18"),
            (1.0e300, "1.0E300"),
            (f64::MIN_POSITIVE, "2.2250738585072014E-308"),
            (f64::MAX, "1.7976931348623157E308"),
            (5e-324, "4.9E-324"),
            (2.82879384806159e17, "2.82879384806159008E17"),
            (123456789012345680.0, "1.2345678901234568E17"),
            (0.3, "0.3"),
            (1.0 / 3.0, "0.3333333333333333"),
            (2.0 / 3.0, "0.6666666666666666"),
        ] {
            assert_eq!(double_to_string(v), s, "{v:e}");
        }
    }

    #[test]
    fn floats_print_as_jdk8() {
        for (v, s) in [(1.0f32, "1.0"), (0.1, "0.1"), (3.4028235e38, "3.4028235E38"), (1.4e-45, "1.4E-45"), (16777216.0, "1.6777216E7"), (0.5, "0.5")] {
            assert_eq!(float_to_string(v), s);
        }
    }
}
