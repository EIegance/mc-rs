use super::*;
use mc_net::packets::ClientReply;
use mc_net::packets_gen::{ChatMessage, ClientStatus, Disconnect, Handshake, KeepAlive};
use mc_net::{JString, Out, Packet};
use rsa::RsaPublicKey;
use std::sync::OnceLock;

fn key() -> &'static RsaPrivateKey {
    static K: OnceLock<RsaPrivateKey> = OnceLock::new();
    K.get_or_init(|| RsaPrivateKey::new(&mut rand::thread_rng(), 1024).unwrap())
}

/// A packet as it is on the wire: the id, then the body.
fn wire(p: &dyn Packet) -> Vec<u8> {
    let mut o = Out::new();
    p.write(&mut o).unwrap();
    let mut v = vec![p.id()];
    v.extend_from_slice(&o.buf);
    v
}

fn handshake(name: &str) -> Vec<u8> {
    wire(&Handshake { version: 78, username: JString::from(name), address: JString::from("localhost"), port: 25565 })
}

fn secret() -> [u8; 16] {
    [7, 1, 2, 3, 4, 5, 6, 8, 9, 10, 11, 12, 13, 14, 15, 16]
}

fn key_reply(secret: &[u8], nonce: &[u8]) -> Vec<u8> {
    let public = RsaPublicKey::from(key());
    let mut rng = rand::thread_rng();
    wire(&ClientReply { reply: public.encrypt(&mut rng, Pkcs1v15Encrypt, secret).unwrap(), nonce: public.encrypt(&mut rng, Pkcs1v15Encrypt, nonce).unwrap() })
}

/// Feeds `chunks` one after the other, draining the events after each; a gate is answered with `answer`. Returns every event.
fn run(c: &mut ConnCodec, now: Instant, chunks: &[&[u8]]) -> Vec<Event> {
    let mut out = Vec::new();
    for chunk in chunks {
        c.feed(chunk, now);
        while let Some(ev) = c.next(now, key(), false) {
            if c.is_gated() {
                // (an unhandled id closes the connection; nothing after it is framed)
                c.resume(if matches!(ev, Event::Unparsed { .. }) { Control::Stop } else { Control::Resume { phase: Phase::Login, decrypt: None } });
            }
            out.push(ev);
        }
    }
    out
}

fn ids(evs: &[Event]) -> Vec<u8> {
    evs.iter().map(|e| if let Event::Frame { id, .. } = e { *id } else { 0 }).collect()
}

#[test]
fn a_stream_gives_the_same_events_in_one_piece_byte_by_byte_and_at_every_split() {
    let now = Instant::now();
    let mut stream = handshake("steve");
    stream.extend(wire(&ClientStatus { status: 0 }));
    // (a keep-alive is a play packet: in the login phase it is "Protocol error", unparsed)
    stream.extend(wire(&KeepAlive { timeMillis: 5 }));
    let whole = run(&mut ConnCodec::new(now), now, &[&stream]);
    assert_eq!(ids(&whole), vec![2, 205, 0]);
    assert!(matches!(whole[2], Event::Unparsed { id: 0 }));
    let bytewise: Vec<&[u8]> = stream.chunks(1).collect();
    assert_eq!(run(&mut ConnCodec::new(now), now, &bytewise), whole);
    for at in 0..=stream.len() {
        let (a, b) = stream.split_at(at);
        assert_eq!(run(&mut ConnCodec::new(now), now, &[a, b]), whole, "split at {at}");
    }
}

#[test]
fn play_packets_are_framed_in_order_and_a_255_is_a_gate() {
    let now = Instant::now();
    let mut stream = wire(&KeepAlive { timeMillis: 1 });
    stream.extend(wire(&ChatMessage { message: JString::from("hi"), system: false }));
    stream.extend(wire(&KeepAlive { timeMillis: 2 }));
    stream.extend(wire(&Disconnect { reason: JString::from("bye") }));
    stream.extend([0x55; 40]);
    let mut c = ConnCodec::new(now);
    c.set_phase(Phase::Play);
    c.feed(&stream, now);
    let mut evs = Vec::new();
    while let Some(e) = c.next(now, key(), false) {
        evs.push(e);
    }
    assert_eq!(ids(&evs), vec![0, 3, 0, 255]);
    assert!(c.is_gated(), "nothing after the 255 is framed");
    assert!(c.next(now, key(), false).is_none());
    assert_eq!(c.buffered(), 40);
    c.resume(Control::Stop);
    assert!(c.next(now, key(), false).is_none());
}

#[test]
fn a_login_id_that_is_not_handled_there_is_unparsed_even_with_a_malformed_body() {
    let now = Instant::now();
    let mut c = ConnCodec::new(now);
    // 13 (a position packet) in the login phase: the body is never read, so the lone id is already "Protocol error", not a short read
    c.feed(&[13], now);
    assert_eq!(c.next(now, key(), false), Some(Event::Unparsed { id: 13 }));
    c.feed(&[0xff; 9], now);
    assert!(c.next(now, key(), false).is_none(), "a gate");
    // in the play phase the same id is read, and a short body is a wait
    let mut p = ConnCodec::new(now);
    p.set_phase(Phase::Play);
    p.feed(&[13, 0, 0], now);
    assert!(p.next(now, key(), false).is_none());
    assert!(!p.is_gated());
}

#[test]
fn an_id_a_client_may_not_send_and_a_bad_body_are_the_readers_exception() {
    let now = Instant::now();
    let mut c = ConnCodec::new(now);
    c.feed(&[99, 1, 2], now);
    assert_eq!(c.next(now, key(), false), Some(Event::Fail("java.io.IOException: Bad packet id 99".into())));
    assert!(c.next(now, key(), false).is_none(), "nothing is framed after the failure");
    // a string longer than the packet allows: not a short read but an exception
    let mut c = ConnCodec::new(now);
    let mut bad = vec![2u8, 78];
    bad.extend(0x7000u16.to_be_bytes());
    bad.extend(vec![0u8; 0x8000]);
    c.feed(&bad, now);
    assert!(matches!(c.next(now, key(), false), Some(Event::Fail(_))));
}

#[test]
fn the_key_reply_is_a_gate_that_carries_the_rsa_results_and_decrypts_what_follows() {
    let now = Instant::now();
    let nonce = [9u8, 8, 7, 6];
    let mut stream = key_reply(&secret(), &nonce);
    let mut tail = wire(&ClientStatus { status: 0 });
    tail.extend(wire(&ClientStatus { status: 1 }));
    // (the client's CFB8 encryption of the bytes after the reply, which arrive in the same segment)
    let mut enc = mc_net::cfb8::Cfb8::new(&secret());
    enc.encrypt(&mut tail);
    let reply_len = stream.len();
    stream.extend(&tail);
    let mut c = ConnCodec::new(now);
    c.feed(&stream, now);
    let Some(Event::Frame { id: 252, rsa: Some(rsa), .. }) = c.next(now, key(), false) else { panic!("the key reply") };
    assert_eq!(rsa.secret, Ok(secret()));
    assert_eq!(rsa.nonce, Some(Ok(nonce.to_vec())));
    assert!(c.is_gated());
    assert!(c.next(now, key(), false).is_none(), "the encrypted bytes wait for the tick's answer");
    assert_eq!(c.buffered(), stream.len() - reply_len);
    c.resume(Control::Resume { phase: Phase::Login, decrypt: Some(secret()) });
    assert!(matches!(c.next(now, key(), false), Some(Event::Frame { id: 205, .. })));
    assert!(matches!(c.next(now, key(), false), Some(Event::Frame { id: 205, .. })));
    assert!(c.next(now, key(), false).is_none());
    // bytes that arrive after the switch are decrypted as they are fed; a second key reply costs no RSA
    let mut again = key_reply(&secret(), &nonce);
    enc.encrypt(&mut again);
    c.feed(&again, now);
    assert!(matches!(c.next(now, key(), false), Some(Event::Frame { id: 252, rsa: None, .. })));
}

#[test]
fn a_bad_secret_is_reported_without_a_nonce() {
    let now = Instant::now();
    let mut c = ConnCodec::new(now);
    // the reply is no RSA block at all
    c.feed(&wire(&ClientReply { reply: vec![1; 128], nonce: vec![2; 128] }), now);
    let Some(Event::Frame { id: 252, rsa: Some(rsa), .. }) = c.next(now, key(), false) else { panic!("the key reply") };
    assert_eq!(rsa, RsaResult { secret: Err(()), nonce: None });
    // a block that is not a 16-byte secret
    let mut c = ConnCodec::new(now);
    c.feed(&key_reply(&[1; 8], &[1, 2, 3, 4]), now);
    let Some(Event::Frame { rsa: Some(rsa), .. }) = c.next(now, key(), false) else { panic!("the key reply") };
    assert_eq!(rsa.secret, Err(()));
    // a good secret and a bad nonce block
    let mut c = ConnCodec::new(now);
    let public = RsaPublicKey::from(key());
    let reply = ClientReply { reply: public.encrypt(&mut rand::thread_rng(), Pkcs1v15Encrypt, &secret()).unwrap(), nonce: vec![3; 128] };
    c.feed(&wire(&reply), now);
    let Some(Event::Frame { rsa: Some(rsa), .. }) = c.next(now, key(), false) else { panic!("the key reply") };
    assert_eq!(rsa.secret, Ok(secret()));
    assert_eq!(rsa.nonce, Some(Err(())));
}

#[test]
fn a_ping_in_pieces_waits_for_the_rest() {
    use mc_net::packets::PingHost;
    let now = Instant::now();
    let bytes = wire(&PingHost { protocol: 78, address: Some(JString::from("localhost")), port: 25565 });
    for n in 0..bytes.len() {
        let mut c = ConnCodec::new(now);
        c.feed(&bytes[..n], now);
        assert!(c.next(now, key(), false).is_none(), "{n} bytes");
    }
    let mut c = ConnCodec::new(now);
    c.feed(&bytes, now);
    assert!(matches!(c.next(now, key(), false), Some(Event::Frame { id: 254, .. })));
}

#[test]
fn the_update_request_leaves_the_connection_only_before_a_handshake() {
    let now = Instant::now();
    let mut req = vec![mc_update::proto::PACKET_ID];
    req.resize(mc_update::proto::REQUEST_LEN, 3);
    // SRV-UPDATE off: the id is not one a client may send
    let mut c = ConnCodec::new(now);
    c.feed(&req, now);
    assert!(matches!(c.next(now, key(), false), Some(Event::Fail(_))));
    // on: a partial request waits, the whole one goes to the updater and nothing more is framed
    let mut c = ConnCodec::new(now);
    c.feed(&req[..10], now);
    assert!(c.next(now, key(), true).is_none());
    c.feed(&req[10..], now);
    assert_eq!(c.next(now, key(), true), Some(Event::ToUpdater(req.clone())));
    assert_eq!(c.buffered(), 0);
    c.feed(&handshake("x"), now);
    assert!(c.next(now, key(), true).is_none());
    // after a handshake the same id is a bad packet
    let mut c = ConnCodec::new(now);
    c.feed(&handshake("x"), now);
    assert!(matches!(c.next(now, key(), true), Some(Event::Frame { id: 2, .. })));
    c.feed(&req, now);
    assert!(matches!(c.next(now, key(), true), Some(Event::Fail(_))));
}
