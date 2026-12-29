//! COM-Initialisierung, Win32-Ereignisse und QPC-Zeitstempel.

use windows::Win32::Foundation::{CloseHandle, HANDLE, RPC_E_CHANGED_MODE, S_FALSE, S_OK, WAIT_OBJECT_0};
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx, CoUninitialize};
use windows::Win32::System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency};
use windows::Win32::System::Threading::{
    CreateEventW, SetEvent, WaitForMultipleObjects, WaitForSingleObject,
};
use windows::core::PCWSTR;

use crate::error::AudioError;

/// Hält COM auf dem aktuellen Thread initialisiert und räumt im `Drop` sauber auf.
///
/// Ist der Thread bereits als STA initialisiert (`RPC_E_CHANGED_MODE`), darf `CoUninitialize`
/// beim Freigeben nicht aufgerufen werden.
pub(crate) struct ComGuard {
    should_uninit: bool,
}

impl ComGuard {
    pub(crate) fn new() -> Result<Self, AudioError> {
        // SAFETY: `CoInitializeEx` ohne reservierten Zeiger initialisiert COM für diesen Thread.
        let hr = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        if hr == S_OK || hr == S_FALSE {
            Ok(Self { should_uninit: true })
        } else if hr == RPC_E_CHANGED_MODE {
            Ok(Self { should_uninit: false })
        } else {
            Err(AudioError::from_hresult("COM-Initialisierung fehlgeschlagen", hr))
        }
    }
}

impl Drop for ComGuard {
    fn drop(&mut self) {
        if self.should_uninit {
            // SAFETY: Balanciert genau das erfolgreiche `CoInitializeEx` desselben Threads.
            // Alle im selben Scope danach angelegten COM-Objekte sind bereits freigegeben.
            unsafe { CoUninitialize() };
        }
    }
}

/// Besitzt ein Win32-Auto-Reset-Event zum sofortigen Wecken eines Audio-Threads.
#[derive(Debug)]
pub(crate) struct EventHandle {
    handle: HANDLE,
}

// SAFETY: Win32-Event-Handles sind Kernelobjekte und dürfen threadübergreifend signalisiert werden.
unsafe impl Send for EventHandle {}
// SAFETY: `SetEvent` und `WaitFor*` auf demselben Win32-Event sind threadsicher.
unsafe impl Sync for EventHandle {}

impl EventHandle {
    pub(crate) fn new() -> Result<Self, AudioError> {
        // SAFETY: Unbenanntes Auto-Reset-Event ohne spezielle Sicherheitsattribute.
        let handle = unsafe { CreateEventW(None, false, false, PCWSTR::null()) }
            .map_err(|err| AudioError::from_windows("Ereignis-Handle erstellen", &err))?;
        Ok(Self { handle })
    }

    pub(crate) fn set(&self) {
        // SAFETY: `self.handle` ist bis zum Drop ein gültiges Event-Handle.
        let _ = unsafe { SetEvent(self.handle) };
    }

    /// Wartet bis zu `timeout_ms` Millisekunden. Gibt `true` zurück, wenn das Ereignis eintrat.
    pub(crate) fn wait(&self, timeout_ms: u32) -> bool {
        // SAFETY: `self.handle` ist ein gültiges Event-Handle.
        let res = unsafe { WaitForSingleObject(self.handle, timeout_ms) };
        res == WAIT_OBJECT_0
    }

    pub(crate) fn raw(&self) -> HANDLE {
        self.handle
    }
}

impl Drop for EventHandle {
    fn drop(&mut self) {
        // SAFETY: `self.handle` gehört exklusiv zu `self` und wird genau einmal geschlossen.
        let _ = unsafe { CloseHandle(self.handle) };
    }
}

/// Ergebnis eines Wartens auf Steuer- und Audio-Ereignis.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum WaitOutcome {
    Wake,
    Audio,
    Timeout,
}

/// Wartet entweder auf das Steuerereignis `wake`, das optionale Audio-Ereignis `audio` oder Timeout.
pub(crate) fn wait_wake_or_audio(
    wake: &EventHandle,
    audio: Option<&wasapi::Handle>,
    timeout_ms: u32,
) -> WaitOutcome {
    let Some(audio) = audio else {
        return if wake.wait(timeout_ms) { WaitOutcome::Wake } else { WaitOutcome::Timeout };
    };
    let handles = [wake.raw(), audio.as_handle()];
    // SAFETY: Beide Handles sind gültig und bleiben für die Dauer des Aufrufs offen.
    let res = unsafe { WaitForMultipleObjects(&handles, false, timeout_ms) };
    if res == WAIT_OBJECT_0 {
        WaitOutcome::Wake
    } else if res.0 == WAIT_OBJECT_0.0 + 1 {
        WaitOutcome::Audio
    } else {
        WaitOutcome::Timeout
    }
}

/// Aktuelle QPC-Zeit in 100-ns-Schritten (gleiche Skala wie WASAPI-Zeitstempel).
pub fn now_100ns() -> i64 {
    let mut counter = 0i64;
    let mut freq = 0i64;
    // SAFETY: Beide Zeiger zeigen auf gültige lokale Variablen; ab Windows XP schlagen sie nicht fehl.
    unsafe {
        let _ = QueryPerformanceCounter(&mut counter);
        let _ = QueryPerformanceFrequency(&mut freq);
    }
    if freq <= 0 {
        return 0;
    }
    ((i128::from(counter) * 10_000_000) / i128::from(freq)) as i64
}
