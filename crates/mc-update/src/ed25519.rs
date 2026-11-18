//! Ed25519 (RFC 8032) with no dependencies: [`verify`] is what the game uses; signing exists only under the `test-signing` feature (and in this
//! file's tests), for the tests that need a signed bundle. The real signing is `tools/scripts/update_sign.py`, which this file is checked
//! against (the RFC's test vectors and a signature made by that script).
//!
//! Numbers are 256-bit little-endian `[u64; 4]`. The field mod p = 2^255 - 19 has a fast multiplication; the scalars mod L (only used when
//! signing) use plain double-and-add. Verification handles public data only, so nothing here is constant time.

use crate::sha::sha512;
use std::cmp::Ordering;

type U = [u64; 4];

const ZERO: U = [0; 4];
const ONE: U = [1, 0, 0, 0];
/// p = 2^255 - 19.
const P: U = [0xffff_ffff_ffff_ffed, u64::MAX, u64::MAX, 0x7fff_ffff_ffff_ffff];
/// The group order L = 2^252 + 27742317777372353535851937790883648493.
const L: U = [0x5812_631a_5cf5_d3ed, 0x14de_f9de_a2f7_9cd6, 0, 0x1000_0000_0000_0000];

fn cmp(a: &U, b: &U) -> Ordering {
    for i in (0..4).rev() {
        match a[i].cmp(&b[i]) {
            Ordering::Equal => {}
            o => return o,
        }
    }
    Ordering::Equal
}

fn add_raw(a: &U, b: &U) -> (U, bool) {
    let mut r = [0u64; 4];
    let mut c = false;
    for i in 0..4 {
        let (s1, c1) = a[i].overflowing_add(b[i]);
        let (s2, c2) = s1.overflowing_add(c as u64);
        r[i] = s2;
        c = c1 || c2;
    }
    (r, c)
}

fn sub_raw(a: &U, b: &U) -> (U, bool) {
    let mut r = [0u64; 4];
    let mut bw = false;
    for i in 0..4 {
        let (s1, b1) = a[i].overflowing_sub(b[i]);
        let (s2, b2) = s1.overflowing_sub(bw as u64);
        r[i] = s2;
        bw = b1 || b2;
    }
    (r, bw)
}

fn from_le(b: &[u8]) -> U {
    let mut r = [0u64; 4];
    for (i, limb) in r.iter_mut().enumerate() {
        let mut w = [0u8; 8];
        w.copy_from_slice(&b[i * 8..i * 8 + 8]);
        *limb = u64::from_le_bytes(w);
    }
    r
}

fn to_le(a: &U) -> [u8; 32] {
    let mut out = [0u8; 32];
    for (i, limb) in a.iter().enumerate() {
        out[i * 8..i * 8 + 8].copy_from_slice(&limb.to_le_bytes());
    }
    out
}

fn bit(bytes: &[u8], i: usize) -> bool {
    (bytes[i / 8] >> (i % 8)) & 1 == 1
}

/// `a >> n` for n < 64.
fn shr(a: &U, n: u32) -> U {
    let mut r = [0u64; 4];
    for i in 0..4 {
        r[i] = a[i] >> n;
        if i < 3 {
            r[i] |= a[i + 1] << (64 - n);
        }
    }
    r
}

/// a * b mod p, a and b below p.
fn mul_p(a: &U, b: &U) -> U {
    let mut t = [0u64; 8];
    for i in 0..4 {
        let mut carry = 0u128;
        for j in 0..4 {
            let cur = t[i + j] as u128 + (a[i] as u128) * (b[j] as u128) + carry;
            t[i + j] = cur as u64;
            carry = cur >> 64;
        }
        t[i + 4] = carry as u64;
    }
    // 2^256 = 38 (mod p): lo + 38 * hi
    let mut res = [0u64; 4];
    let mut carry = 0u128;
    for i in 0..4 {
        let cur = t[i] as u128 + (t[i + 4] as u128) * 38 + carry;
        res[i] = cur as u64;
        carry = cur >> 64;
    }
    let mut extra = carry as u64;
    while extra != 0 {
        let mut c = (extra as u128) * 38;
        for limb in res.iter_mut() {
            let cur = *limb as u128 + c;
            *limb = cur as u64;
            c = cur >> 64;
        }
        extra = c as u64;
    }
    while cmp(&res, &P) != Ordering::Less {
        res = sub_raw(&res, &P).0;
    }
    res
}

/// Arithmetic modulo a prime below 2^255.
#[derive(Clone, Copy)]
struct Field {
    m: U,
    is_p: bool,
}

impl Field {
    fn add(&self, a: &U, b: &U) -> U {
        let (s, c) = add_raw(a, b);
        if c || cmp(&s, &self.m) != Ordering::Less {
            sub_raw(&s, &self.m).0
        } else {
            s
        }
    }

    fn sub(&self, a: &U, b: &U) -> U {
        let (d, bw) = sub_raw(a, b);
        if bw {
            add_raw(&d, &self.m).0
        } else {
            d
        }
    }

    fn neg(&self, a: &U) -> U {
        self.sub(&ZERO, a)
    }

    fn mul(&self, a: &U, b: &U) -> U {
        if self.is_p {
            return mul_p(a, b);
        }
        let mut r = ZERO;
        for i in (0..256).rev() {
            r = self.add(&r, &r);
            if (b[i / 64] >> (i % 64)) & 1 == 1 {
                r = self.add(&r, a);
            }
        }
        r
    }

    fn pow(&self, a: &U, e: &U) -> U {
        let mut r = ONE;
        for i in (0..256).rev() {
            r = self.mul(&r, &r);
            if (e[i / 64] >> (i % 64)) & 1 == 1 {
                r = self.mul(&r, a);
            }
        }
        r
    }

    fn inv(&self, a: &U) -> U {
        let e = sub_raw(&self.m, &[2, 0, 0, 0]).0;
        self.pow(a, &e)
    }

    /// The little-endian number `le` (any length) reduced mod the prime.
    #[cfg_attr(not(any(test, feature = "test-signing")), allow(dead_code))]
    fn reduce_bytes(&self, le: &[u8]) -> U {
        let mut acc = ZERO;
        for i in (0..le.len() * 8).rev() {
            acc = self.add(&acc, &acc);
            if bit(le, i) {
                acc = self.add(&acc, &ONE);
            }
        }
        acc
    }
}

/// A point in extended coordinates (x, y, z, t = xy/z).
#[derive(Clone, Copy)]
struct Pt {
    x: U,
    y: U,
    z: U,
    t: U,
}

struct Curve {
    f: Field,
    d: U,
    d2: U,
    sqrt_m1: U,
}

impl Curve {
    fn new() -> Self {
        let f = Field { m: P, is_p: true };
        let d = f.mul(&f.neg(&[121665, 0, 0, 0]), &f.inv(&[121666, 0, 0, 0]));
        let d2 = f.add(&d, &d);
        let e = shr(&sub_raw(&P, &ONE).0, 2);
        let sqrt_m1 = f.pow(&[2, 0, 0, 0], &e);
        Self { f, d, d2, sqrt_m1 }
    }

    fn identity() -> Pt {
        Pt { x: ZERO, y: ONE, z: ONE, t: ZERO }
    }

    /// The complete addition of the twisted Edwards curve (it doubles too).
    fn add(&self, p: &Pt, q: &Pt) -> Pt {
        let f = &self.f;
        let a = f.mul(&f.sub(&p.y, &p.x), &f.sub(&q.y, &q.x));
        let b = f.mul(&f.add(&p.y, &p.x), &f.add(&q.y, &q.x));
        let c = f.mul(&f.mul(&p.t, &self.d2), &q.t);
        let d = f.mul(&f.add(&p.z, &p.z), &q.z);
        let (e, ff, g, h) = (f.sub(&b, &a), f.sub(&d, &c), f.add(&d, &c), f.add(&b, &a));
        Pt { x: f.mul(&e, &ff), y: f.mul(&g, &h), z: f.mul(&ff, &g), t: f.mul(&e, &h) }
    }

    /// k * p, k a little-endian number of any length.
    fn mul(&self, p: &Pt, k: &[u8]) -> Pt {
        let mut q = Self::identity();
        for i in (0..k.len() * 8).rev() {
            q = self.add(&q, &q);
            if bit(k, i) {
                q = self.add(&q, p);
            }
        }
        q
    }

    fn recover_x(&self, y: &U, sign: bool) -> Option<U> {
        let f = &self.f;
        if cmp(y, &P) != Ordering::Less {
            return None;
        }
        let yy = f.mul(y, y);
        let x2 = f.mul(&f.sub(&yy, &ONE), &f.inv(&f.add(&f.mul(&self.d, &yy), &ONE)));
        if x2 == ZERO {
            return if sign { None } else { Some(ZERO) };
        }
        // x = x2^((p + 3) / 8)
        let e = shr(&add_raw(&P, &[3, 0, 0, 0]).0, 3);
        let mut x = f.pow(&x2, &e);
        if f.mul(&x, &x) != x2 {
            x = f.mul(&x, &self.sqrt_m1);
        }
        if f.mul(&x, &x) != x2 {
            return None;
        }
        if (x[0] & 1 == 1) != sign {
            x = f.sub(&P, &x);
        }
        Some(x)
    }

    fn base(&self) -> Pt {
        let f = &self.f;
        let y = f.mul(&[4, 0, 0, 0], &f.inv(&[5, 0, 0, 0]));
        let x = self.recover_x(&y, false).expect("the base point exists");
        Pt { x, y, z: ONE, t: f.mul(&x, &y) }
    }

    fn decompress(&self, s: &[u8; 32]) -> Option<Pt> {
        let sign = s[31] >> 7 == 1;
        let mut b = *s;
        b[31] &= 0x7f;
        let y = from_le(&b);
        let x = self.recover_x(&y, sign)?;
        Some(Pt { x, y, z: ONE, t: self.f.mul(&x, &y) })
    }

    fn compress(&self, p: &Pt) -> [u8; 32] {
        let zinv = self.f.inv(&p.z);
        let (x, y) = (self.f.mul(&p.x, &zinv), self.f.mul(&p.y, &zinv));
        let mut out = to_le(&y);
        out[31] |= ((x[0] & 1) as u8) << 7;
        out
    }
}

/// Whether `sig` is a valid Ed25519 signature of `msg` under the public key.
pub fn verify(public: &[u8; 32], msg: &[u8], sig: &[u8; 64]) -> bool {
    let c = Curve::new();
    let Some(a) = c.decompress(public) else { return false };
    let mut rs = [0u8; 32];
    rs.copy_from_slice(&sig[..32]);
    let Some(r) = c.decompress(&rs) else { return false };
    let s_bytes = &sig[32..];
    if cmp(&from_le(s_bytes), &L) != Ordering::Less {
        return false;
    }
    let h = sha512(&[&rs, public, msg]);
    let sb = c.mul(&c.base(), s_bytes);
    let rhs = c.add(&r, &c.mul(&a, &h));
    c.compress(&sb) == c.compress(&rhs)
}

/// The public key of a 32-byte seed. Test use only.
#[cfg(any(test, feature = "test-signing"))]
pub fn public_key(seed: &[u8; 32]) -> [u8; 32] {
    let c = Curve::new();
    let (a, _) = expand(seed);
    c.compress(&c.mul(&c.base(), &a))
}

#[cfg(any(test, feature = "test-signing"))]
fn expand(seed: &[u8; 32]) -> ([u8; 32], [u8; 32]) {
    let h = sha512(&[seed]);
    let mut a = [0u8; 32];
    a.copy_from_slice(&h[..32]);
    a[0] &= 248;
    a[31] &= 127;
    a[31] |= 64;
    let mut prefix = [0u8; 32];
    prefix.copy_from_slice(&h[32..]);
    (a, prefix)
}

/// Signs `msg` with the seed. Test use only (not constant time): the real signing is `tools/scripts/update_sign.py`.
#[cfg(any(test, feature = "test-signing"))]
pub fn sign(seed: &[u8; 32], msg: &[u8]) -> [u8; 64] {
    let c = Curve::new();
    let order = Field { m: L, is_p: false };
    let (a, prefix) = expand(seed);
    let pub_a = c.compress(&c.mul(&c.base(), &a));
    let r = order.reduce_bytes(&sha512(&[&prefix, msg]));
    let rs = c.compress(&c.mul(&c.base(), &to_le(&r)));
    let h = order.reduce_bytes(&sha512(&[&rs, &pub_a, msg]));
    let s = order.add(&r, &order.mul(&h, &order.reduce_bytes(&a)));
    let mut sig = [0u8; 64];
    sig[..32].copy_from_slice(&rs);
    sig[32..].copy_from_slice(&to_le(&s));
    sig
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sha::{hex, unhex32};

    fn unhex(s: &str) -> Vec<u8> {
        (0..s.len() / 2).map(|i| u8::from_str_radix(&s[i * 2..i * 2 + 2], 16).unwrap()).collect()
    }

    /// RFC 8032 section 7.1, tests 1 and 2.
    const VECTORS: [(&str, &str, &str, &str); 2] = [
        (
            "9d61b19deffd5a60ba844af492ec2cc44449c5697b326919703bac031cae7f60",
            "d75a980182b10ab7d54bfed3c964073a0ee172f3daa62325af021a68f707511a",
            "",
            "e5564300c360ac729086e2cc806e828a84877f1eb8e5d974d873e065224901555fb8821590a33bacc61e39701cf9b46bd25bf5f0595bbe24655141438e7a100b",
        ),
        (
            "4ccd089b28ff96da9db6c346ec114e0f5b8a319f35aba624da8cf6ed4fb8a6fb",
            "3d4017c3e843895a92b70aa74d1b7ebc9c982ccf2ec4968cc0cd55f12af4660c",
            "72",
            "92a009a9f0d4cab8720e820b5f642540a2b27b5416503f8fb3762223ebdb69da085ac1e43e15996e458f3613d0f11d8c387b2eaeb4302aeeb00d291612bb0c00",
        ),
    ];

    #[test]
    fn the_rfc_vectors_verify_and_sign() {
        for (seed, public, msg, sig) in VECTORS {
            let seed = unhex32(seed).unwrap();
            let public: [u8; 32] = unhex(public).try_into().unwrap();
            let msg = unhex(msg);
            let sig: [u8; 64] = unhex(sig).try_into().unwrap();
            assert_eq!(public_key(&seed), public);
            assert_eq!(sign(&seed, &msg), sig, "signing reproduces the RFC signature");
            assert!(verify(&public, &msg, &sig));
        }
    }

    #[test]
    fn a_changed_message_signature_or_key_does_not_verify() {
        let (seed, public, msg, sig) = VECTORS[1];
        let _ = seed;
        let public: [u8; 32] = unhex(public).try_into().unwrap();
        let msg = unhex(msg);
        let sig: [u8; 64] = unhex(sig).try_into().unwrap();
        assert!(verify(&public, &msg, &sig));
        assert!(!verify(&public, b"\x73", &sig), "another message");
        let mut bad = sig;
        bad[10] ^= 1;
        assert!(!verify(&public, &msg, &bad), "a flipped bit in R");
        let mut bad = sig;
        bad[40] ^= 1;
        assert!(!verify(&public, &msg, &bad), "a flipped bit in S");
        let other: [u8; 32] = unhex(VECTORS[0].1).try_into().unwrap();
        assert!(!verify(&other, &msg, &sig), "another key");
        assert!(!verify(&[0xff; 32], &msg, &sig), "a key that is no point");
        let mut big_s = sig;
        big_s[32..].copy_from_slice(&to_le(&L));
        assert!(!verify(&public, &msg, &big_s), "S not below L");
    }

    /// Made by `tools/scripts/update_sign.py` (seed = bytes 0..32): the Python signer and this verifier agree.
    #[test]
    fn a_signature_made_by_update_sign_py_verifies() {
        let seed: [u8; 32] = std::array::from_fn(|i| i as u8);
        let public = public_key(&seed);
        assert_eq!(hex(&public), PY_PUBLIC);
        let sig: [u8; 64] = unhex(PY_SIG).try_into().unwrap();
        assert!(verify(&public, b"mc-update python signature", &sig));
    }

    const PY_PUBLIC: &str = "03a107bff3ce10be1d70dd18e74bc09967e4d6309ba50d5f1ddc8664125531b8";
    const PY_SIG: &str = "6ce00c6111c25c9b6731a691e8a30cabc718e1066688ff361ec2d9786d99e14b6557eabca93047a4f97b9153592f3ed23cf8b6fe5db351d365f84f43b4f3a305";

    #[test]
    fn the_field_multiplication_matches_the_slow_one() {
        // (p - 1)^2 = 1, and a few products that need the double fold
        let f = Field { m: P, is_p: true };
        let slow = Field { m: P, is_p: false };
        let pm1 = sub_raw(&P, &ONE).0;
        assert_eq!(f.mul(&pm1, &pm1), ONE);
        let a: U = [0x0123_4567_89ab_cdef, 0xfedc_ba98_7654_3210, 0xdead_beef_cafe_f00d, 0x7123_4567_89ab_cdef];
        let b: U = [u64::MAX, u64::MAX, u64::MAX, 0x7fff_ffff_ffff_fff0];
        for (x, y) in [(a, b), (b, b), (a, a), (pm1, a)] {
            assert_eq!(f.mul(&x, &y), slow.mul(&x, &y));
        }
    }
}
