//! LIVE-APPLY: options that are read when the connection opens are latched on it (Far Chunks), and Voice Chat switched on in the session lists its
//! channel in a REGISTER of its own.

use super::*;
use mc_server::integrated::{IntegratedConfig, IntegratedServer, MemoryPipe};

fn open(tmp: &std::path::Path) -> (IntegratedServer, MemoryPipe, Remote, World) {
    let pipe = MemoryPipe::new();
    let mut cfg = host_config(tmp);
    cfg.view_distance = 3;
    let mut server = IntegratedServer::open(IntegratedConfig::new(cfg, "McLocal"), pipe.clone()).expect("the world opens");
    server.step();
    let mut remote = Remote::local(pipe.clone(), "McLocal", settings());
    let mut steps = 0;
    loop {
        server.step();
        steps += 1;
        match remote.pump_login() {
            Ok(Some(_)) => break,
            Ok(None) => assert!(steps < 20, "no login after {steps} ticks"),
            Err(f) => panic!("the login failed: {f:?}"),
        }
    }
    (server, pipe, remote, live_client_world())
}

fn finish(mut server: IntegratedServer, mut remote: Remote) {
    remote.disconnect();
    server.step();
    server.step();
    server.shutdown();
}

/// `text` as the packets write a string: UTF-16, big endian.
fn utf16(text: &str) -> Vec<u8> {
    text.encode_utf16().flat_map(|c| c.to_be_bytes()).collect()
}

fn contains(hay: &[u8], needle: &[u8]) -> bool {
    hay.windows(needle.len()).any(|w| w == needle)
}

/// Far Chunks is read at the join: a connection that did not list the channel neither tells the server a distance nor prunes, one that did keeps
/// doing both whatever the option says now (the server keeps sending the far ring).
#[test]
fn the_far_ring_is_served_by_what_the_join_registered_not_by_the_option_now() {
    let tmp = tempfile::tempdir().unwrap();
    let (server, pipe, mut remote, mut world) = open(tmp.path());
    remote.far.message(&mc_net::far_ring::encode(mc_net::far_ring::Mark::Demote, &[(200, 0), (1, 0)]));
    let _ = pipe.recv_all();

    // not registered at the join: nothing, the far chunks stay
    remote.far_registered = false;
    for _ in 0..40 {
        assert!(remote.far_tick(&mut world, (0, 0), 8).is_empty());
    }
    assert!(remote.far.is_far((200, 0)) && remote.far.sent_rd == 0);

    // registered at the join: the distance goes out and the far chunk beyond it is dropped, near one kept
    remote.far_registered = true;
    for _ in 0..40 {
        remote.far_tick(&mut world, (0, 0), 8);
    }
    assert!(!remote.far.is_far((200, 0)), "dropped beyond the render distance");
    assert!(remote.far.is_far((1, 0)));
    assert_eq!(remote.far.sent_rd, 8);
    finish(server, remote);
}

/// Voice Chat switched on after the login: one REGISTER listing the channel goes to the server, once; switched off or already listed: nothing.
#[test]
fn voice_switched_on_in_the_session_registers_late_and_once() {
    use std::io::Read;
    use std::time::Duration;
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let conn = Remote::open("127.0.0.1", port).expect("the listener takes the connection");
    let mut remote = Remote::new(conn, "127.0.0.1", port as i32, "Voice", settings());
    let (mut peer, _) = listener.accept().unwrap();
    peer.set_read_timeout(Some(Duration::from_millis(1500))).unwrap();
    let drain = |peer: &mut std::net::TcpStream| {
        let (mut all, mut buf) = (Vec::new(), [0u8; 4096]);
        while let Ok(n @ 1..) = peer.read(&mut buf) {
            all.extend_from_slice(&buf[..n]);
        }
        all
    };
    let _handshake = drain(&mut peer);
    remote.phase = Phase::Play;
    // (the channel list is the payload's raw bytes, the channel of the packet itself a UTF-16 string)
    let voice = mc_voice::control::CHANNEL.as_bytes();

    // the login did not list the channel (Voice Chat was off): off in the session still sends nothing
    remote.voice_registered = false;
    remote.voice_late_register(false);
    assert!(!remote.voice_registered && !contains(&drain(&mut peer), voice));

    // on: a REGISTER with the channel goes out
    remote.voice_late_register(true);
    assert!(remote.voice_registered);
    let sent = drain(&mut peer);
    assert!(contains(&sent, &utf16(mc_net::skin_channel::REGISTER)) && contains(&sent, voice), "REGISTER with the voice channel: {} bytes", sent.len());

    // once: a second call, and one with the channel listed at the login, write nothing
    remote.voice_late_register(true);
    assert!(drain(&mut peer).is_empty());

    // not while the connection is not playing
    remote.voice_registered = false;
    remote.phase = Phase::WaitLogin;
    remote.voice_late_register(true);
    assert!(!remote.voice_registered && drain(&mut peer).is_empty());
}
