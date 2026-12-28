//! Speaking instead of typing. The microphone is on only between `listen` and `heard`, what it
//! heard is kept only until it is written down, and none of it leaves this computer.
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{ErrorKind, FromSample, Sample, SampleFormat, SizedSample};
use tauri::{AppHandle, Manager, State};
use timebox_ai::{Ears, Local, Status, HERTZ};

use crate::Answer;

/// The screen stops by itself a little before this.
const LONGEST: usize = 125;
/// Sound quieter than this all the way through is a microphone that is off or not allowed.
const SILENT: f32 = 0.002;

#[derive(Default)]
struct Recording {
    sound: Vec<f32>,
    rate: u32,
}

/// Dropping the sender turns the microphone off.
type Listening = (Sender<()>, Arc<Mutex<Recording>>);

pub struct Voice {
    local: Arc<Local<dyn Ears>>,
    on: Mutex<Option<Listening>>,
}

pub fn open(app: &tauri::App) -> tauri::Result<Voice> {
    Ok(Voice {
        local: Arc::new(Local::voice(&app.path().data_dir()?)),
        on: Mutex::default(),
    })
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

pub fn rest(app: &AppHandle) {
    app.state::<Voice>().local.rest();
}

#[tauri::command]
pub fn voice_status(voice: State<Voice>) -> Status {
    voice.local.status()
}

/// Returns when it is on, or when the download was stopped.
#[tauri::command]
pub async fn voice_turn_on(voice: State<'_, Voice>) -> Answer<()> {
    voice.local.turn_on().await.map_err(|e| e.to_string())
}

#[tauri::command]
pub fn voice_stop(voice: State<Voice>) {
    voice.local.stop();
}

#[tauri::command]
pub async fn voice_turn_off(voice: State<'_, Voice>) -> Answer<()> {
    let local = voice.local.clone();
    away(move || local.turn_off().map_err(|e| e.to_string())).await
}

async fn away<T: Send + 'static>(work: impl FnOnce() -> Answer<T> + Send + 'static) -> Answer<T> {
    tauri::async_runtime::spawn_blocking(work)
        .await
        .unwrap_or_else(|e| Err(e.to_string()))
}

/// Turns the microphone on. Returns once it is, or says why it can't.
#[tauri::command]
pub async fn listen(voice: State<'_, Voice>) -> Answer<()> {
    if !voice.local.on() {
        return Err("Turn on voice in Connections first.".into());
    }
    let recording = Arc::<Mutex<Recording>>::default();
    let (stop, stopped) = channel();
    let (say, started) = channel();
    let into = recording.clone();
    // The microphone has to stay on the thread that opened it.
    std::thread::spawn(move || record(into, &stopped, &say));
    away(move || {
        started
            .recv_timeout(Duration::from_secs(20))
            .unwrap_or_else(|_| Err("The microphone did not answer.".into()))
    })
    .await?;
    *lock(&voice.on) = Some((stop, recording));
    Ok(())
}

/// Turns the microphone off and says what it heard, or forgets it when `keep` is false.
#[tauri::command]
pub async fn heard(voice: State<'_, Voice>, keep: bool) -> Answer<String> {
    let Some((stop, recording)) = lock(&voice.on).take() else {
        return Ok(String::new());
    };
    drop(stop);
    let Recording { sound, rate } = std::mem::take(&mut *lock(&recording));
    if !keep {
        return Ok(String::new());
    }
    if !sound.iter().any(|s| s.abs() > SILENT) {
        return Err(format!(
            "TimeBox heard nothing. Check your microphone, and that {} lets TimeBox use it.",
            if cfg!(target_os = "macos") {
                "System Settings, Privacy & Security, Microphone"
            } else {
                "Settings, Privacy & security, Microphone"
            }
        ));
    }
    let local = voice.local.clone();
    away(move || {
        local
            .hear(&resample(&sound, rate))
            .map_err(|e| e.to_string())
    })
    .await
}

/// Averages the samples that fall into each new one, which also takes out what is too high to keep.
fn resample(sound: &[f32], rate: u32) -> Vec<f32> {
    let step = f64::from(rate) / f64::from(HERTZ);
    (0..(sound.len() as f64 / step) as usize)
        .map(|i| {
            let from = (i as f64 * step) as usize;
            let to = (((i + 1) as f64 * step) as usize).clamp(from + 1, sound.len().max(from + 1));
            let part = &sound[from.min(sound.len() - 1)..to.min(sound.len())];
            part.iter().sum::<f32>() / part.len() as f32
        })
        .collect()
}

fn record(into: Arc<Mutex<Recording>>, stopped: &Receiver<()>, say: &Sender<Answer<()>>) {
    match open_microphone(into) {
        Ok(stream) => {
            let _ = say.send(Ok(()));
            // Ends when the sender is dropped.
            let _ = stopped.recv();
            drop(stream);
        }
        Err(e) => {
            let _ = say.send(Err(match e.kind() {
                ErrorKind::PermissionDenied => {
                    "This computer does not let TimeBox use the microphone. Allow it in the privacy settings.".into()
                }
                _ => format!("The microphone could not be used: {e}"),
            }));
        }
    }
}

fn open_microphone(into: Arc<Mutex<Recording>>) -> Result<cpal::Stream, cpal::Error> {
    let device = cpal::default_host()
        .default_input_device()
        .ok_or(ErrorKind::DeviceNotAvailable)?;
    let config = device.default_input_config()?;
    lock(&into).rate = config.sample_rate();
    let stream = match config.sample_format() {
        SampleFormat::I16 => stream::<i16>(&device, &config, into),
        SampleFormat::I32 => stream::<i32>(&device, &config, into),
        SampleFormat::U16 => stream::<u16>(&device, &config, into),
        _ => stream::<f32>(&device, &config, into),
    }?;
    stream.play()?;
    Ok(stream)
}

fn stream<T: SizedSample>(
    device: &cpal::Device,
    config: &cpal::SupportedStreamConfig,
    into: Arc<Mutex<Recording>>,
) -> Result<cpal::Stream, cpal::Error>
where
    f32: FromSample<T>,
{
    let channels = usize::from(config.channels()).max(1);
    let most = LONGEST * config.sample_rate() as usize;
    device.build_input_stream(
        (*config).into(),
        move |data: &[T], _: &_| {
            let mut r = lock(&into);
            if r.sound.len() < most {
                r.sound.extend(data.chunks(channels).map(|all| {
                    all.iter().map(|s| f32::from_sample(*s)).sum::<f32>() / all.len() as f32
                }));
            }
        },
        // What was heard until then is still written down.
        |_| {},
        None,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sound_keeps_its_length_and_pitch() {
        for rate in [8_000, 16_000, 44_100, 48_000] {
            let wave = |hz: u32, n: usize| -> Vec<f32> {
                (0..n)
                    .map(|i| (i as f32 / hz as f32 * 300.0 * std::f32::consts::TAU).sin())
                    .collect()
            };
            let out = resample(&wave(rate, rate as usize * 2), rate);
            assert!(
                (out.len() as i64 - 32_000).abs() <= 1,
                "{rate}: {}",
                out.len()
            );
            let turns = out.windows(2).filter(|w| w[0] < 0.0 && w[1] >= 0.0).count();
            assert!((598..=601).contains(&turns), "{rate}: {turns}");
        }
        assert!(resample(&[], 48_000).is_empty());
    }
}
