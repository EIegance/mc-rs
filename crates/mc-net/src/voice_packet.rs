//! Packet 248, `VoiceFrame` (VOICE, `docs/extensions/voice/PLAN.md` section 2.2): one voice frame over the game connection, the **TCP fallback** of proximity voice
//! when UDP does not get through. Both directions use the one shape; it is sent only to a peer that registered `MCRS|Voice` and told the server it is on the
//! fallback (`mc_voice::control`), so no vanilla client or server ever meets it.
//!
//! `[speaker i32][seq u32][flags u8][len u16][opus bytes]`. Client to server the speaker is ignored (the connection is the speaker); server to client it is the
//! speaker's entity id. The frame is not sealed again: the game connection is encrypted already.

use crate::{In, NetError, Out, Packet};

/// The packet id (next to proto2's 240 to 247).
pub const ID: u8 = 248;
/// The most Opus bytes a frame carries (the same limit as `mc_voice::wire::MAX_OPUS`).
pub const MAX_OPUS: usize = 1000;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct VoiceFrame {
    pub speaker: i32,
    pub seq: u32,
    pub flags: u8,
    pub data: Vec<u8>,
}

impl VoiceFrame {
    /// The body of a `Mic` / `Voice` payload of `mc_voice::wire` carries the same fields; these two convert.
    /// Client to server: `[seq u32][flags u8][opus]` (the `Mic` payload).
    pub fn from_mic_payload(p: &[u8]) -> Option<VoiceFrame> {
        if p.len() < 6 || p.len() - 5 > MAX_OPUS {
            return None;
        }
        Some(VoiceFrame { speaker: 0, seq: u32::from_be_bytes([p[0], p[1], p[2], p[3]]), flags: p[4], data: p[5..].to_vec() })
    }

    pub fn to_mic_payload(&self) -> Vec<u8> {
        let mut v = Vec::with_capacity(5 + self.data.len());
        v.extend_from_slice(&self.seq.to_be_bytes());
        v.push(self.flags);
        v.extend_from_slice(&self.data);
        v
    }

    /// Server to client: `[speaker i32][seq u32][flags u8][opus]` (the `Voice` payload).
    pub fn from_voice_payload(p: &[u8]) -> Option<VoiceFrame> {
        if p.len() < 10 || p.len() - 9 > MAX_OPUS {
            return None;
        }
        Some(VoiceFrame { speaker: i32::from_be_bytes([p[0], p[1], p[2], p[3]]), seq: u32::from_be_bytes([p[4], p[5], p[6], p[7]]), flags: p[8], data: p[9..].to_vec() })
    }

    pub fn to_voice_payload(&self) -> Vec<u8> {
        let mut v = Vec::with_capacity(9 + self.data.len());
        v.extend_from_slice(&self.speaker.to_be_bytes());
        v.extend_from_slice(&self.seq.to_be_bytes());
        v.push(self.flags);
        v.extend_from_slice(&self.data);
        v
    }
}

impl Packet for VoiceFrame {
    fn id(&self) -> u8 {
        ID
    }
    fn read(&mut self, r: &mut In) -> Result<(), NetError> {
        self.speaker = r.int()?;
        self.seq = r.int()? as u32;
        self.flags = r.ubyte()? as u8;
        let n = r.ushort()?;
        if n as usize > MAX_OPUS {
            return Err(NetError::Io);
        }
        self.data = r.fully(n)?;
        Ok(())
    }
    fn write(&self, w: &mut Out) -> Result<(), NetError> {
        if self.data.len() > MAX_OPUS {
            return Err(NetError::Io);
        }
        w.int(self.speaker);
        w.int(self.seq as i32);
        w.byte(self.flags as i8);
        w.short(self.data.len() as i16);
        w.bytes(&self.data);
        Ok(())
    }
    fn size(&self) -> Result<i32, NetError> {
        Ok(11 + self.data.len() as i32)
    }
    fn dump(&self) -> String {
        format!("speaker={};seq={};flags={};data={};", self.speaker, self.seq, self.flags, self.data.len())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn round(p: &VoiceFrame) -> Result<VoiceFrame, NetError> {
        let mut o = Out::new();
        p.write(&mut o)?;
        assert_eq!(o.buf.len() as i32, p.size().unwrap());
        let mut q = VoiceFrame::default();
        q.read(&mut In::new(&o.buf))?;
        Ok(q)
    }

    #[test]
    fn a_frame_round_trips_through_the_packet() {
        let p = VoiceFrame { speaker: -5, seq: u32::MAX, flags: 3, data: vec![1, 2, 3, 250] };
        assert_eq!(round(&p).unwrap(), p);
        let empty = VoiceFrame::default();
        assert_eq!(round(&empty).unwrap(), empty);
    }

    #[test]
    fn it_is_registered_as_248() {
        let p = crate::create(248).expect("registered");
        assert_eq!(p.id(), 248);
    }

    #[test]
    fn too_long_or_cut_frames_are_refused() {
        let big = VoiceFrame { data: vec![0; MAX_OPUS + 1], ..Default::default() };
        assert_eq!(round(&big), Err(NetError::Io));
        let mut o = Out::new();
        VoiceFrame { data: vec![7; 20], ..Default::default() }.write(&mut o).unwrap();
        for n in 0..o.buf.len() {
            let mut q = VoiceFrame::default();
            assert!(q.read(&mut In::new(&o.buf[..n])).is_err(), "{n} bytes");
        }
        // a length field over the limit
        let mut bad = vec![0u8; 9];
        bad.extend_from_slice(&((MAX_OPUS as u16 + 1).to_be_bytes()));
        bad.extend_from_slice(&vec![0u8; MAX_OPUS + 1]);
        assert_eq!(VoiceFrame::default().read(&mut In::new(&bad)), Err(NetError::Io));
    }

    #[test]
    fn the_payload_forms_match_the_udp_bodies() {
        let f = VoiceFrame { speaker: 9, seq: 77, flags: 1, data: vec![5; 30] };
        assert_eq!(VoiceFrame::from_voice_payload(&f.to_voice_payload()), Some(f.clone()));
        let m = VoiceFrame::from_mic_payload(&f.to_mic_payload()).unwrap();
        assert_eq!((m.speaker, m.seq, m.flags, m.data), (0, 77, 1, vec![5; 30]));
        assert_eq!(VoiceFrame::from_mic_payload(&[0; 5]), None);
        assert_eq!(VoiceFrame::from_voice_payload(&[0; 9]), None);
    }
}
