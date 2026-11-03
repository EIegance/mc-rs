//! `voice_loopback` (VOICE V1): the whole voice pipeline without devices or a server. A signal (a speech-like synthetic one, or a 16 bit PCM WAV
//! file) goes through the capture chain (gate, Opus), a seeded network simulator and the receive chain (jitter buffer, decoder). Prints a table per
//! loss rate (concealed frames, FEC recoveries, late drops, the buffer, mouth-to-ear latency) and the CPU cost of one 20 ms frame of each chain.
//!
//! ```text
//! voice_loopback [--seconds 20] [--loss 0,5,15,30] [--seed 1] [--wav in.wav] [--out out.wav] [--denoise] [--agc] [--bitrate 24000]
//! ```
//!
//! Nothing is recorded: the WAV options read a file the user names and write the file the user names, only when given.

#![allow(clippy::chunks_exact_to_as_chunks)]

use mc_voice::capture::{Capture, CaptureConfig};
use mc_voice::gate::{GateConfig, Mode};
use mc_voice::netsim::{NetConfig, NetSim};
use mc_voice::resample::Resampler;
use mc_voice::stream::{FrameKind, SpeakerStream};
use mc_voice::{synth, FRAME_SAMPLES};
use std::time::Instant;

struct Args {
    seconds: usize,
    loss: Vec<f32>,
    seed: u64,
    wav: Option<String>,
    out: Option<String>,
    denoise: bool,
    agc: bool,
    bitrate: i32,
}

fn parse() -> Args {
    let mut a = Args { seconds: 20, loss: vec![0.0, 5.0, 15.0, 30.0], seed: 1, wav: None, out: None, denoise: false, agc: false, bitrate: 24_000 };
    let mut it = std::env::args().skip(1);
    while let Some(k) = it.next() {
        let mut val = |name: &str| it.next().unwrap_or_else(|| panic!("{name} needs a value"));
        match k.as_str() {
            "--seconds" => a.seconds = val("--seconds").parse().expect("seconds"),
            "--loss" => a.loss = val("--loss").split(',').map(|v| v.parse().expect("loss percent")).collect(),
            "--seed" => a.seed = val("--seed").parse().expect("seed"),
            "--wav" => a.wav = Some(val("--wav")),
            "--out" => a.out = Some(val("--out")),
            "--bitrate" => a.bitrate = val("--bitrate").parse().expect("bitrate"),
            "--denoise" => a.denoise = true,
            "--agc" => a.agc = true,
            other => panic!("unknown argument {other}"),
        }
    }
    a
}

/// A 16 bit PCM WAV as mono 48 kHz samples.
fn read_wav(path: &str) -> Vec<f32> {
    let b = std::fs::read(path).expect("read the WAV");
    assert!(b.len() > 44 && &b[0..4] == b"RIFF" && &b[8..12] == b"WAVE", "not a WAV file");
    let (mut pos, mut ch, mut rate, mut bits) = (12, 1usize, 48_000u32, 16u16);
    while pos + 8 <= b.len() {
        let id = &b[pos..pos + 4];
        let len = u32::from_le_bytes(b[pos + 4..pos + 8].try_into().unwrap()) as usize;
        let body = &b[pos + 8..(pos + 8 + len).min(b.len())];
        if id == b"fmt " {
            ch = u16::from_le_bytes([body[2], body[3]]) as usize;
            rate = u32::from_le_bytes(body[4..8].try_into().unwrap());
            bits = u16::from_le_bytes([body[14], body[15]]);
        } else if id == b"data" {
            assert_eq!(bits, 16, "only 16 bit PCM");
            let mono: Vec<f32> = body.chunks_exact(2 * ch).map(|f| f.chunks_exact(2).map(|s| i16::from_le_bytes([s[0], s[1]]) as f32 / 32768.0).sum::<f32>() / ch as f32).collect();
            let mut out = Vec::new();
            Resampler::new(rate, 48_000).process(&mono, &mut out);
            return out;
        }
        pos += 8 + len + (len & 1);
    }
    panic!("no data chunk");
}

fn write_wav(path: &str, x: &[f32]) {
    let n = x.len() * 2;
    let mut b = Vec::with_capacity(44 + n);
    b.extend_from_slice(b"RIFF");
    b.extend_from_slice(&(36 + n as u32).to_le_bytes());
    b.extend_from_slice(b"WAVEfmt ");
    b.extend_from_slice(&16u32.to_le_bytes());
    b.extend_from_slice(&1u16.to_le_bytes());
    b.extend_from_slice(&1u16.to_le_bytes());
    b.extend_from_slice(&48_000u32.to_le_bytes());
    b.extend_from_slice(&96_000u32.to_le_bytes());
    b.extend_from_slice(&2u16.to_le_bytes());
    b.extend_from_slice(&16u16.to_le_bytes());
    b.extend_from_slice(b"data");
    b.extend_from_slice(&(n as u32).to_le_bytes());
    for s in x {
        b.extend_from_slice(&((s.clamp(-1.0, 1.0) * 32767.0) as i16).to_le_bytes());
    }
    std::fs::write(path, b).expect("write the WAV");
}

fn cfg(a: &Args) -> CaptureConfig {
    CaptureConfig { denoise: a.denoise, agc: a.agc, bitrate: a.bitrate, gate: GateConfig { mode: Mode::PushToTalk, ..GateConfig::default() }, ..CaptureConfig::default() }
}

fn percentile(v: &mut [f64], p: f64) -> f64 {
    v.sort_by(|a, b| a.total_cmp(b));
    v[((v.len() as f64 * p).ceil() as usize).clamp(1, v.len()) - 1]
}

/// CPU of the chains: microseconds per 20 ms frame (mean, p99, max) for `capture` with the given options and for the receive tick.
fn cpu_cost(input: &[f32], keys: &[bool], a: &Args) {
    println!("CPU cost per 20 ms frame (this machine, {} build; one core; frames with the gate open):", if cfg!(debug_assertions) { "DEBUG" } else { "release" });
    for (name, denoise, agc) in [("capture: resample+gate+opus", false, false), ("capture + RNNoise", true, false), ("capture + RNNoise + AGC", true, true)] {
        let mut c = Capture::new(CaptureConfig { denoise, agc, ..cfg(a) }).unwrap();
        c.push_samples(input);
        let mut times = Vec::new();
        let mut packets = Vec::new();
        let mut f = 0;
        loop {
            let t = Instant::now();
            let Some(r) = c.next_frame(keys[f % keys.len()], false) else { break };
            let dt = t.elapsed().as_secs_f64() * 1.0e6;
            if let Some(p) = r.packet {
                times.push(dt);
                packets.push(p);
            }
            f += 1;
        }
        let mean = times.iter().sum::<f64>() / times.len() as f64;
        let p99 = percentile(&mut times.clone(), 0.99);
        let max = times.iter().cloned().fold(0.0, f64::max);
        println!("  {name:<30} mean {mean:6.1} us  p99 {p99:6.1} us  max {max:7.1} us   ({:.2} % of one core)", mean / 20_000.0 * 100.0);
        if !denoise {
            // the receive chain on the same packets
            let mut s = SpeakerStream::new().unwrap();
            let mut dt = Vec::new();
            let mut out = [0.0; FRAME_SAMPLES];
            for (k, p) in packets.iter().enumerate() {
                s.push(p.seq, p.flags, &p.data, k as u64 * 20);
                let t = Instant::now();
                s.tick(k as u64 * 20, &mut out);
                dt.push(t.elapsed().as_secs_f64() * 1.0e6);
            }
            let mean = dt.iter().sum::<f64>() / dt.len() as f64;
            let p99 = percentile(&mut dt.clone(), 0.99);
            let max = dt.iter().cloned().fold(0.0, f64::max);
            println!("  {:<30} mean {mean:6.1} us  p99 {p99:6.1} us  max {max:7.1} us   ({:.2} % of one core per speaker)", "receive: jitter+opus decode", mean / 20_000.0 * 100.0);
        }
    }
}

struct Row {
    loss: f32,
    sent: usize,
    net_lost: u64,
    voice: usize,
    fec: usize,
    plc: usize,
    late: u64,
    avg_buffer_ms: f64,
    target_ms: u64,
    latency_ms: f64,
    latency_max_ms: f64,
}

/// One pass of the signal through capture, the link and the receive chain.
fn pass(input: &[f32], keys: &[bool], a: &Args, loss: f32, out: Option<&mut Vec<f32>>) -> Row {
    let mut c = Capture::new(cfg(a)).unwrap();
    c.push_samples(input);
    let mut net: NetSim<(u32, u8, Vec<u8>)> = NetSim::new(NetConfig::lossy(loss), a.seed);
    let mut s = SpeakerStream::new().unwrap();
    let frames = c.frames_ready();
    let mut sent = 0;
    let (mut voice, mut fec, mut plc) = (0, 0, 0);
    let (mut buf_sum, mut buf_n) = (0.0, 0);
    let (mut lat_sum, mut lat_n, mut lat_max) = (0.0f64, 0usize, 0.0f64);
    let mut pcm = [0.0f32; FRAME_SAMPLES];
    let mut sink = out;
    let mut sent_at: std::collections::HashMap<u32, f64> = std::collections::HashMap::new();
    // the clock: frame i is captured at the END of its 20 ms, i.e. at (i + 1) * 20 ms; the listener ticks every 20 ms
    for i in 0..frames + 30 {
        let now = (i + 1) as f64 * 20.0;
        if i < frames {
            let r = c.next_frame(keys[i % keys.len()], false).unwrap();
            if let Some(p) = r.packet {
                sent += 1;
                sent_at.insert(p.seq, now);
                net.send(now, p.data.len() + 31 + 28, (p.seq, p.flags, p.data));
            }
        }
        for (t, (seq, flags, data)) in net.recv(now) {
            s.push(seq, flags, &data, t as u64);
        }
        let kind = s.tick(now as u64, &mut pcm);
        match kind {
            FrameKind::Voice => voice += 1,
            FrameKind::Recovered => fec += 1,
            FrameKind::Concealed => plc += 1,
            FrameKind::Silence => {}
        }
        if matches!(kind, FrameKind::Voice | FrameKind::Recovered) {
            if let Some(&cap_end) = sent_at.get(&s.last_seq()) {
                // (the frame's first sample was spoken 20 ms before the frame was complete)
                let l = now - (cap_end - 20.0);
                lat_sum += l;
                lat_n += 1;
                lat_max = lat_max.max(l);
            }
        }
        if kind != FrameKind::Silence {
            buf_sum += s.buffered_ms() as f64;
            buf_n += 1;
        }
        if let Some(o) = sink.as_deref_mut() {
            o.extend_from_slice(&pcm);
        }
    }
    let st = s.stats();
    Row {
        loss,
        sent,
        net_lost: net.stats.lost,
        voice,
        fec,
        plc,
        late: st.late,
        avg_buffer_ms: buf_sum / buf_n.max(1) as f64,
        target_ms: s.target_ms(),
        latency_ms: lat_sum / lat_n.max(1) as f64,
        latency_max_ms: lat_max,
    }
}

fn main() {
    let a = parse();
    let (input, keys): (Vec<f32>, Vec<bool>) = match &a.wav {
        Some(p) => {
            let x = read_wav(p);
            (x, vec![true])
        }
        None => synth::speech(a.seconds * 50),
    };
    println!("voice_loopback: {:.1} s of {}, bitrate {} bit/s, seed {}", input.len() as f64 / 48_000.0, if a.wav.is_some() { "WAV input" } else { "synthetic speech" }, a.bitrate, a.seed);
    cpu_cost(&input, &keys, &a);
    println!();
    println!("link: 30 ms base, 20 ms jitter, 2 % reordering; PTT held during the talk spurts");
    println!("{:>6} {:>7} {:>9} {:>7} {:>6} {:>6} {:>6} {:>10} {:>9} {:>14}", "loss %", "packets", "net lost", "voice", "fec", "plc", "late", "buffer ms", "target ms", "mouth-ear mean/max ms");
    let mut last_out = Vec::new();
    for &l in &a.loss {
        last_out.clear();
        let r = pass(&input, &keys, &a, l, Some(&mut last_out));
        println!(
            "{:>6.1} {:>7} {:>9} {:>7} {:>6} {:>6} {:>6} {:>10.1} {:>9} {:>8.0} /{:<5.0}",
            r.loss, r.sent, r.net_lost, r.voice, r.fec, r.plc, r.late, r.avg_buffer_ms, r.target_ms, r.latency_ms, r.latency_max_ms
        );
    }
    if let Some(p) = &a.out {
        write_wav(p, &last_out);
        println!("wrote {p} ({} s, the last loss rate)", last_out.len() as f64 / 48_000.0);
    }
}
