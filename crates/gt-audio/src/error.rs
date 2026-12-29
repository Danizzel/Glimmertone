//! Fehlertypen und HRESULT-Auswertung für `gt-audio`.

use std::fmt;

use wasapi::WasapiError;
use windows::Win32::Foundation::{E_ACCESSDENIED, E_INVALIDARG};
use windows::Win32::Media::Audio::{
    AUDCLNT_E_BUFFER_SIZE_ERROR, AUDCLNT_E_BUFFER_SIZE_NOT_ALIGNED, AUDCLNT_E_DEVICE_IN_USE,
    AUDCLNT_E_DEVICE_INVALIDATED, AUDCLNT_E_ENDPOINT_CREATE_FAILED, AUDCLNT_E_EXCLUSIVE_MODE_NOT_ALLOWED,
    AUDCLNT_E_NOT_INITIALIZED, AUDCLNT_E_SERVICE_NOT_RUNNING, AUDCLNT_E_UNSUPPORTED_FORMAT,
};
use windows::core::HRESULT;

/// `HRESULT_FROM_WIN32(ERROR_NOT_FOUND)` – meldet WASAPI, wenn kein Gerät existiert.
const E_NOTFOUND: HRESULT = HRESULT(0x8007_0490_u32 as i32);

/// Fehler bei Gerätezugriff, Formatwahl oder WASAPI-Wiedergabe.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AudioError {
    /// Windows- oder WASAPI-Fehler mit zugehörigem HRESULT.
    Windows { context: String, hresult: HRESULT, detail: Option<String> },
    /// Angefordertes Gerät wurde nicht gefunden oder ist nicht aktiv.
    DeviceNotFound(String),
    /// Angefordertes Format wird vom Gerät oder von `gt-audio` nicht unterstützt.
    UnsupportedFormat { message: String, hresult: Option<HRESULT> },
    /// Ungültiger Aufrufparameter (z. B. Puffergröße <= 0 oder ungleiche Kanallängen).
    InvalidArgument(String),
}

impl AudioError {
    pub fn hresult(&self) -> Option<HRESULT> {
        match self {
            Self::Windows { hresult, .. } => Some(*hresult),
            Self::UnsupportedFormat { hresult, .. } => *hresult,
            Self::DeviceNotFound(_) | Self::InvalidArgument(_) => None,
        }
    }

    pub(crate) fn from_hresult(context: impl Into<String>, hresult: HRESULT) -> Self {
        let win_err = windows::core::Error::from_hresult(hresult);
        let msg = win_err.message();
        let detail = (!msg.is_empty()).then_some(msg);
        Self::Windows { context: context.into(), hresult, detail }
    }

    pub(crate) fn from_windows(context: impl Into<String>, err: &windows::core::Error) -> Self {
        let msg = err.message();
        let detail = (!msg.is_empty()).then_some(msg);
        Self::Windows { context: context.into(), hresult: err.code(), detail }
    }

    pub(crate) fn from_wasapi(context: impl Into<String>, err: WasapiError) -> Self {
        match err {
            WasapiError::Windows(werr) | WasapiError::RegisterNotifications(werr) => {
                Self::from_windows(context, &werr)
            }
            WasapiError::DeviceNotFound(name) => Self::DeviceNotFound(name),
            WasapiError::UnsupportedFormat => Self::UnsupportedFormat {
                message: format!("{}: Audioformat wird nicht unterstützt", context.into()),
                hresult: Some(AUDCLNT_E_UNSUPPORTED_FORMAT),
            },
            WasapiError::UnsupportedSubformat(guid) => Self::UnsupportedFormat {
                message: format!("{}: Unbekanntes Unterformat {guid:?}", context.into()),
                hresult: Some(AUDCLNT_E_UNSUPPORTED_FORMAT),
            },
            other => Self::InvalidArgument(format!("{}: {other}", context.into())),
        }
    }
}

impl fmt::Display for AudioError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Windows { context, hresult, detail } => {
                let code = hresult.0 as u32;
                if let Some(known) = describe_hresult(*hresult) {
                    write!(f, "{context}: {known} (HRESULT {code:#010x})")
                } else if let Some(text) = detail {
                    write!(f, "{context}: {text} (HRESULT {code:#010x})")
                } else {
                    write!(f, "{context} (HRESULT {code:#010x})")
                }
            }
            Self::DeviceNotFound(name) => write!(f, "Audiogerät nicht gefunden: {name}"),
            Self::UnsupportedFormat { message, hresult: Some(hr) } => {
                write!(f, "{message} (HRESULT {:#010x})", hr.0 as u32)
            }
            Self::UnsupportedFormat { message, hresult: None } => write!(f, "{message}"),
            Self::InvalidArgument(msg) => write!(f, "Ungültige Einstellung: {msg}"),
        }
    }
}

impl std::error::Error for AudioError {}

/// Bekannte WASAPI-/Windows-Fehlercodes in klarem Deutsch.
pub(crate) fn describe_hresult(hr: HRESULT) -> Option<&'static str> {
    match hr {
        AUDCLNT_E_DEVICE_IN_USE => Some("Gerät ist exklusiv von einem anderen Programm belegt"),
        AUDCLNT_E_DEVICE_INVALIDATED => Some("Audiogerät wurde getrennt oder sein Format hat sich geändert"),
        AUDCLNT_E_UNSUPPORTED_FORMAT => Some("Audioformat wird vom Gerät nicht unterstützt"),
        AUDCLNT_E_EXCLUSIVE_MODE_NOT_ALLOWED => Some("Exklusiver Modus ist für dieses Gerät deaktiviert"),
        AUDCLNT_E_BUFFER_SIZE_NOT_ALIGNED => Some("Puffergröße entspricht nicht der Ausrichtung des Geräts"),
        AUDCLNT_E_BUFFER_SIZE_ERROR => Some("Puffergröße liegt außerhalb des zulässigen Bereichs"),
        AUDCLNT_E_ENDPOINT_CREATE_FAILED => Some("Audio-Endpunkt konnte nicht geöffnet werden"),
        AUDCLNT_E_SERVICE_NOT_RUNNING => Some("Windows-Audiodienst läuft nicht"),
        AUDCLNT_E_NOT_INITIALIZED => Some("Audioclient ist nicht initialisiert"),
        E_NOTFOUND => Some("Audiogerät nicht gefunden"),
        E_INVALIDARG => Some("Ungültiger Parameter"),
        E_ACCESSDENIED => Some("Zugriff auf das Audiogerät verweigert"),
        _ => None,
    }
}

pub(crate) fn wasapi_hresult(err: &WasapiError) -> Option<HRESULT> {
    match err {
        WasapiError::Windows(werr) | WasapiError::RegisterNotifications(werr) => Some(werr.code()),
        _ => None,
    }
}

pub(crate) fn is_device_in_use(err: &WasapiError) -> bool {
    wasapi_hresult(err) == Some(AUDCLNT_E_DEVICE_IN_USE)
}

pub(crate) fn is_device_invalidated(err: &WasapiError) -> bool {
    wasapi_hresult(err) == Some(AUDCLNT_E_DEVICE_INVALIDATED)
}

pub(crate) fn is_buffer_not_aligned(err: &WasapiError) -> bool {
    wasapi_hresult(err) == Some(AUDCLNT_E_BUFFER_SIZE_NOT_ALIGNED)
}

pub(crate) fn is_not_found(err: &WasapiError) -> bool {
    matches!(err, WasapiError::DeviceNotFound(_)) || wasapi_hresult(err) == Some(E_NOTFOUND)
}

pub(crate) fn is_invalid_arg(err: &WasapiError) -> bool {
    wasapi_hresult(err) == Some(E_INVALIDARG)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn error_display_contains_german_text_and_hresult() {
        let cases = [
            (AUDCLNT_E_DEVICE_IN_USE, "exklusiv", "0x8889000a"),
            (AUDCLNT_E_DEVICE_INVALIDATED, "Format", "0x88890004"),
            (AUDCLNT_E_UNSUPPORTED_FORMAT, "Audioformat", "0x88890008"),
            (AUDCLNT_E_BUFFER_SIZE_NOT_ALIGNED, "Ausrichtung", "0x88890019"),
            (E_NOTFOUND, "nicht gefunden", "0x80070490"),
        ];
        for (hr, word, hex) in cases {
            let err = AudioError::from_hresult("Testkontext", hr);
            let text = err.to_string();
            assert!(text.contains(word), "{text}");
            assert!(text.contains(hex), "{text}");
            assert_eq!(err.hresult(), Some(hr));
        }
    }
}
