//! The microphone: a `cpal` input stream on a thread of its own (the stream is not `Send`), converting whatever the device delivers to mono
//! `f32` and pushing it into a lock-free ring. Nothing else runs in the audio callback. The stream is only ever opened by the voice engine
//! (never with `voice_enabled` off), and its samples are never stored: the voice thread reads them out of the ring into the capture chain.

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::FromSample;
use mc_voice::ring::Ring;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// The names of the input devices, in the order the host lists them (cached for a few seconds: listing devices can take a while on Windows).
pub fn input_device_names() -> Vec<String> {
    static CACHE: Mutex<Option<(Instant, Vec<String>)>> = Mutex::new(None);
    let mut c = CACHE.lock().unwrap();
    if let Some((at, names)) = c.as_ref() {
        if at.elapsed() < Duration::from_secs(5) {
            return names.clone();
        }
    }
    let names: Vec<String> = cpal::default_host().input_devices().map(|d| d.filter_map(|d| d.name().ok()).collect()).unwrap_or_default();
    *c = Some((Instant::now(), names.clone()));
    names
}

pub struct MicInput {
    /// The device's sample rate; the samples in `ring` are mono at this rate.
    pub rate: u32,
    pub ring: Arc<Ring>,
    pub name: String,
    /// The device this was opened for (the `voice_mic_device` index, `None` = the default).
    pub device: Option<usize>,
    stop: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

fn build<T>(device: &cpal::Device, config: &cpal::StreamConfig, ring: Arc<Ring>) -> Result<cpal::Stream, String>
where
    T: cpal::SizedSample + Send + 'static,
    f32: cpal::FromSample<T>,
{
    let channels = config.channels as usize;
    let mut mono: Vec<f32> = Vec::with_capacity(4096);
    device
        .build_input_stream(
            config,
            move |data: &[T], _: &cpal::InputCallbackInfo| {
                mono.clear();
                mono.extend(data.chunks_exact(channels).map(|f| f.iter().map(|s| f32::from_sample(*s)).sum::<f32>() / channels as f32));
                ring.push(&mono);
            },
            |e| eprintln!("[voice] microphone stream error: {e}"),
            None,
        )
        .map_err(|e| e.to_string())
}

impl MicInput {
    /// Opens input device number `device` (1 is the first of [`input_device_names`]) or the system default.
    pub fn open(device: Option<usize>) -> Result<MicInput, String> {
        let stop = Arc::new(AtomicBool::new(false));
        let (tx, rx) = std::sync::mpsc::channel::<Result<(u32, String, Arc<Ring>), String>>();
        let stop2 = stop.clone();
        let thread = std::thread::Builder::new()
            .name("voice-mic".into())
            .spawn(move || {
                let setup = || -> Result<(u32, String, Arc<Ring>, cpal::Stream), String> {
                    let host = cpal::default_host();
                    let dev = match device {
                        Some(n) => host.input_devices().map_err(|e| e.to_string())?.nth(n - 1).or_else(|| host.default_input_device()),
                        None => host.default_input_device(),
                    }
                    .ok_or("no microphone found")?;
                    let name = dev.name().unwrap_or_else(|_| "microphone".into());
                    let cfg = dev.default_input_config().map_err(|e| e.to_string())?;
                    let rate = cfg.sample_rate().0;
                    let format = cfg.sample_format();
                    let config: cpal::StreamConfig = cfg.into();
                    // one second of room: the voice thread drains it every 20 ms
                    let ring = Ring::new(rate as usize);
                    let stream = match format {
                        cpal::SampleFormat::F32 => build::<f32>(&dev, &config, ring.clone()),
                        cpal::SampleFormat::I16 => build::<i16>(&dev, &config, ring.clone()),
                        cpal::SampleFormat::U16 => build::<u16>(&dev, &config, ring.clone()),
                        other => Err(format!("unsupported sample format {other:?}")),
                    }?;
                    stream.play().map_err(|e| e.to_string())?;
                    Ok((rate, name, ring, stream))
                };
                match setup() {
                    Ok((rate, name, ring, stream)) => {
                        let _ = tx.send(Ok((rate, name, ring)));
                        while !stop2.load(Ordering::Relaxed) {
                            std::thread::park_timeout(Duration::from_millis(100));
                        }
                        drop(stream);
                    }
                    Err(e) => {
                        let _ = tx.send(Err(e));
                    }
                }
            })
            .map_err(|e| e.to_string())?;
        match rx.recv_timeout(Duration::from_secs(10)) {
            Ok(Ok((rate, name, ring))) => Ok(MicInput { rate, ring, name, device, stop, thread: Some(thread) }),
            Ok(Err(e)) => {
                let _ = thread.join();
                Err(e)
            }
            Err(_) => {
                stop.store(true, Ordering::Relaxed);
                Err("the microphone did not answer".into())
            }
        }
    }
}

impl Drop for MicInput {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(t) = self.thread.take() {
            t.thread().unpark();
            let _ = t.join();
        }
    }
}
