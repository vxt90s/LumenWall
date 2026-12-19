use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

use anyhow::Result;
use rustfft::{FftPlanner, num_complex::Complex32};
use wasapi::{DeviceEnumerator, Direction, SampleType, StreamMode, WasapiError, WaveFormat};

type Levels = (Arc<Mutex<[f32; 4]>>, Arc<Mutex<Option<String>>>);

pub struct Audio {
    stop: Arc<AtomicBool>,
    levels: Levels,
    thread: Option<JoinHandle<()>>,
}

impl Audio {
    pub fn start() -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let levels = Levels::default();
        let state = (stop.clone(), levels.clone());
        let thread = thread::spawn(move || {
            // Loopback capture ends when the default device changes or the
            // audio stack resets; keep reconnecting so audio-reactive
            // wallpapers recover without a daemon restart.
            let mut backoff = Duration::from_millis(500);
            while !state.0.load(Ordering::Acquire) {
                let attempt = Instant::now();
                match capture(&state.0, &state.1) {
                    Ok(()) => break,
                    Err(error) => {
                        if state.0.load(Ordering::Acquire) {
                            break;
                        }
                        if let Ok(mut slot) = state.1.1.lock() {
                            *slot = Some(format!("WASAPI loopback: {error:#}"));
                        }
                        // Poll the stop flag in short slices so shutdown
                        // never waits longer than 100 ms.
                        let remaining = backoff.saturating_sub(attempt.elapsed());
                        let mut waited = Duration::ZERO;
                        while waited < remaining && !state.0.load(Ordering::Acquire) {
                            let step = (remaining - waited).min(Duration::from_millis(100));
                            thread::sleep(step);
                            waited += step;
                        }
                        if attempt.elapsed() >= Duration::from_secs(10) {
                            backoff = Duration::from_millis(500);
                        } else {
                            backoff = (backoff * 2).min(Duration::from_secs(5));
                        }
                    }
                }
            }
        });
        Self {
            stop,
            levels,
            thread: Some(thread),
        }
    }

    pub fn levels(&self, gain: f32) -> [f32; 4] {
        let gain = if gain.is_finite() {
            gain.clamp(0.0, 3.0)
        } else {
            1.0
        };
        self.levels.0.lock().map_or([0.0; 4], |levels| {
            levels.map(|level| {
                let scaled = level * gain;
                if scaled.is_finite() {
                    scaled.clamp(0.0, 1.0)
                } else {
                    0.0
                }
            })
        })
    }

    pub fn error(&self) -> Option<String> {
        self.levels.1.lock().ok().and_then(|detail| detail.clone())
    }
}

impl Drop for Audio {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn capture(stop: &AtomicBool, levels: &Levels) -> Result<()> {
    struct Apartment;
    impl Drop for Apartment {
        fn drop(&mut self) {
            // SAFETY: Balances MTA initialization on this thread.
            unsafe {
                wasapi::deinitialize();
            }
        }
    }
    wasapi::initialize_mta().ok()?;
    let _apartment = Apartment;
    let enumerator = DeviceEnumerator::new()?;
    let device = enumerator.get_default_device(Direction::Render)?;
    let mut client = device.get_iaudioclient()?;
    let format = WaveFormat::new(32, 32, SampleType::Float, 48000, 2, None);
    let (_, minimum) = client.get_device_period()?;
    client.initialize_client(
        &format,
        Direction::Capture,
        StreamMode::EventsShared {
            autoconvert: true,
            buffer_duration_hns: minimum,
        },
        None,
    )?;
    let events = client.set_get_eventhandle()?;
    let reader = client.get_audiocaptureclient()?;
    let mut data = vec![0; client.get_buffer_size()? as usize * 8];
    let n = 2048;
    let fft = FftPlanner::new().plan_fft_forward(n);
    let mut spectrum = vec![Complex32::default(); n];
    let mut scratch = vec![Complex32::default(); fft.get_inplace_scratch_len()];
    let window: Vec<_> = (0..n)
        .map(|i| 0.5 - 0.5 * (std::f32::consts::TAU * i as f32 / n as f32).cos())
        .collect();
    let mut written = 0;
    client.start_stream()?;
    // The stream is live again; clear any stale failure report.
    if let Ok(mut slot) = levels.1.lock() {
        *slot = None;
    }
    while !stop.load(Ordering::Acquire) {
        match events.wait_for_event(65) {
            Ok(()) => {}
            Err(WasapiError::EventTimeout) => {
                if let Ok(mut value) = levels.0.lock() {
                    *value = value.map(|x| x * 0.70);
                }
                continue;
            }
            Err(error) => return Err(error.into()),
        }
        while reader.get_next_packet_size()?.unwrap_or(0) > 0 {
            let (count, info) = reader.read_from_device(&mut data)?;
            let byte_len = (count as usize).saturating_mul(8).min(data.len());
            for frame in data[..byte_len].as_chunks::<8>().0 {
                let sample = if info.flags.silent {
                    0.0
                } else {
                    let left = f32::from_le_bytes([frame[0], frame[1], frame[2], frame[3]]);
                    let right = f32::from_le_bytes([frame[4], frame[5], frame[6], frame[7]]);
                    let avg = (left + right) * 0.5;
                    if avg.is_finite() { avg } else { 0.0 }
                };
                spectrum[written] = Complex32::new(sample.clamp(-1.0, 1.0) * window[written], 0.0);
                written += 1;
                if written != n {
                    continue;
                }
                fft.process_with_scratch(&mut spectrum, &mut scratch);
                let band = |lo: usize, hi: usize| -> f32 {
                    spectrum[lo..hi]
                        .iter()
                        .map(Complex32::norm_sqr)
                        .sum::<f32>()
                        .sqrt()
                        / n as f32
                };
                let v = [
                    band(1, 11) * 12.0,
                    band(11, 85) * 16.0,
                    band(85, 511) * 22.0,
                    band(1, 511) * 8.0,
                ];
                if let Ok(mut current) = levels.0.lock() {
                    *current = std::array::from_fn(|i| {
                        let mixed = 0.4 * current[i] + 0.6 * v[i];
                        if mixed.is_finite() {
                            mixed.clamp(0.0, 1.0)
                        } else {
                            0.0
                        }
                    });
                }
                written = 0;
            }
        }
    }
    client.stop_stream()?;
    Ok(())
}
