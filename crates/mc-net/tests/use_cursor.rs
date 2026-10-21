//! `PlayerUse`'s cursor (P7-2): the wire rounds it to sixteenths (`(int)(f * 16.0F)` as a byte); an integrated game's `LocalConnection` hands the
//! server the packet object, so the exact floats reach it. `exact_cursor` is what the port's memory pipe carries beside the bytes.

use mc_net::packets::PlayerUse;
use mc_net::{In, Out, Packet};

#[test]
fn the_wire_rounds_the_cursor_down_to_sixteenths_and_the_object_keeps_it() {
    let p = PlayerUse { x: 5, y: 64, z: -3, face: 4, itemInHand: None, faceX: 0.5, faceY: 0.5303669, faceZ: 0.97140473 };
    assert_eq!(p.exact_cursor(), Some([0.5, 0.5303669, 0.97140473]));
    let mut o = Out::new();
    p.write(&mut o).unwrap();
    let mut back = PlayerUse::default();
    back.read(&mut In::new(&o.buf)).unwrap();
    // 0.5303669 * 16 = 8.49 -> 8 -> 0.5: the server of a socket sees a lower half where the integrated one sees the upper
    assert_eq!([back.faceX, back.faceY, back.faceZ], [0.5, 0.5, 0.9375]);
    assert_eq!(PlayerUse::wire_cursor([0.5, 0.5303669, 0.97140473]), [back.faceX, back.faceY, back.faceZ]);
    assert!(p.faceY > 0.5 && back.faceY <= 0.5);
}

#[test]
fn other_packets_have_no_exact_cursor() {
    assert_eq!(mc_net::packets_gen::KeepAlive::default().exact_cursor(), None);
}
