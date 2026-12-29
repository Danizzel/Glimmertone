//! WASAPI-Shared-Loopback-Aufnahme in einem eigenen Thread.
//!
//! Nichts wird gespeichert; alle Samples laufen nur durch den übergebenen Callback.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use wasapi::{
    AudioClient, Device, DeviceEnumerator, DeviceEventCallbacks, DeviceState, Direction, DisconnectReason,
    EventCallbacks, Role, StreamMode, WasapiError,
};
use windows::Win32::Media::Audio::PKEY_AudioEngine_DeviceFormat;

use crate::com::{ComGuard, EventHandle, now_100ns, wait_wake_or_audio};
use crate::device::{DeviceChoice, DeviceInfo, resolve_render_device};
use crate::error::{AudioError, is_device_in_use, is_device_invalidated, is_invalid_arg, is_not_found};
use crate::format::{ParsedFormat, StreamFormat, decode_to_stereo, parse_wave_format};

/// Nach so viel Stille ohne WASAPI-Pakete werden stille Pakete im Echtzeittakt erzeugt.
const SILENCE_START_DELAY: Duration = Duration::from_millis(50);
/// Länge eines erzeugten Stille-Pakets in Millisekunden.
const SILENCE_CHUNK_MS: u64 = 10;
/// Wartezeit zwischen Wiederholungsversuchen ohne Gerätemeldung (höchstens ~1/s).
const RETRY_INTERVAL_MS: u32 = 1_000;
/// Kurze Pause nach `ExclusiveModeOverride`, damit Windows den Handshake abschließen kann.
const EXCLUSIVE_SETTLE_MS: u32 = 40;
/// Maximale Wartezeit im laufenden Strom (hält Latenz niedrig und erkennt Stille/Invalidierung).
const ACTIVE_WAIT_MS: u32 = 10;
/// Kurzes Abfrageintervall, falls ein Treiber keinen ereignisgesteuerten Loopback zulässt.
const POLL_WAIT_MS: u32 = 5;

/// Ein Paket dekodierter Stereo-Samples aus dem Loopback-Strom.
pub struct Packet<'a> {
    /// Auf zwei Kanäle gebracht (Mono gedoppelt, Mehrkanal auf L/R gekürzt).
    pub samples: &'a [[f32; 2]],
    /// QPC-Zeitpunkt des ersten Samples in 100-ns-Schritten.
    pub time_100ns: i64,
    /// Tatsächliches Mischformat des abgegriffenen Geräts.
    pub format: StreamFormat,
    /// `true`, wenn davor Ton fehlt oder Gerät/Format gewechselt haben.
    pub discontinuity: bool,
}

/// Zustand des Loopback-Threads.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CaptureState {
    Starting,
    Running { device: DeviceInfo, format: StreamFormat },
    ExclusiveInUse { device: DeviceInfo },
    NoDevice,
    Error(String),
}

struct CaptureShared {
    state: Mutex<CaptureState>,
    choice: Mutex<DeviceChoice>,
    choice_is_default: AtomicBool,
    choice_changed: AtomicBool,
    active_device_id: Mutex<Option<String>>,
    device_changed: AtomicBool,
    stop: AtomicBool,
    wake: Option<EventHandle>,
}

impl CaptureShared {
    fn wake(&self) {
        if let Some(handle) = &self.wake {
            handle.set();
        }
    }

    fn set_state(&self, next: CaptureState) {
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        *guard = next;
    }

    fn set_active_device_id(&self, id: Option<String>) {
        let mut guard = self.active_device_id.lock().unwrap_or_else(|e| e.into_inner());
        *guard = id;
    }

    fn active_device_id(&self) -> Option<String> {
        self.active_device_id.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    fn current_choice(&self) -> DeviceChoice {
        self.choice.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }
}

/// Laufende Loopback-Aufnahme. Der Hintergrundthread wird im `Drop` sauber beendet.
pub struct Capture {
    shared: Arc<CaptureShared>,
    thread: Option<JoinHandle<()>>,
}

impl Capture {
    /// Startet den Loopback-Thread auf dem gewählten Ausgabegerät.
    pub fn start(choice: DeviceChoice, sink: impl FnMut(Packet<'_>) + Send + 'static) -> Self {
        let is_default = matches!(choice, DeviceChoice::Default);
        let (wake, init_error) = match EventHandle::new() {
            Ok(handle) => (Some(handle), None),
            Err(err) => (None, Some(err.to_string())),
        };
        let initial_state = match init_error {
            Some(msg) => CaptureState::Error(msg),
            None => CaptureState::Starting,
        };
        let shared = Arc::new(CaptureShared {
            state: Mutex::new(initial_state),
            choice: Mutex::new(choice),
            choice_is_default: AtomicBool::new(is_default),
            choice_changed: AtomicBool::new(false),
            active_device_id: Mutex::new(None),
            device_changed: AtomicBool::new(false),
            stop: AtomicBool::new(wake.is_none()),
            wake,
        });

        if shared.wake.is_none() {
            return Self { shared, thread: None };
        }

        let thread_shared = Arc::clone(&shared);
        let builder = thread::Builder::new().name("gt-audio-capture".to_owned());
        match builder.spawn(move || capture_thread_main(thread_shared, sink)) {
            Ok(handle) => Self { shared, thread: Some(handle) },
            Err(err) => {
                shared.set_state(CaptureState::Error(format!(
                    "Loopback-Thread konnte nicht gestartet werden: {err}"
                )));
                Self { shared, thread: None }
            }
        }
    }

    /// Liefert den aktuellen Zustand der Loopback-Aufnahme.
    pub fn state(&self) -> CaptureState {
        self.shared.state.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    /// Wechselt das Zielgerät im laufenden Betrieb.
    pub fn select(&self, choice: DeviceChoice) {
        let is_default = matches!(choice, DeviceChoice::Default);
        {
            let mut guard = self.shared.choice.lock().unwrap_or_else(|e| e.into_inner());
            *guard = choice;
        }
        self.shared.choice_is_default.store(is_default, Ordering::Release);
        self.shared.choice_changed.store(true, Ordering::Release);
        self.shared.wake();
    }
}

impl Drop for Capture {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::Release);
        self.shared.wake();
        if let Some(handle) = self.thread.take() {
            let _ = handle.join();
        }
    }
}

/// Gründe, warum eine laufende Loopback-Sitzung beendet wurde.
enum StreamExit {
    Stop,
    ImmediateReconnect,
    ExclusiveOverride,
    Invalidated,
    Error(String),
}

struct SilencePacer {
    rate: u32,
    chunk_frames: usize,
    origin_time: Instant,
    origin_qpc_100ns: i64,
    emitted_frames: u64,
}

impl SilencePacer {
    fn start(rate: u32, chunk_frames: usize, now: Instant) -> Self {
        let chunk_dur = Duration::from_secs_f64(chunk_frames as f64 / f64::from(rate));
        // Ursprung eine Paketlänge zurücksetzen, damit sofort das erste Stille-Paket fällig ist.
        let origin_time = now.checked_sub(chunk_dur).unwrap_or(now);
        Self { rate, chunk_frames, origin_time, origin_qpc_100ns: now_100ns(), emitted_frames: 0 }
    }

    fn due_chunks(&mut self, now: Instant) -> (usize, bool) {
        let elapsed = now.duration_since(self.origin_time);
        // Nach Ruhezustand oder langem Systemstopp nicht nachholen, sondern neu ansetzen.
        if elapsed > Duration::from_secs(2) {
            let chunk_dur = Duration::from_secs_f64(self.chunk_frames as f64 / f64::from(self.rate));
            self.origin_time = now.checked_sub(chunk_dur).unwrap_or(now);
            self.origin_qpc_100ns = now_100ns();
            self.emitted_frames = 0;
            return (1, true);
        }
        let target_frames = (elapsed.as_secs_f64() * f64::from(self.rate)).floor() as u64;
        let behind = target_frames.saturating_sub(self.emitted_frames);
        let chunks = (behind / self.chunk_frames as u64).min(5) as usize;
        (chunks, false)
    }

    fn next_timestamp_100ns(&mut self) -> i64 {
        let offset = ((i128::from(self.emitted_frames) * 10_000_000) / i128::from(self.rate)) as i64;
        self.emitted_frames += self.chunk_frames as u64;
        self.origin_qpc_100ns.saturating_add(offset)
    }

    fn wait_ms_until_next(&self, now: Instant) -> u32 {
        let next_frames = self.emitted_frames + self.chunk_frames as u64;
        let due_offset = Duration::from_secs_f64(next_frames as f64 / f64::from(self.rate));
        let due_at = self.origin_time + due_offset;
        match due_at.checked_duration_since(now) {
            Some(rem) => (rem.as_millis() as u32).clamp(1, ACTIVE_WAIT_MS),
            None => 1,
        }
    }
}

fn capture_thread_main(shared: Arc<CaptureShared>, mut sink: impl FnMut(Packet<'_>)) {
    // `_com` bleibt bis ganz zum Ende dieses Threads am Leben, damit alle COM-Objekte vorher droppen.
    let _com = match ComGuard::new() {
        Ok(guard) => guard,
        Err(err) => {
            shared.set_state(CaptureState::Error(err.to_string()));
            return;
        }
    };

    let enumerator = match DeviceEnumerator::new() {
        Ok(en) => en,
        Err(err) => {
            let msg = AudioError::from_wasapi("Geräte-Enumerator öffnen", err).to_string();
            shared.set_state(CaptureState::Error(msg));
            return;
        }
    };

    // Benachrichtigungen laufen bis zum Thread-Ende. Scheitert die Registrierung, läuft
    // trotzdem das regelmäßige Wiederverbinden ohne Absturz weiter.
    let _device_notify = register_device_notifications(&enumerator, &shared);

    let mut consecutive_fast_failures: u32 = 0;

    while !shared.stop.load(Ordering::Acquire) {
        shared.choice_changed.store(false, Ordering::Release);
        shared.device_changed.store(false, Ordering::Release);
        let choice = shared.current_choice();

        let (device, dev_info) = match resolve_render_device(&enumerator, &choice) {
            Ok(pair) => pair,
            Err(AudioError::DeviceNotFound(_)) => {
                shared.set_active_device_id(None);
                shared.set_state(CaptureState::NoDevice);
                wait_for_retry(&shared, RETRY_INTERVAL_MS);
                continue;
            }
            Err(err) => {
                shared.set_active_device_id(None);
                shared.set_state(CaptureState::Error(err.to_string()));
                wait_for_retry(&shared, RETRY_INTERVAL_MS);
                continue;
            }
        };

        shared.set_active_device_id(Some(dev_info.id.clone()));

        let open_res = open_loopback_stream(&device, &shared);
        let opened = match open_res {
            Ok(stream) => stream,
            Err(OpenError::ExclusiveInUse) => {
                shared.set_active_device_id(None);
                shared.set_state(CaptureState::ExclusiveInUse { device: dev_info });
                wait_for_retry(&shared, RETRY_INTERVAL_MS);
                continue;
            }
            Err(OpenError::NoDevice) => {
                shared.set_active_device_id(None);
                shared.set_state(CaptureState::NoDevice);
                wait_for_retry(&shared, RETRY_INTERVAL_MS);
                continue;
            }
            Err(OpenError::Invalidated) => {
                consecutive_fast_failures = consecutive_fast_failures.saturating_add(1);
                if consecutive_fast_failures >= 2 {
                    shared.set_active_device_id(None);
                    wait_for_retry(&shared, RETRY_INTERVAL_MS);
                }
                continue;
            }
            Err(OpenError::Fatal(msg)) => {
                shared.set_active_device_id(None);
                shared.set_state(CaptureState::Error(msg));
                wait_for_retry(&shared, RETRY_INTERVAL_MS);
                continue;
            }
        };

        let started_at = Instant::now();
        shared.set_state(CaptureState::Running {
            device: dev_info.clone(),
            format: opened.parsed.stream_format(),
        });

        let exit = run_stream(opened, &shared, &mut sink);
        if started_at.elapsed() >= Duration::from_millis(300) {
            consecutive_fast_failures = 0;
        }

        match exit {
            StreamExit::Stop => break,
            StreamExit::ImmediateReconnect => {
                consecutive_fast_failures = 0;
            }
            StreamExit::ExclusiveOverride => {
                // Sofort `ExclusiveInUse` melden und Windows kurz Zeit für den Übergang lassen.
                shared.set_active_device_id(None);
                shared.set_state(CaptureState::ExclusiveInUse { device: dev_info });
                wait_for_retry(&shared, EXCLUSIVE_SETTLE_MS);
            }
            StreamExit::Invalidated => {
                consecutive_fast_failures = consecutive_fast_failures.saturating_add(1);
                if consecutive_fast_failures >= 2 {
                    wait_for_retry(&shared, RETRY_INTERVAL_MS);
                }
            }
            StreamExit::Error(msg) => {
                shared.set_active_device_id(None);
                shared.set_state(CaptureState::Error(msg));
                wait_for_retry(&shared, RETRY_INTERVAL_MS);
            }
        }
    }
}

fn wait_for_retry(shared: &CaptureShared, timeout_ms: u32) {
    if shared.stop.load(Ordering::Acquire)
        || shared.choice_changed.load(Ordering::Acquire)
        || shared.device_changed.load(Ordering::Acquire)
    {
        return;
    }
    if let Some(wake) = &shared.wake {
        let _ = wake.wait(timeout_ms);
    }
}

fn register_device_notifications(
    enumerator: &DeviceEnumerator,
    shared: &Arc<CaptureShared>,
) -> Option<wasapi::DeviceEventRegistration> {
    let mut callbacks = DeviceEventCallbacks::new();

    let s = Arc::clone(shared);
    callbacks.set_default_device_callback(move |direction, role, _new_id| {
        if direction == Direction::Render
            && role == Role::Console
            && s.choice_is_default.load(Ordering::Acquire)
        {
            s.device_changed.store(true, Ordering::Release);
            s.wake();
        }
    });

    let s = Arc::clone(shared);
    callbacks.set_device_state_callback(move |id, state| {
        let active = s.active_device_id();
        let relevant = match active.as_deref() {
            Some(current) => current == id,
            None => state == DeviceState::Active,
        };
        if relevant {
            s.device_changed.store(true, Ordering::Release);
            s.wake();
        }
    });

    let s = Arc::clone(shared);
    callbacks.set_device_removed_callback(move |id| {
        if s.active_device_id().as_deref() == Some(id.as_str()) {
            s.device_changed.store(true, Ordering::Release);
            s.wake();
        }
    });

    let s = Arc::clone(shared);
    callbacks.set_device_added_callback(move |_id| {
        if s.active_device_id().is_none() {
            s.device_changed.store(true, Ordering::Release);
            s.wake();
        }
    });

    let s = Arc::clone(shared);
    callbacks.set_property_value_callback(move |id, key| {
        if key == PKEY_AudioEngine_DeviceFormat && s.active_device_id().as_deref() == Some(id.as_str()) {
            s.device_changed.store(true, Ordering::Release);
            s.wake();
        }
    });

    enumerator.register_notification_callback(callbacks).ok()
}

enum OpenError {
    ExclusiveInUse,
    NoDevice,
    Invalidated,
    Fatal(String),
}

fn classify_wasapi_open_error(context: &str, err: WasapiError) -> OpenError {
    if is_device_in_use(&err) {
        OpenError::ExclusiveInUse
    } else if is_not_found(&err) {
        OpenError::NoDevice
    } else if is_device_invalidated(&err) {
        OpenError::Invalidated
    } else {
        OpenError::Fatal(AudioError::from_wasapi(context, err).to_string())
    }
}

struct OpenedStream {
    client: AudioClient,
    capture_client: wasapi::AudioCaptureClient,
    audio_event: Option<wasapi::Handle>,
    _session_reg: Option<wasapi::EventRegistration>,
    session_disconnected: Arc<AtomicBool>,
    session_exclusive: Arc<AtomicBool>,
    parsed: ParsedFormat,
    raw_buf: Vec<u8>,
    stereo_buf: Vec<[f32; 2]>,
    silence_buf: Vec<[f32; 2]>,
}

fn open_loopback_stream(device: &Device, shared: &Arc<CaptureShared>) -> Result<OpenedStream, OpenError> {
    let mut client =
        device.get_iaudioclient().map_err(|e| classify_wasapi_open_error("Audioclient aktivieren", e))?;
    let wave_fmt = client.get_mixformat().map_err(|e| classify_wasapi_open_error("Mischformat lesen", e))?;
    let parsed = parse_wave_format(&wave_fmt).map_err(|e| OpenError::Fatal(e.to_string()))?;

    let (def_period, min_period) = client.get_device_period().unwrap_or((100_000, 100_000));
    // 20 ms Puffer vermeidet Überläufe; Pakete treffen dennoch im Engine-Takt (~10 ms) ein.
    let buffer_duration_hns = (def_period.saturating_mul(2)).max(min_period).max(200_000);

    let event_mode = StreamMode::EventsShared { autoconvert: false, buffer_duration_hns };
    let mut event_driven = true;
    if let Err(err) = client.initialize_client(&wave_fmt, Direction::Capture, event_mode, None) {
        if is_invalid_arg(&err) {
            // Einzelne Treiber lehnen EVENTCALLBACK im Loopback ab: auf kurzes Polling ausweichen.
            client = device
                .get_iaudioclient()
                .map_err(|e| classify_wasapi_open_error("Audioclient neu aktivieren", e))?;
            let poll_mode = StreamMode::PollingShared { autoconvert: false, buffer_duration_hns };
            client
                .initialize_client(&wave_fmt, Direction::Capture, poll_mode, None)
                .map_err(|e| classify_wasapi_open_error("Loopback initialisieren", e))?;
            event_driven = false;
        } else {
            return Err(classify_wasapi_open_error("Loopback initialisieren", err));
        }
    }

    let audio_event = if event_driven {
        Some(
            client
                .set_get_eventhandle()
                .map_err(|e| classify_wasapi_open_error("Audio-Ereignis anlegen", e))?,
        )
    } else {
        None
    };

    let session_disconnected = Arc::new(AtomicBool::new(false));
    let session_exclusive = Arc::new(AtomicBool::new(false));
    let session_reg = register_session_disconnect(
        &client,
        Arc::clone(&session_disconnected),
        Arc::clone(&session_exclusive),
        Arc::clone(shared),
    );

    let buffer_frames = client.get_buffer_size().unwrap_or(parsed.rate / 10) as usize;
    let capture_client = client
        .get_audiocaptureclient()
        .map_err(|e| classify_wasapi_open_error("Capture-Client öffnen", e))?;

    // Puffer einmalig vorab anlegen, damit im Audio-Loop keine Speicheranforderungen anfallen.
    let cap_frames = buffer_frames.max((parsed.rate as usize) / 10).max(1024);
    let raw_buf = vec![0u8; cap_frames * parsed.block_align];
    let stereo_buf = vec![[0.0_f32; 2]; cap_frames];
    let silence_frames = ((u64::from(parsed.rate) * SILENCE_CHUNK_MS) / 1_000).max(1) as usize;
    let silence_buf = vec![[0.0_f32; 2]; silence_frames];

    client.start_stream().map_err(|e| classify_wasapi_open_error("Loopback starten", e))?;

    Ok(OpenedStream {
        client,
        capture_client,
        audio_event,
        _session_reg: session_reg,
        session_disconnected,
        session_exclusive,
        parsed,
        raw_buf,
        stereo_buf,
        silence_buf,
    })
}

fn register_session_disconnect(
    client: &AudioClient,
    disconnected: Arc<AtomicBool>,
    exclusive: Arc<AtomicBool>,
    shared: Arc<CaptureShared>,
) -> Option<wasapi::EventRegistration> {
    let control = client.get_audiosessioncontrol().ok()?;
    let mut callbacks = EventCallbacks::new();
    callbacks.set_disconnected_callback(move |reason| {
        if reason == DisconnectReason::ExclusiveModeOverride {
            exclusive.store(true, Ordering::Release);
        }
        disconnected.store(true, Ordering::Release);
        shared.wake();
    });
    control.register_session_notification(callbacks).ok()
}

fn run_stream(
    mut stream: OpenedStream,
    shared: &CaptureShared,
    sink: &mut impl FnMut(Packet<'_>),
) -> StreamExit {
    let format = stream.parsed.stream_format();
    let mut pending_discontinuity = true;
    let mut last_real_packet = Instant::now();
    let mut silence_pacer: Option<SilencePacer> = None;

    let exit = loop {
        if shared.stop.load(Ordering::Acquire) {
            break StreamExit::Stop;
        }
        if shared.choice_changed.load(Ordering::Acquire) || shared.device_changed.load(Ordering::Acquire) {
            break StreamExit::ImmediateReconnect;
        }
        if stream.session_disconnected.load(Ordering::Acquire) {
            if stream.session_exclusive.load(Ordering::Acquire) {
                break StreamExit::ExclusiveOverride;
            }
            break StreamExit::Invalidated;
        }

        // Alle anliegenden WASAPI-Pakete abholen.
        let mut received_real = false;
        let drain_err: Option<StreamExit> = loop {
            let next_frames = match stream.capture_client.get_next_packet_size() {
                Ok(Some(n)) => n as usize,
                Ok(None) => 0,
                Err(err) => break Some(classify_stream_error("Paketgröße abfragen", err)),
            };
            if next_frames == 0 {
                break None;
            }

            if next_frames > stream.stereo_buf.len() {
                stream.stereo_buf.resize(next_frames, [0.0, 0.0]);
                stream.raw_buf.resize(next_frames * stream.parsed.block_align, 0);
            }

            let (frames, info) = match stream.capture_client.read_from_device(&mut stream.raw_buf) {
                Ok(pair) => pair,
                Err(err) => break Some(classify_stream_error("Loopback-Paket lesen", err)),
            };
            let frames = frames as usize;
            if frames == 0 {
                break None;
            }

            received_real = true;
            last_real_packet = Instant::now();
            silence_pacer = None;

            if info.flags.silent {
                stream.stereo_buf[..frames].fill([0.0, 0.0]);
            } else {
                let raw_bytes = frames * stream.parsed.block_align;
                decode_to_stereo(
                    stream.parsed,
                    &stream.raw_buf[..raw_bytes],
                    &mut stream.stereo_buf[..frames],
                );
            }

            let time_100ns = if info.timestamp != 0 && !info.flags.timestamp_error {
                info.timestamp as i64
            } else {
                now_100ns()
            };
            let discontinuity = pending_discontinuity || info.flags.data_discontinuity;
            pending_discontinuity = false;

            sink(Packet { samples: &stream.stereo_buf[..frames], time_100ns, format, discontinuity });
        };

        if let Some(reason) = drain_err {
            break reason;
        }

        let now = Instant::now();
        if !received_real {
            if silence_pacer.is_none() && now.duration_since(last_real_packet) >= SILENCE_START_DELAY {
                silence_pacer = Some(SilencePacer::start(stream.parsed.rate, stream.silence_buf.len(), now));
            }
            if let Some(pacer) = silence_pacer.as_mut() {
                let (chunks, reset_gap) = pacer.due_chunks(now);
                if reset_gap {
                    pending_discontinuity = true;
                }
                for _ in 0..chunks {
                    let time_100ns = pacer.next_timestamp_100ns();
                    let discontinuity = pending_discontinuity;
                    pending_discontinuity = false;
                    sink(Packet { samples: &stream.silence_buf, time_100ns, format, discontinuity });
                }
            }
        }

        let wait_ms = if let Some(pacer) = &silence_pacer {
            pacer.wait_ms_until_next(Instant::now())
        } else if stream.audio_event.is_some() {
            let until_silence =
                SILENCE_START_DELAY.saturating_sub(Instant::now().duration_since(last_real_packet));
            (until_silence.as_millis() as u32).clamp(1, ACTIVE_WAIT_MS)
        } else {
            POLL_WAIT_MS
        };

        if let Some(wake) = &shared.wake {
            let _ = wait_wake_or_audio(wake, stream.audio_event.as_ref(), wait_ms);
        }
    };

    let _ = stream.client.stop_stream();
    exit
}

fn classify_stream_error(context: &str, err: WasapiError) -> StreamExit {
    if is_device_invalidated(&err) || is_not_found(&err) {
        StreamExit::Invalidated
    } else if is_device_in_use(&err) {
        StreamExit::ExclusiveOverride
    } else {
        StreamExit::Error(AudioError::from_wasapi(context, err).to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn silence_pacer_tracks_realtime_even_with_coarse_timer_ticks() {
        let rate = 48_000_u32;
        let chunk = 480_usize; // 10 ms
        let t0 = Instant::now();
        let mut pacer = SilencePacer::start(rate, chunk, t0);

        let mut total_frames = 0_usize;
        let mut last_ts = None;
        // Ungleichmäßige 15,6-ms-Windows-Timer-Schritte über genau 1,0 s simulieren.
        let mut elapsed_us = 0_u64;
        while elapsed_us < 1_000_000 {
            let now = t0 + Duration::from_micros(elapsed_us);
            let (chunks, reset) = pacer.due_chunks(now);
            assert!(!reset);
            for _ in 0..chunks {
                let ts = pacer.next_timestamp_100ns();
                if let Some(prev) = last_ts {
                    assert_eq!(ts - prev, 100_000);
                }
                last_ts = Some(ts);
                total_frames += chunk;
            }
            elapsed_us += 15_625;
        }

        // Nach 1 s liegen wir höchstens ein Paket neben 48 000 Frames.
        let diff = (total_frames as isize - rate as isize).abs();
        assert!(diff <= chunk as isize, "total_frames={total_frames}, diff={diff}");

        // Sprung > 2 s (z. B. Ruhezustand) setzt sauber zurück und meldet Lücke.
        let (chunks, reset) = pacer.due_chunks(t0 + Duration::from_secs(10));
        assert!(reset);
        assert_eq!(chunks, 1);
    }
}
