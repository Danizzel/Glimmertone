//! WASAPI: Loopback als Tonquelle und Ausgabe für den Testplayer. Nichts wird gespeichert.

mod capture;
mod com;
mod device;
mod error;
mod format;
mod player;

pub use capture::{Capture, CaptureState, Packet};
pub use com::now_100ns;
pub use device::{
    DeviceChoice, DeviceInfo, SupportedFormat, device_mix_format, find_output_device, output_devices,
    supported_exclusive_formats,
};
pub use error::AudioError;
pub use format::{
    HNS_PER_MS, HNS_PER_SEC, ParsedFormat, SampleFormat, StreamFormat, align_buffer_period_hns,
    decode_to_stereo, encode_from_stereo, frames_to_hns, ms_to_hns, parse_wave_format,
    parse_wave_format_bytes,
};
pub use player::{PlayConfig, PlayMode, Playback, PlaybackInfo, buffer_duration_ms, play};
