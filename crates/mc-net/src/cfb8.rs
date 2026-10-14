//! AES/CFB8/NoPadding with the shared secret doubling as the IV (`CryptManager` / `EncryptionUtils`), the stream
//! cipher of a 1.6.4 connection after the key exchange.
//!
//! The bytes are exactly CFB8's: each output byte is the input byte xor the first byte of AES(the last 16 ciphertext
//! bytes). Two things make it cheaper than the textbook loop (PERF.md 10.3; the idea of Krypton's native cipher,
//! astei/krypton, LGPL-3.0 - no code taken):
//! - the 16-byte shift register is a window sliding over a 32-byte buffer, so a byte costs one AES block and no
//!   16-byte shift;
//! - decryption knows every ciphertext byte in advance, so the blocks of a run of bytes are independent and are
//!   encrypted together (`encrypt_blocks`, which AES-NI pipelines). Encryption feeds each output byte back and stays
//!   serial.

use aes::cipher::{generic_array::GenericArray, BlockEncrypt, KeyInit};
use aes::Aes128;

pub struct Cfb8 {
    cipher: Aes128,
    /// The shift register is `reg[pos..pos + 16]` (the last 16 ciphertext bytes, the IV at first).
    reg: [u8; 32],
    pos: usize,
}

/// Bytes decrypted per batch of independent blocks.
const BATCH: usize = 32;

impl Cfb8 {
    pub fn new(key: &[u8]) -> Self {
        let mut reg = [0u8; 32];
        reg[..16].copy_from_slice(&key[..16]);
        Self { cipher: Aes128::new(GenericArray::from_slice(&key[..16])), reg, pos: 0 }
    }

    fn keystream(&self) -> u8 {
        let mut out = GenericArray::default();
        self.cipher.encrypt_block_b2b(GenericArray::from_slice(&self.reg[self.pos..self.pos + 16]), &mut out);
        out[0]
    }

    /// Shifts the ciphertext byte `c` into the register.
    fn push(&mut self, c: u8) {
        self.reg[self.pos + 16] = c;
        self.pos += 1;
        if self.pos == 16 {
            self.reg.copy_within(16..32, 0);
            self.pos = 0;
        }
    }

    pub fn encrypt(&mut self, data: &mut [u8]) {
        for b in data {
            *b ^= self.keystream();
            self.push(*b);
        }
    }

    pub fn decrypt(&mut self, data: &mut [u8]) {
        let mut seq = [0u8; 16 + BATCH];
        let mut blocks = [GenericArray::default(); BATCH];
        for run in data.chunks_mut(BATCH) {
            let n = run.len();
            // the register, then this run's ciphertext: block k is seq[k..k + 16]
            seq[..16].copy_from_slice(&self.reg[self.pos..self.pos + 16]);
            seq[16..16 + n].copy_from_slice(run);
            for (k, b) in blocks[..n].iter_mut().enumerate() {
                b.copy_from_slice(&seq[k..k + 16]);
            }
            self.cipher.encrypt_blocks(&mut blocks[..n]);
            for (b, ks) in run.iter_mut().zip(&blocks[..n]) {
                *b ^= ks[0];
            }
            // the register is now the last 16 ciphertext bytes
            self.reg[..16].copy_from_slice(&seq[n..n + 16]);
            self.pos = 0;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The textbook loop (what the server and the client used before).
    struct Plain {
        cipher: Aes128,
        iv: [u8; 16],
    }

    impl Plain {
        fn ks(&self) -> u8 {
            let mut blk = GenericArray::clone_from_slice(&self.iv);
            self.cipher.encrypt_block(&mut blk);
            blk[0]
        }
        fn encrypt(&mut self, data: &mut [u8]) {
            for b in data {
                *b ^= self.ks();
                self.iv.copy_within(1.., 0);
                self.iv[15] = *b;
            }
        }
        fn decrypt(&mut self, data: &mut [u8]) {
            for b in data {
                let c = *b;
                *b ^= self.ks();
                self.iv.copy_within(1.., 0);
                self.iv[15] = c;
            }
        }
    }

    /// Same bytes as the textbook loop, for a stream cut into pieces of every size around the batch and register
    /// lengths, in both directions, and the round trip.
    #[test]
    fn equals_the_textbook_loop() {
        let rng = mc_jvm::JavaRandom::new(1234);
        for key_seed in 0..4 {
            let key: Vec<u8> = (0..16).map(|i| (i * 37 + key_seed * 11) as u8).collect();
            let mut plain_enc = Plain { cipher: Aes128::new(GenericArray::from_slice(&key)), iv: key.clone().try_into().unwrap() };
            let mut plain_dec = Plain { cipher: Aes128::new(GenericArray::from_slice(&key)), iv: key.clone().try_into().unwrap() };
            let (mut enc, mut dec) = (Cfb8::new(&key), Cfb8::new(&key));
            for piece in [0usize, 1, 2, 15, 16, 17, 31, 32, 33, 63, 64, 65, 100, 1, 3, 4096, 7, 8191] {
                let msg: Vec<u8> = (0..piece).map(|_| rng.next_int_bounded(256) as u8).collect();
                let (mut a, mut b) = (msg.clone(), msg.clone());
                plain_enc.encrypt(&mut a);
                enc.encrypt(&mut b);
                assert_eq!(a, b, "encrypt, piece {piece}");
                let (mut c, mut d) = (a.clone(), a);
                plain_dec.decrypt(&mut c);
                dec.decrypt(&mut d);
                assert_eq!(c, d, "decrypt, piece {piece}");
                assert_eq!(d, msg, "round trip, piece {piece}");
            }
        }
    }
}
