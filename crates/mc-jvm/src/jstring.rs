//! Java strings: sequences of UTF-16 code units (lone surrogates allowed), with `String.hashCode()` and the
//! modified UTF-8 of `DataOutput.writeUTF` / `DataInput.readUTF`.

use std::fmt;

#[derive(Clone, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct JString(pub Vec<u16>);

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
