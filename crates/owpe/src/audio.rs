use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::thread;
use std::time::Duration;

use windows::Win32::Media::Audio::{
    eConsole, eRender, IAudioCaptureClient, IAudioClient, IMMDeviceEnumerator, MMDeviceEnumerator,
    AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_LOOPBACK, WAVEFORMATEX,
};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, CLSCTX_ALL,
    COINIT_MULTITHREADED,
};

static AUDIO_RUNNING: AtomicBool = AtomicBool::new(false);
static AUDIO_ENABLED: AtomicBool = AtomicBool::new(true);
static AUDIO_LEVEL: AtomicU32 = AtomicU32::new(0);
static AUDIO_BASS: AtomicU32 = AtomicU32::new(0);

#[inline]
pub fn set_enabled(enabled: bool) {
    AUDIO_ENABLED.store(enabled, Ordering::Relaxed);
    if !enabled {
        AUDIO_LEVEL.store(0.0f32.to_bits(), Ordering::Relaxed);
        AUDIO_BASS.store(0.0f32.to_bits(), Ordering::Relaxed);
    }
}

#[inline]
pub fn current_level() -> (f32, f32) {
    if !AUDIO_ENABLED.load(Ordering::Relaxed) {
        return (0.0, 0.0);
    }
    let lvl = f32::from_bits(AUDIO_LEVEL.load(Ordering::Relaxed));
    let bass = f32::from_bits(AUDIO_BASS.load(Ordering::Relaxed));
    (lvl, bass)
}

/// Spawns a lightweight background WASAPI loopback listener that measures
/// real-time system audio amplitude and low-frequency energy with near-zero CPU.
pub fn start_audio_monitor() {
    if AUDIO_RUNNING.swap(true, Ordering::SeqCst) {
        return;
    }
    let _ = thread::Builder::new()
        .name("owpe-wasapi-audio".into())
        .spawn(|| {
            loop {
                if !AUDIO_ENABLED.load(Ordering::Relaxed) {
                    thread::sleep(Duration::from_millis(200));
                    continue;
                }
                let _ = run_loopback_session();
                // Retry calmly if default audio device changed or none attached
                AUDIO_LEVEL.store(0.0f32.to_bits(), Ordering::Relaxed);
                AUDIO_BASS.store(0.0f32.to_bits(), Ordering::Relaxed);
                thread::sleep(Duration::from_millis(1200));
            }
        });
}

fn run_loopback_session() -> Result<(), String> {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let result = (|| -> Result<(), String> {
            let enumerator: IMMDeviceEnumerator =
                CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)
                    .map_err(|e| format!("MMDeviceEnumerator: {e}"))?;
            let device = enumerator
                .GetDefaultAudioEndpoint(eRender, eConsole)
                .map_err(|e| format!("GetDefaultAudioEndpoint: {e}"))?;
            let client: IAudioClient = device
                .Activate(CLSCTX_ALL, None)
                .map_err(|e| format!("IAudioClient::Activate: {e}"))?;

            let fmt_ptr = client
                .GetMixFormat()
                .map_err(|e| format!("GetMixFormat: {e}"))?;
            let fmt: WAVEFORMATEX = *fmt_ptr;
            let channels = (fmt.nChannels as usize).max(1);
            let bits = fmt.wBitsPerSample;

            // 50ms buffer duration in 100-ns units
            let init_res = client.Initialize(
                AUDCLNT_SHAREMODE_SHARED,
                AUDCLNT_STREAMFLAGS_LOOPBACK,
                500_000,
                0,
                fmt_ptr,
                None,
            );
            CoTaskMemFree(Some(fmt_ptr.cast()));
            init_res.map_err(|e| format!("IAudioClient::Initialize: {e}"))?;

            let capture: IAudioCaptureClient = client
                .GetService()
                .map_err(|e| format!("GetService(IAudioCaptureClient): {e}"))?;
            client
                .Start()
                .map_err(|e| format!("IAudioClient::Start: {e}"))?;

            let mut smooth_lvl = 0.0f32;
            let mut smooth_bass = 0.0f32;
            let mut lp_state = 0.0f32;

            loop {
                if !AUDIO_ENABLED.load(Ordering::Relaxed) {
                    smooth_lvl = 0.0;
                    smooth_bass = 0.0;
                    AUDIO_LEVEL.store(0.0f32.to_bits(), Ordering::Relaxed);
                    AUDIO_BASS.store(0.0f32.to_bits(), Ordering::Relaxed);
                    thread::sleep(Duration::from_millis(120));
                    continue;
                }

                let mut sum_sq = 0.0f32;
                let mut bass_sq = 0.0f32;
                let mut sample_count = 0usize;

                loop {
                    let next_len = match capture.GetNextPacketSize() {
                        Ok(n) => n,
                        Err(_) => return Err("Device lost".into()),
                    };
                    if next_len == 0 {
                        break;
                    }
                    let mut data_ptr = std::ptr::null_mut();
                    let mut frames = 0u32;
                    let mut flags = 0u32;
                    if capture
                        .GetBuffer(&mut data_ptr, &mut frames, &mut flags, None, None)
                        .is_err()
                    {
                        return Err("GetBuffer failed".into());
                    }

                    // Bit 1 (AUDCLNT_BUFFERFLAGS_SILENT = 0x2) means silence
                    if (flags & 0x2) == 0 && !data_ptr.is_null() && frames > 0 {
                        if bits == 32 {
                            let floats = std::slice::from_raw_parts(
                                data_ptr.cast::<f32>(),
                                frames as usize * channels,
                            );
                            for frame in floats.chunks_exact(channels) {
                                let mono = frame.iter().copied().sum::<f32>() / channels as f32;
                                // Simple single-pole low-pass filter (~180 Hz at 48 kHz) for bass
                                lp_state += 0.035 * (mono - lp_state);
                                sum_sq += mono * mono;
                                bass_sq += lp_state * lp_state;
                                sample_count += 1;
                            }
                        } else if bits == 16 {
                            let pcm = std::slice::from_raw_parts(
                                data_ptr.cast::<i16>(),
                                frames as usize * channels,
                            );
                            for frame in pcm.chunks_exact(channels) {
                                let mono = frame.iter().map(|&s| s as f32 / 32768.0).sum::<f32>()
                                    / channels as f32;
                                lp_state += 0.035 * (mono - lp_state);
                                sum_sq += mono * mono;
                                bass_sq += lp_state * lp_state;
                                sample_count += 1;
                            }
                        }
                    }

                    let _ = capture.ReleaseBuffer(frames);
                }

                if sample_count > 0 {
                    let rms = (sum_sq / sample_count as f32).sqrt();
                    let bass_rms = (bass_sq / sample_count as f32).sqrt();
                    let target_lvl = (rms * 3.8).clamp(0.0, 1.0);
                    let target_bass = (bass_rms * 5.2).clamp(0.0, 1.0);
                    smooth_lvl = smooth_lvl * 0.65 + target_lvl * 0.35;
                    smooth_bass = smooth_bass * 0.62 + target_bass * 0.38;
                } else {
                    smooth_lvl *= 0.86;
                    smooth_bass *= 0.86;
                }

                AUDIO_LEVEL.store(smooth_lvl.to_bits(), Ordering::Relaxed);
                AUDIO_BASS.store(smooth_bass.to_bits(), Ordering::Relaxed);
                thread::sleep(Duration::from_millis(20));
            }
        })();
        CoUninitialize();
        result
    }
}
