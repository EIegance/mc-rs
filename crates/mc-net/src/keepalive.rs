//! The keep-alive answers in a read buffer (client side). The frame loop takes them out of the buffer as they arrive, so the answer
//! is not held to the game's tick: the server's ping counts the wait.

use crate::{create, In};

/// Takes every keep-alive out of `buf` and returns their ids, in order. The other packets stay in `buf`, in order. The walk stops at a
/// packet that is not whole yet, at an unknown id and at 252 (the encryption switch, which `Connection::next_packet` handles): what is
/// past that point is left for the tick.
pub fn take_keepalives(buf: &mut Vec<u8>) -> Vec<i32> {
    let mut ids = Vec::new();
    let mut at = 0;
    while at < buf.len() {
        let id = buf[at];
        if id == 252 {
            break;
        }
        // a chunk packet is passed by its header: inflating the data of every unread chunk packet at every look would cost more than the game's tick
        if id == 51 || id == 56 {
            match crate::packets::chunk_packet_len(id, &buf[at + 1..]) {
                Ok(Some(n)) => at += 1 + n,
                _ => break,
            }
            continue;
        }
        let Some(mut p) = create(id) else { break };
        let mut r = In::new(&buf[at + 1..]);
        if p.read(&mut r).is_err() {
            break;
        }
        let used = buf.len() - at - r.remaining();
        if id == 0 {
            ids.push(i32::from_be_bytes([buf[at + 1], buf[at + 2], buf[at + 3], buf[at + 4]]));
            buf.drain(at..at + used);
        } else {
            at += used;
        }
    }
    ids
}

#[cfg(test)]
mod tests {
    use super::take_keepalives;

    #[test]
    fn the_keepalives_are_taken_and_the_rest_stays_in_order() {
        // a flying packet (one byte), a keep-alive 7, another flying packet, and the first three bytes of a keep-alive
        let mut buf = vec![10, 1, 0, 0, 0, 0, 7, 10, 0, 0, 0, 0];
        assert_eq!(take_keepalives(&mut buf), vec![7]);
        assert_eq!(buf, vec![10, 1, 10, 0, 0, 0, 0]);
    }

    #[test]
    fn a_chunk_packet_is_walked_past_without_being_read() {
        // a chunk packet (51) whose three bytes of data are no zlib stream, then a keep-alive 9; the same with a bulk packet (56) of no chunks
        let mut single = vec![51, 0, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 3, 0xAA, 0xBB, 0xCC];
        let mut bulk = vec![56, 0, 0, 0, 0, 0, 2, 0, 0xAA, 0xBB];
        for chunk_packet in [&mut single, &mut bulk] {
            let mut buf = chunk_packet.clone();
            buf.extend([0, 0, 0, 0, 9]);
            assert_eq!(take_keepalives(&mut buf), vec![9]);
            assert_eq!(&buf, chunk_packet);
        }
        // a chunk packet that is not all here stops the walk
        let mut buf = vec![51, 0, 0, 0, 0];
        assert!(take_keepalives(&mut buf).is_empty());
        assert_eq!(buf.len(), 5);
    }
}
