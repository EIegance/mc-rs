//! GP-3 C8: the commands a worker thread records (`Emu::side_begin`) are the commands the frame's thread would have queued.

use super::*;
use crate::emu::Emu;

/// What the commands did, in the order the emulator's worker ran them (one test uses it).
static LOG: Mutex<Vec<u32>> = Mutex::new(Vec::new());

fn log(v: u32) {
    LOG.lock().unwrap().push(v);
}

/// The calls a renderer makes: closures over their arguments, one with a payload.
fn calls(emu: &Emu, base: u32) {
    for k in 0..3u32 {
        let v = base + k;
        emu.post_pure(|| 0, move |_i: &mut Inner| log(v));
    }
    emu.post_with(|| 0, &[1, 2, 3, 4, 5], move |_i: &mut Inner, p: &[u8]| log(base + 100 + p.len() as u32));
}

#[test]
fn a_recording_replays_as_the_calls_the_frame_thread_would_have_made() {
    let emu = Emu::detached_with(true);
    // (the frame's thread queues first: it is the queue's thread from now on)
    emu.post_pure(|| 0, |_i: &mut Inner| log(1));

    // the same calls made by the frame's thread, captured, are what a worker's recording holds
    assert!(emu.stream_begin());
    calls(&emu, 10);
    let direct = emu.stream_end().expect("a clean capture");

    let mut rec = SideRec::default();
    std::thread::scope(|s| {
        s.spawn(|| {
            assert!(emu.side_begin(&mut rec), "a worker thread may record");
            calls(&emu, 10);
            emu.side_mark(7);
            calls(&emu, 20);
            emu.side_end();
        });
    });
    assert_eq!(rec.entries(), 8);
    assert_eq!(rec.marks(), &[(4, 7)]);
    assert!(rec.aborted().is_none());
    let side_words = rec.words(0, 4);
    let direct_words: Vec<u64> = direct.words.iter().map(|w| unsafe { w.assume_init() }).collect();
    assert_eq!(side_words, direct_words, "the entries are the queue's own, byte for byte");

    // replayed in two parts with the frame thread's own command between them, they run in order
    assert!(emu.side_replay(&rec, 0, 4));
    emu.post_pure(|| 0, |_i: &mut Inner| log(2));
    assert!(emu.side_replay(&rec, 4, 8));
    emu.finish();
    let got = LOG.lock().unwrap().clone();
    // 1: the first command; 10..: the capture's calls ran as they were made; then the replay of the recording's first part (10..), the frame
    // thread's command 2, and the rest (20..)
    let part = |b: u32| vec![b, b + 1, b + 2, b + 105];
    let want: Vec<u32> = [vec![1], part(10), part(10), vec![2], part(20)].concat();
    assert_eq!(got, want);
}

#[test]
fn a_command_that_needs_the_emulators_state_stops_the_recording() {
    let emu = Emu::detached_with(true);
    emu.post_pure(|| 0, |_i: &mut Inner| {});
    let mut rec = SideRec::default();
    let r = std::thread::scope(|s| {
        s.spawn(|| {
            assert!(emu.side_begin(&mut rec));
            emu.post_pure(|| 0, |_i: &mut Inner| {});
            let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| emu.run(|| 0, |_i: &mut Inner| 5)));
            emu.side_end();
            // (the thread goes on as an ordinary thread: a later sync command is not an abort)
            r
        })
        .join()
        .unwrap()
    });
    let payload = r.expect_err("the sync command unwound");
    assert!(payload.is::<SideAbort>());
    assert!(rec.aborted().is_some());
    assert_eq!(rec.entries(), 1, "what was recorded before it stays");
}

#[test]
fn the_frames_thread_does_not_record_and_an_unthreaded_emulator_does_not_either() {
    let emu = Emu::detached_with(true);
    emu.post_pure(|| 0, |_i: &mut Inner| {});
    let mut rec = SideRec::default();
    assert!(!emu.side_begin(&mut rec), "the queue's own thread queues");
    let plain = Emu::detached_with(false);
    std::thread::scope(|s| {
        s.spawn(|| assert!(!plain.side_begin(&mut rec)));
    });
}
