//! `MCRS|Ragdoll` (RAGDOLL V2, docs/extensions/ragdoll/PLAN.md section 9.3): the server simulates the ragdolls and streams the limbs.
//!
//! client -> server: `[VERSION][op]`, op 1 = collapse, 0 = get up (the server queues it while the body falls or tumbles).
//! server -> client, pose: `[VERSION][1][entity i32][flags u8][n u8][feet x, y, z f64][n x (pos 3 x f32 relative to the feet, rot 4 x i16)]`, n = 6
//! (a humanoid: player, zombie, skeleton) or 1 (a mob corpse drawn whole);
//! end: `[VERSION][0][entity i32][feet x, y, z f64]` (the player stands at `feet`). Big endian. `rot` is the part's quaternion (x, y, z, w)
//! times 32767. Only clients that list the channel in their `REGISTER` are sent any; a client without it sees a standing player.
//! Anything of another length, VERSION or op is ignored.

/// The channel's name.
pub const CHANNEL: &str = "MCRS|Ragdoll";
/// The payload format (1 was RD-2's relay of a collapse seed, never shipped).
pub const VERSION: u8 = 2;
/// The parts of a body: head, torso, right arm, left arm, right leg, left leg (the client's `ragdoll::pose` order).
pub const PARTS: usize = 6;
/// A pose message's length with `n` parts.
pub const fn len_pose(n: usize) -> usize {
    2 + 4 + 1 + 1 + 24 + n * 20
}
/// A humanoid's pose message.
pub const LEN_POSE: usize = len_pose(PARTS);
/// An end message's length.
pub const LEN_END: usize = 2 + 4 + 24;
/// Pose flag: the body is asleep (it will not move until something wakes it).
pub const FLAG_SETTLED: u8 = 1;
/// Pose flag: a get-up is queued (it happens when the body is slow and supported).
pub const FLAG_GET_UP_QUEUED: u8 = 2;

/// What a client asks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Up {
    Collapse,
    GetUp,
}

/// One part: its pivot relative to the feet (blocks) and its rotation (quaternion x, y, z, w).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PartPose {
    pub pos: [f32; 3],
    pub rot: [f32; 4],
}

/// What the server tells a viewer.
#[derive(Clone, Debug, PartialEq)]
pub enum Down {
    /// `parts`: 6 (a humanoid) or 1 (a corpse drawn whole).
    Pose { entity: i32, flags: u8, feet: [f64; 3], parts: Vec<PartPose> },
    End { entity: i32, feet: [f64; 3] },
}

pub fn encode_up(m: Up) -> Vec<u8> {
    vec![VERSION, u8::from(m == Up::Collapse)]
}

pub fn decode_up(d: &[u8]) -> Option<Up> {
    match d {
        [VERSION, 1] => Some(Up::Collapse),
        [VERSION, 0] => Some(Up::GetUp),
        _ => None,
    }
}

fn q16(v: f32) -> i16 {
    (v.clamp(-1.0, 1.0) * 32767.0).round() as i16
}

pub fn encode_down(m: &Down) -> Vec<u8> {
    let mut v = Vec::with_capacity(LEN_POSE);
    v.push(VERSION);
    match m {
        Down::Pose { entity, flags, feet, parts } => {
            v.push(1);
            v.extend_from_slice(&entity.to_be_bytes());
            v.push(*flags);
            v.push(parts.len() as u8);
            for c in feet {
                v.extend_from_slice(&c.to_be_bytes());
            }
            for p in parts {
                for c in p.pos {
                    v.extend_from_slice(&c.to_be_bytes());
                }
                for c in p.rot {
                    v.extend_from_slice(&q16(c).to_be_bytes());
                }
            }
        }
        Down::End { entity, feet } => {
            v.push(0);
            v.extend_from_slice(&entity.to_be_bytes());
            for c in feet {
                v.extend_from_slice(&c.to_be_bytes());
            }
        }
    }
    v
}

fn f64_at(d: &[u8], i: usize) -> f64 {
    f64::from_be_bytes(d[i..i + 8].try_into().expect("8 bytes"))
}

fn f32_at(d: &[u8], i: usize) -> f32 {
    f32::from_be_bytes(d[i..i + 4].try_into().expect("4 bytes"))
}

fn i16_at(d: &[u8], i: usize) -> i16 {
    i16::from_be_bytes([d[i], d[i + 1]])
}

/// The message of a server payload; `None` for another length, VERSION or op, or a coordinate that is not finite.
pub fn decode_down(d: &[u8]) -> Option<Down> {
    if d.len() < 2 || d[0] != VERSION {
        return None;
    }
    let entity_at = |i: usize| i32::from_be_bytes(d[i..i + 4].try_into().expect("4 bytes"));
    let feet_at = |i: usize| [f64_at(d, i), f64_at(d, i + 8), f64_at(d, i + 16)];
    match d[1] {
        1 if d.len() >= 8 && matches!(d[7] as usize, 1 | PARTS) && d.len() == len_pose(d[7] as usize) => {
            let feet = feet_at(8);
            let mut parts = vec![PartPose { pos: [0.0; 3], rot: [0.0, 0.0, 0.0, 1.0] }; d[7] as usize];
            for (k, p) in parts.iter_mut().enumerate() {
                let o = 32 + k * 20;
                p.pos = [f32_at(d, o), f32_at(d, o + 4), f32_at(d, o + 8)];
                let r: [f32; 4] = std::array::from_fn(|j| i16_at(d, o + 12 + j * 2) as f32 / 32767.0);
                let n = (r.iter().map(|c| c * c).sum::<f32>()).sqrt();
                if n.is_nan() || n <= 0.5 {
                    return None;
                }
                p.rot = r.map(|c| c / n);
                if !p.pos.iter().all(|c| c.is_finite() && c.abs() < 64.0) {
                    return None;
                }
            }
            if !feet.iter().all(|c| c.is_finite()) {
                return None;
            }
            Some(Down::Pose { entity: entity_at(2), flags: d[6], feet, parts })
        }
        0 if d.len() == LEN_END => {
            let feet = feet_at(6);
            feet.iter().all(|c| c.is_finite()).then_some(Down::End { entity: entity_at(2), feet })
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_directions_round_trip() {
        for up in [Up::Collapse, Up::GetUp] {
            assert_eq!(decode_up(&encode_up(up)), Some(up));
        }
        let parts: Vec<PartPose> = (0..PARTS).map(|k| {
            let a = k as f32 * 0.4;
            PartPose { pos: [k as f32 * 0.25, -0.5, 1.0 / (k as f32 + 1.0)], rot: [0.0, (a / 2.0).sin(), 0.0, (a / 2.0).cos()] }
        }).collect();
        let pose = Down::Pose { entity: -7, flags: FLAG_SETTLED | FLAG_GET_UP_QUEUED, feet: [1.0e6 + 0.125, 64.5, -3.0e5], parts: parts.clone() };
        let bytes = encode_down(&pose);
        assert_eq!(bytes.len(), LEN_POSE);
        let Some(Down::Pose { entity, flags, feet, parts: got }) = decode_down(&bytes) else { panic!("a pose") };
        assert_eq!((entity, flags, feet), (-7, 3, [1.0e6 + 0.125, 64.5, -3.0e5]));
        for (a, b) in got.iter().zip(parts.iter()) {
            assert_eq!(a.pos, b.pos);
            for j in 0..4 {
                assert!((a.rot[j] - b.rot[j]).abs() < 1e-4, "{:?} {:?}", a.rot, b.rot);
            }
        }
        let one = Down::Pose { entity: 3, flags: 0, feet: [0.0; 3], parts: vec![parts[1]] };
        assert_eq!(encode_down(&one).len(), len_pose(1));
        assert!(matches!(decode_down(&encode_down(&one)), Some(Down::Pose { parts, .. }) if parts.len() == 1));
        let end = Down::End { entity: 9, feet: [0.5, 70.0, -0.5] };
        assert_eq!(encode_down(&end).len(), LEN_END);
        assert_eq!(decode_down(&encode_down(&end)), Some(end));
    }

    #[test]
    fn a_bad_payload_is_refused() {
        assert_eq!(decode_up(&[]), None);
        assert_eq!(decode_up(&[1, 1]), None, "RD-2's version");
        assert_eq!(decode_up(&[VERSION, 2]), None);
        assert_eq!(decode_up(&[VERSION, 1, 0]), None);
        let end = encode_down(&Down::End { entity: 1, feet: [0.0; 3] });
        assert_eq!(decode_down(&end[..LEN_END - 1]), None);
        let mut bad = end.clone();
        bad[0] = 1;
        assert_eq!(decode_down(&bad), None);
        bad = end.clone();
        bad[1] = 7;
        assert_eq!(decode_down(&bad), None);
        bad = end;
        bad[6..14].copy_from_slice(&f64::NAN.to_be_bytes());
        assert_eq!(decode_down(&bad), None, "a NaN position");
        let pose = encode_down(&Down::Pose { entity: 1, flags: 0, feet: [0.0; 3], parts: vec![PartPose { pos: [0.0; 3], rot: [0.0, 0.0, 0.0, 1.0] }; PARTS] });
        let mut zero_rot = pose.clone();
        zero_rot[32 + 12..32 + 20].fill(0);
        let mut three = pose.clone();
        three[7] = 3;
        assert_eq!(decode_down(&three), None, "1 or 6 parts");
        assert_eq!(decode_down(&zero_rot), None, "a zero quaternion");
        assert_eq!(decode_down(&pose[..LEN_POSE - 1]), None);
    }
}
