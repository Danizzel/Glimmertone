//! WASAPI-Wiedergabe im Shared- und Exclusive-Mode für Testplayer und Gerätetests.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::thread::{self, JoinHandle};

use wasapi::{AudioClient, Device, DeviceEnumerator, Direction, ShareMode, StreamMode, WaveFormat};
use windows::Win32::Media::Audio::{
    AUDCLNT_E_BUFFER_SIZE_ERROR, AUDCLNT_E_EVENTHANDLE_NOT_EXPECTED, AUDCLNT_E_UNSUPPORTED_FORMAT,
};

use crate::com::{ComGuard, EventHandle, WaitOutcome, wait_wake_or_audio};
use crate::device::{DeviceChoice, DeviceInfo, resolve_render_device};
use crate::error::{AudioError, is_buffer_not_aligned, is_device_in_use, is_invalid_arg, wasapi_hresult};
use crate::format::{
    SampleFormat, align_buffer_period_hns, encode_from_stereo, frames_to_hns, ms_to_hns, parse_wave_format,
};

/// Ausgabemodus für die Wiedergabe.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlayMode {
    Shared,
    Exclusive,
}

/// Einstellungen für einen Wiedergabestrom.
#[derive(Clone, Debug, PartialEq)]
pub struct PlayConfig {
    pub device: DeviceChoice,
    pub mode: PlayMode,
    pub format: SampleFormat,
    pub rate: u32,
    /// Gewünschte Puffergröße in Millisekunden (`None` = Standardperiode des Geräts).
    pub buffer_ms: Option<f64>,
}

/// Tatsächliche Parameter eines gestarteten Wiedergabestroms.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlaybackInfo {
    pub device: DeviceInfo,
    pub mode: PlayMode,
    pub format: SampleFormat,
    pub rate: u32,
    pub buffer_frames: u32,
    pub event_driven: bool,
}

/// Laufende Wiedergabe in einem eigenen Thread.
///
/// Beim `Drop` wird der Strom gestoppt und das Gerät sofort wieder freigegeben.
pub struct Playback {
    info: PlaybackInfo,
    stop: Arc<AtomicBool>,
    finished: Arc<AtomicBool>,
    wake: Arc<EventHandle>,
    result: Arc<Mutex<Option<Result<(), AudioError>>>>,
    thread: Option<JoinHandle<()>>,
}

impl Playback {
    /// Startet die Wiedergabe eines planaren Stereosignals (`left.len() == right.len()`).
    ///
    /// Kehrt erst zurück, wenn der WASAPI-Strom geöffnet und gestartet ist, oder liefert den
    /// genauen Öffnungsfehler zurück.
    pub fn start(config: PlayConfig, left: Vec<f32>, right: Vec<f32>) -> Result<Self, AudioError> {
        validate_config(&config, &left, &right)?;

        let wake = Arc::new(EventHandle::new()?);
        let stop = Arc::new(AtomicBool::new(false));
        let finished = Arc::new(AtomicBool::new(false));
        let result: Arc<Mutex<Option<Result<(), AudioError>>>> = Arc::new(Mutex::new(None));
        let (tx_ready, rx_ready) = mpsc::sync_channel::<Result<PlaybackInfo, AudioError>>(1);

        let t_stop = Arc::clone(&stop);
        let t_finished = Arc::clone(&finished);
        let t_wake = Arc::clone(&wake);
        let t_result = Arc::clone(&result);

        let handle = thread::Builder::new()
            .name("gt-audio-player".to_owned())
            .spawn(move || {
                playback_thread(config, left, right, t_stop, t_finished, t_wake, tx_ready, t_result);
            })
            .map_err(|err| {
                AudioError::InvalidArgument(format!("Wiedergabe-Thread konnte nicht gestartet werden: {err}"))
            })?;

        match rx_ready.recv() {
            Ok(Ok(info)) => Ok(Self { info, stop, finished, wake, result, thread: Some(handle) }),
            Ok(Err(err)) => {
                let _ = handle.join();
                Err(err)
            }
            Err(_) => {
                let _ = handle.join();
                Err(AudioError::InvalidArgument(
                    "Wiedergabe-Thread wurde unerwartet vor dem Start beendet".to_owned(),
                ))
            }
        }
    }

    pub fn info(&self) -> &PlaybackInfo {
        &self.info
    }

    pub fn is_finished(&self) -> bool {
        self.finished.load(Ordering::Acquire)
    }

    /// Beendet die Wiedergabe sofort und gibt das Audiogerät frei.
    pub fn stop(mut self) -> Result<(), AudioError> {
        self.stop.store(true, Ordering::Release);
        self.wake.set();
        self.join_and_take_result()
    }

    /// Wartet bis alle Samples vollständig abgespielt wurden.
    pub fn wait(mut self) -> Result<(), AudioError> {
        self.join_and_take_result()
    }

    fn join_and_take_result(&mut self) -> Result<(), AudioError> {
        if let Some(handle) = self.thread.take() {
            let _ = handle.join();
        }
        let mut guard = self.result.lock().unwrap_or_else(|e| e.into_inner());
        guard.take().unwrap_or(Ok(()))
    }
}

impl Drop for Playback {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        self.wake.set();
        if let Some(handle) = self.thread.take() {
            let _ = handle.join();
        }
    }
}

/// Blockierende Kurzform: spielt das komplette Stereosignal ab und gibt die Stromdaten zurück.
pub fn play(config: PlayConfig, left: &[f32], right: &[f32]) -> Result<PlaybackInfo, AudioError> {
    let playback = Playback::start(config, left.to_vec(), right.to_vec())?;
    let info = playback.info().clone();
    playback.wait()?;
    Ok(info)
}

fn validate_config(config: &PlayConfig, left: &[f32], right: &[f32]) -> Result<(), AudioError> {
    if left.len() != right.len() {
        return Err(AudioError::InvalidArgument(format!(
            "Linker ({}) und rechter Kanal ({}) haben verschiedene Längen",
            left.len(),
            right.len()
        )));
    }
    if config.rate == 0 {
        return Err(AudioError::InvalidArgument("Abtastrate muss größer als 0 sein".to_owned()));
    }
    if let Some(ms) = config.buffer_ms
        && (!ms.is_finite() || ms <= 0.0)
    {
        return Err(AudioError::InvalidArgument(format!(
            "Puffergröße muss positiv sein (erhalten: {ms} ms)"
        )));
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn playback_thread(
    config: PlayConfig,
    left: Vec<f32>,
    right: Vec<f32>,
    stop: Arc<AtomicBool>,
    finished: Arc<AtomicBool>,
    wake: Arc<EventHandle>,
    tx_ready: mpsc::SyncSender<Result<PlaybackInfo, AudioError>>,
    result_slot: Arc<Mutex<Option<Result<(), AudioError>>>>,
) {
    let _com = match ComGuard::new() {
        Ok(guard) => guard,
        Err(err) => {
            let _ = tx_ready.send(Err(err));
            finished.store(true, Ordering::Release);
            return;
        }
    };

    let opened = match open_playback_stream(&config) {
        Ok(stream) => stream,
        Err(err) => {
            let _ = tx_ready.send(Err(err));
            finished.store(true, Ordering::Release);
            return;
        }
    };

    let run_res = run_playback_loop(opened, &left, &right, &stop, &wake, tx_ready);

    {
        let mut guard = result_slot.lock().unwrap_or_else(|e| e.into_inner());
        *guard = Some(run_res);
    }
    finished.store(true, Ordering::Release);
}

struct OpenedPlayback {
    client: AudioClient,
    render_client: wasapi::AudioRenderClient,
    audio_event: Option<wasapi::Handle>,
    info: PlaybackInfo,
    block_align: usize,
}

fn open_playback_stream(config: &PlayConfig) -> Result<OpenedPlayback, AudioError> {
    let enumerator =
        DeviceEnumerator::new().map_err(|err| AudioError::from_wasapi("Geräte-Enumerator öffnen", err))?;
    let (device, dev_info) = resolve_render_device(&enumerator, &config.device)?;

    let (client, event_driven) = match config.mode {
        PlayMode::Shared => open_shared_client(&device, config)?,
        PlayMode::Exclusive => open_exclusive_client(&device, &dev_info, config)?,
    };

    let audio_event = if event_driven {
        Some(
            client
                .set_get_eventhandle()
                .map_err(|err| AudioError::from_wasapi("Ausgabe-Ereignis anlegen", err))?,
        )
    } else {
        None
    };

    let buffer_frames =
        client.get_buffer_size().map_err(|err| AudioError::from_wasapi("Puffergröße abfragen", err))?;
    let render_client =
        client.get_audiorenderclient().map_err(|err| AudioError::from_wasapi("Render-Client öffnen", err))?;

    let block_align = config.format.bytes_per_sample() * 2;
    let info = PlaybackInfo {
        device: dev_info,
        mode: config.mode,
        format: config.format,
        rate: config.rate,
        buffer_frames,
        event_driven,
    };

    Ok(OpenedPlayback { client, render_client, audio_event, info, block_align })
}

fn open_shared_client(device: &Device, config: &PlayConfig) -> Result<(AudioClient, bool), AudioError> {
    let mut client =
        device.get_iaudioclient().map_err(|err| AudioError::from_wasapi("Audioclient aktivieren", err))?;
    let (def_period, min_period) = client.get_device_period().unwrap_or((100_000, 100_000));
    let buffer_duration_hns = match config.buffer_ms {
        Some(ms) => ms_to_hns(ms).max(min_period),
        None => (def_period.saturating_mul(2)).max(200_000),
    };

    let desired_fmt = config.format.to_wave_format(config.rate, 2, None);
    let exact_mix = client
        .get_mixformat()
        .ok()
        .and_then(|mix| parse_wave_format(&mix).ok())
        .is_some_and(|p| p.sample == config.format && p.rate == config.rate && p.channels == 2);

    // Ohne Umwandlung öffnen, wenn das gewünschte Format exakt dem Mischformat entspricht;
    // sonst übernimmt die Windows-Audio-Engine im Shared Mode die Anpassung.
    let autoconvert = !exact_mix || !matches!(client.is_supported(&desired_fmt, ShareMode::Shared), Ok(None));

    let mode = StreamMode::EventsShared { autoconvert, buffer_duration_hns };
    client
        .initialize_client(&desired_fmt, Direction::Render, mode, None)
        .map_err(|err| format_init_error("Shared-Wiedergabe initialisieren", config, err))?;

    Ok((client, true))
}

fn open_exclusive_client(
    device: &Device,
    dev_info: &DeviceInfo,
    config: &PlayConfig,
) -> Result<(AudioClient, bool), AudioError> {
    let probe_client =
        device.get_iaudioclient().map_err(|err| AudioError::from_wasapi("Audioclient aktivieren", err))?;

    let desired_fmt = config.format.to_wave_format(config.rate, 2, None);
    // Nur Kanalmasken-/Header-Varianten desselben Sample-Formats prüfen, niemals still ersetzen.
    let accepted_fmt = probe_client.is_supported_exclusive_with_quirks(&desired_fmt).map_err(|_| {
        AudioError::UnsupportedFormat {
            message: format!(
                "Gerät „{}“ unterstützt {} bei {} Hz (Stereo) im Exclusive Mode nicht",
                dev_info.name, config.format, config.rate
            ),
            hresult: Some(AUDCLNT_E_UNSUPPORTED_FORMAT),
        }
    })?;

    let (def_period, min_period) = probe_client.get_device_period().unwrap_or((100_000, 100_000));
    let desired_hns = match config.buffer_ms {
        Some(ms) => ms_to_hns(ms).max(min_period),
        None => def_period.max(min_period),
    };
    let initial_hns =
        align_buffer_period_hns(desired_hns, min_period, config.rate, accepted_fmt.get_blockalign(), 128);
    drop(probe_client);

    match init_exclusive_attempt(device, &accepted_fmt, config, initial_hns, true) {
        Ok(client) => Ok((client, true)),
        Err(err) if can_fallback_to_polling(&err) => {
            // Einzelne Treiber erlauben Exclusive Mode nur im Polling-Betrieb.
            let client = init_exclusive_attempt(device, &accepted_fmt, config, initial_hns, false).map_err(
                |poll_err| {
                    format_init_error("Exclusive-Wiedergabe (Polling) initialisieren", config, poll_err)
                },
            )?;
            Ok((client, false))
        }
        Err(err) => Err(format_init_error("Exclusive-Wiedergabe initialisieren", config, err)),
    }
}

fn can_fallback_to_polling(err: &wasapi::WasapiError) -> bool {
    if is_device_in_use(err) {
        return false;
    }
    is_invalid_arg(err)
        || matches!(
            wasapi_hresult(err),
            Some(AUDCLNT_E_EVENTHANDLE_NOT_EXPECTED | AUDCLNT_E_BUFFER_SIZE_ERROR)
        )
}

fn init_exclusive_attempt(
    device: &Device,
    wave_fmt: &WaveFormat,
    config: &PlayConfig,
    period_hns: i64,
    event_driven: bool,
) -> Result<AudioClient, wasapi::WasapiError> {
    let mut client = device.get_iaudioclient()?;
    let mode = make_exclusive_mode(period_hns, event_driven);
    match client.initialize_client(wave_fmt, Direction::Render, mode, None) {
        Ok(()) => Ok(client),
        Err(err) if is_buffer_not_aligned(&err) => {
            // Microsoft-Vorgehen bei `AUDCLNT_E_BUFFER_SIZE_NOT_ALIGNED`:
            // 1. Vom Treiber gewählte ausgerichtete Framezahl abfragen.
            let aligned_frames = client.get_buffer_size()?;
            if aligned_frames == 0 {
                return Err(err);
            }
            // 2. Alten Client verwerfen.
            drop(client);
            // 3. Neue Dauer in 100-ns-Schritten berechnen.
            let aligned_hns = frames_to_hns(aligned_frames, config.rate);
            // 4. Neuen Audioclient anfordern und erneut initialisieren.
            let mut retry_client = device.get_iaudioclient()?;
            let retry_mode = make_exclusive_mode(aligned_hns, event_driven);
            retry_client.initialize_client(wave_fmt, Direction::Render, retry_mode, None)?;
            Ok(retry_client)
        }
        Err(err) => Err(err),
    }
}

fn make_exclusive_mode(period_hns: i64, event_driven: bool) -> StreamMode {
    if event_driven {
        StreamMode::EventsExclusive { period_hns }
    } else {
        // Im Polling-Exclusive erlaubt `period_hns = 0` beliebige ausgerichtete Pufferdauern.
        StreamMode::PollingExclusive { buffer_duration_hns: period_hns, period_hns: 0 }
    }
}

fn format_init_error(context: &str, config: &PlayConfig, err: wasapi::WasapiError) -> AudioError {
    if wasapi_hresult(&err) == Some(AUDCLNT_E_UNSUPPORTED_FORMAT) {
        return AudioError::UnsupportedFormat {
            message: format!(
                "{context}: Format {} bei {} Hz ({:?}) wird nicht unterstützt",
                config.format, config.rate, config.mode
            ),
            hresult: Some(AUDCLNT_E_UNSUPPORTED_FORMAT),
        };
    }
    AudioError::from_wasapi(context, err)
}

fn run_playback_loop(
    opened: OpenedPlayback,
    left: &[f32],
    right: &[f32],
    stop: &AtomicBool,
    wake: &EventHandle,
    tx_ready: mpsc::SyncSender<Result<PlaybackInfo, AudioError>>,
) -> Result<(), AudioError> {
    let total_frames = left.len();
    let buffer_frames = opened.info.buffer_frames as usize;
    let format = opened.info.format;
    let block_align = opened.block_align;

    // Ausgabepuffer einmalig vorab anlegen; im Wiedergabe-Loop keine Allokationen.
    let mut byte_buf = vec![0u8; buffer_frames.max(1) * block_align];
    let mut cursor = 0usize;
    let mut trailing_silence = 0usize;
    let drain_target = if opened.info.mode == PlayMode::Exclusive && opened.info.event_driven {
        buffer_frames.saturating_mul(2)
    } else {
        buffer_frames
    };

    let mut write_frames = |frames_to_write: usize,
                            cursor: &mut usize,
                            trailing_silence: &mut usize|
     -> Result<(), AudioError> {
        if frames_to_write == 0 {
            return Ok(());
        }
        let frames = frames_to_write.min(buffer_frames);
        let total_bytes = frames * block_align;
        let remaining = total_frames.saturating_sub(*cursor);
        let audio_frames = remaining.min(frames);

        if audio_frames > 0 {
            let written = encode_from_stereo(
                format,
                &left[*cursor..*cursor + audio_frames],
                &right[*cursor..*cursor + audio_frames],
                &mut byte_buf[..audio_frames * block_align],
            );
            *cursor += written;
        }
        if audio_frames < frames {
            byte_buf[audio_frames * block_align..total_bytes].fill(0);
            *trailing_silence += frames - audio_frames;
        }

        opened
            .render_client
            .write_to_device(&byte_buf[..total_bytes], None)
            .map_err(|err| AudioError::from_wasapi("Samples in Ausgabepuffer schreiben", err))
    };

    // Vor `Start` den Puffer mit den ersten Samples vorfüllen (WASAPI-Vorgabe).
    let initial_space = match opened
        .client
        .get_available_space_in_frames()
        .map_err(|err| AudioError::from_wasapi("Freien Ausgabepuffer abfragen", err))
    {
        Ok(frames) => frames as usize,
        Err(err) => {
            let _ = tx_ready.send(Err(err.clone()));
            return Err(err);
        }
    };
    if let Err(err) = write_frames(initial_space, &mut cursor, &mut trailing_silence) {
        let _ = tx_ready.send(Err(err.clone()));
        return Err(err);
    }

    if let Err(err) =
        opened.client.start_stream().map_err(|err| AudioError::from_wasapi("Wiedergabe starten", err))
    {
        let _ = tx_ready.send(Err(err.clone()));
        return Err(err);
    }
    let _ = tx_ready.send(Ok(opened.info.clone()));

    let buffer_ms =
        ((u64::from(opened.info.buffer_frames) * 1_000) / u64::from(opened.info.rate)).max(2) as u32;
    let wait_ms = if opened.audio_event.is_some() {
        (buffer_ms.saturating_mul(4)).max(500)
    } else {
        (buffer_ms / 2).clamp(1, 20)
    };

    let mut loop_res = Ok(());
    while !stop.load(Ordering::Acquire) {
        if cursor >= total_frames && trailing_silence >= drain_target {
            break;
        }

        match wait_wake_or_audio(wake, opened.audio_event.as_ref(), wait_ms) {
            WaitOutcome::Wake => {
                if stop.load(Ordering::Acquire) {
                    break;
                }
            }
            WaitOutcome::Audio | WaitOutcome::Timeout => {}
        }

        if stop.load(Ordering::Acquire) {
            break;
        }

        let available = match opened.client.get_available_space_in_frames() {
            Ok(frames) => frames as usize,
            Err(err) => {
                loop_res = Err(AudioError::from_wasapi("Ausgabepuffer abfragen", err));
                break;
            }
        };

        if let Err(err) = write_frames(available, &mut cursor, &mut trailing_silence) {
            loop_res = Err(err);
            break;
        }
    }

    let _ = opened.client.stop_stream();
    let _ = opened.client.reset_stream();
    loop_res
}

/// Berechnet die Dauer eines Puffers in Millisekunden.
pub fn buffer_duration_ms(frames: u32, rate: u32) -> f64 {
    if rate == 0 { 0.0 } else { f64::from(frames) * 1_000.0 / f64::from(rate) }
}
