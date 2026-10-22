//! Java strings: sequences of UTF-16 code units (lone surrogates allowed), with `String.hashCode()` and the
//! modified UTF-8 of `DataOutput.writeUTF` / `DataInput.readUTF`.

use std::fmt;

#[derive(Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct JString(pub Vec<u16>);

impl Clone for JString {
    fn clone(&self) -> Self {
        Self(self.0.clone())
    }

    /// Reuses the buffer (`Entity::clone_from`: the entity tick's scratch copy).
    fn clone_from(&mut self, source: &Self) {
        self.0.clone_from(&source.0);
    }
}

impl JString {
    pub fn new() -> Self {
        Self(Vec::new())
    }

    pub fn units(&self) -> &[u16] {
        &self.0
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// `String.hashCode()`: `s[0]*31^(n-1) + ... + s[n-1]` with int overflow.
    pub fn hash_code(&self) -> i32 {
        self.0.iter().fold(0i32, |h, &c| h.wrapping_mul(31).wrapping_add(c as i32))
    }

    /// Lossy conversion for display (lone surrogates become U+FFFD).
    pub fn to_string_lossy(&self) -> String {
        String::from_utf16_lossy(&self.0)
    }

    /// Number of bytes `writeUTF` would produce for the characters (excluding the 2-byte length prefix).
    pub fn modified_utf8_len(&self) -> usize {
        self.0
            .iter()
            .map(|&c| match c {
                0x0001..=0x007F => 1,
                0x0800..=0xFFFF => 3,
                _ => 2, // 0x0000 and 0x0080..=0x07FF
            })
            .sum()
    }

    /// `DataOutputStream.writeUTF` body: errors with `UTFDataFormatException` above 65535 encoded bytes
    /// (nothing is written in that case).
    pub fn write_modified_utf8(&self, out: &mut Vec<u8>) -> Result<(), crate::io::JavaIoError> {
        let len = self.modified_utf8_len();
        if len > 65535 {
            return Err(crate::io::JavaIoError::UtfDataFormat);
        }
        out.extend_from_slice(&(len as u16).to_be_bytes());
        for &c in &self.0 {
            match c {
                0x0001..=0x007F => out.push(c as u8),
                0x0800..=0xFFFF => {
                    out.push(0xE0 | ((c >> 12) & 0x0F) as u8);
                    out.push(0x80 | ((c >> 6) & 0x3F) as u8);
                    out.push(0x80 | (c & 0x3F) as u8);
                }
                _ => {
                    out.push(0xC0 | ((c >> 6) & 0x1F) as u8);
                    out.push(0x80 | (c & 0x3F) as u8);
                }
            }
        }
        Ok(())
    }

    /// `DataInputStream.readUTF` decoding of an already-read byte array (JDK 8 algorithm: overlong forms are
    /// accepted, 4-byte leads and stray continuation bytes are rejected).
    pub fn from_modified_utf8(bytes: &[u8]) -> Result<Self, crate::io::JavaIoError> {
        use crate::io::JavaIoError::UtfDataFormat;
        let len = bytes.len();
        let mut out = Vec::with_capacity(len);
        let mut count = 0usize;
        while count < len {
            let c = bytes[count] as u16;
            match c >> 4 {
                0..=7 => {
                    count += 1;
                    out.push(c);
                }
                12 | 13 => {
                    count += 2;
                    if count > len {
                        return Err(UtfDataFormat);
                    }
                    let c2 = bytes[count - 1] as u16;
                    if c2 & 0xC0 != 0x80 {
                        return Err(UtfDataFormat);
                    }
                    out.push(((c & 0x1F) << 6) | (c2 & 0x3F));
                }
                14 => {
                    count += 3;
                    if count > len {
                        return Err(UtfDataFormat);
                    }
                    let c2 = bytes[count - 2] as u16;
                    let c3 = bytes[count - 1] as u16;
                    if c2 & 0xC0 != 0x80 || c3 & 0xC0 != 0x80 {
                        return Err(UtfDataFormat);
                    }
                    out.push(((c & 0x0F) << 12) | ((c2 & 0x3F) << 6) | (c3 & 0x3F));
                }
                _ => return Err(UtfDataFormat),
            }
        }
        Ok(Self(out))
    }
}

/// The name of the JVM's default charset (`file.encoding`) on the platform the port runs on, as `Charset.defaultCharset().name()`
/// says on a Java 8 JVM there: windows-1252 on Windows (a Western locale), UTF-8 elsewhere. Like `java.lang.Math` (D240), what
/// `new String(bytes)` makes of bytes depends on the machine; the oracle records the charset of the machine it ran on.
pub const DEFAULT_CHARSET: &str = if cfg!(windows) { "windows-1252" } else { "UTF-8" };

/// windows-1252 bytes 0x80..=0x9F as Java's `MS1252` decodes them (0: not defined, U+FFFD).
const CP1252_HIGH: [u16; 32] = [
    0x20AC, 0, 0x201A, 0x0192, 0x201E, 0x2026, 0x2020, 0x2021, 0x02C6, 0x2030, 0x0160, 0x2039, 0x0152, 0, 0x017D, 0, 0, 0x2018, 0x2019, 0x201C, 0x201D,
    0x2022, 0x2013, 0x2014, 0x02DC, 0x2122, 0x0161, 0x203A, 0x0153, 0, 0x017E, 0x0178,
];

impl JString {
    /// `new String(bytes)`: the bytes decoded with the JVM's default charset ([`DEFAULT_CHARSET`]); a byte the charset does not
    /// map becomes U+FFFD. (UTF-8: a malformed sequence becomes one U+FFFD per maximal subpart, as the JDK's decoder does for
    /// the sequences a client can send; only checked against a windows-1252 JVM.)
    pub fn from_default_charset(bytes: &[u8]) -> Self {
        if cfg!(windows) {
            Self(
                bytes
                    .iter()
                    .map(|&b| match b {
                        0x80..=0x9F => match CP1252_HIGH[(b - 0x80) as usize] {
                            0 => 0xFFFD,
                            u => u,
                        },
                        _ => b as u16,
                    })
                    .collect(),
            )
        } else {
            Self(String::from_utf8_lossy(bytes).encode_utf16().collect())
        }
    }
}

impl JString {
    /// `string.getBytes()`: the characters encoded with the JVM's default charset ([`DEFAULT_CHARSET`]); a character the charset
    /// cannot encode becomes `?` (windows-1252: the C1 controls U+0080..U+009F and everything past U+FFFF's table; UTF-8 encodes
    /// every character a `&str` can hold).
    pub fn to_default_charset(s: &str) -> Vec<u8> {
        if !cfg!(windows) {
            return s.as_bytes().to_vec();
        }
        let mut out = Vec::with_capacity(s.len());
        for c in s.chars() {
            let u = c as u32;
            out.push(match u {
                0..=0x7F | 0xA0..=0xFF => u as u8,
                _ => match CP1252_HIGH.iter().position(|&h| h != 0 && h as u32 == u) {
                    Some(p) => 0x80 + p as u8,
                    None => b'?',
                },
            });
        }
        out
    }
}

impl From<&str> for JString {
    fn from(s: &str) -> Self {
        Self(s.encode_utf16().collect())
    }
}

impl fmt::Debug for JString {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:?}", self.to_string_lossy())
    }
}

impl fmt::Display for JString {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.to_string_lossy())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_string_of_bytes_uses_the_platform_charset() {
        assert_eq!(JString::from_default_charset(b"Cafe").to_string_lossy(), "Cafe");
        if cfg!(windows) {
            assert_eq!(DEFAULT_CHARSET, "windows-1252");
            // E9 is e acute, 80 the euro sign, A7 the section sign; 81 and 8D are not defined
            assert_eq!(JString::from_default_charset(&[0x43, 0xE9, 0x80, 0xA7, 0x81, 0x8D]).units(), &[0x43, 0xE9, 0x20AC, 0xA7, 0xFFFD, 0xFFFD]);
            // two bytes are two characters
            assert_eq!(JString::from_default_charset(&[0xC3, 0xA9]).units(), &[0xC3, 0xA9]);
            // getBytes(): e acute is one byte, the euro sign 0x80, a C1 control and a character outside the table are `?`
            assert_eq!(JString::to_default_charset("Caf\u{e9}\u{20ac}\u{85}\u{4e2d}"), vec![0x43, 0x61, 0x66, 0xE9, 0x80, b'?', b'?']);
        } else {
            assert_eq!(JString::to_default_charset("Caf\u{e9}"), vec![0x43, 0x61, 0x66, 0xC3, 0xA9]);
            assert_eq!(DEFAULT_CHARSET, "UTF-8");
            assert_eq!(JString::from_default_charset(&[0xC3, 0xA9]).units(), &[0xE9]);
            assert_eq!(JString::from_default_charset(&[0xE9]).units(), &[0xFFFD]);
        }
    }
}
