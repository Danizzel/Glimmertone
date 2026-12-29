//! Titel, Interpret und Cover aus der Mediensteuerung von Windows, dazu Pause, vor und zurück.
//!
//! Alles bleibt auf dem PC, ohne Internet und ohne die Schnittstelle eines Musikdienstes. Titel und Cover werden angezeigt und beim nächsten
//! Titel vergessen. Die Befehle sind dieselben wie die der Medientasten auf der Tastatur.

use std::{
    sync::{Arc, Mutex, MutexGuard, PoisonError, mpsc},
    time::Duration,
};

use windows::{
    Graphics::Imaging::{
        BitmapAlphaMode, BitmapDecoder, BitmapInterpolationMode, BitmapPixelFormat, BitmapTransform,
        ColorManagementMode, ExifOrientationMode,
    },
    Media::Control::{
        GlobalSystemMediaTransportControlsSession as Session,
        GlobalSystemMediaTransportControlsSessionManager as Manager,
        GlobalSystemMediaTransportControlsSessionMediaProperties as Properties,
        GlobalSystemMediaTransportControlsSessionPlaybackStatus as PlaybackStatus,
    },
    core::Result,
};

use crate::cover::Image;

const POLL: Duration = Duration::from_millis(500);
/// Nach einem Befehl braucht der Player einen Moment, bis er den neuen Stand meldet.
const AFTER_COMMAND: Duration = Duration::from_millis(120);
/// Längste Seite des Covers in Bildpunkten.
const COVER_SIDE: u32 = 256;
/// Das Cover kommt oft etwas nach dem Titel, bis dahin meldet Windows manchmal noch das alte. Zu diesen Abfragen nach
/// einem Wechsel wird es gelesen.
const COVER_POLLS: [u32; 3] = [1, 5, 12];

#[derive(Clone, Debug, PartialEq)]
pub struct Song {
    pub title: String,
    pub artist: String,
    pub cover: Option<Image>,
}

/// Was der Player gerade zulässt.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Controls {
    pub playing: bool,
    pub previous: bool,
    pub toggle: bool,
    pub next: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Command {
    Previous,
    /// Pause oder weiter.
    Toggle,
    Next,
}

#[derive(Default)]
struct Shared {
    /// Nur der neueste Titel zählt, auch wenn das Fenster lange nicht gezeichnet hat.
    song: Option<Song>,
    controls: Option<Controls>,
}

/// Läuft, solange der Wert lebt.
pub struct Media {
    shared: Arc<Mutex<Shared>>,
    commands: mpsc::Sender<Command>,
}

fn lock(shared: &Mutex<Shared>) -> MutexGuard<'_, Shared> {
    shared.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Media {
    pub fn start() -> Self {
        let shared = Arc::<Mutex<Shared>>::default();
        let (commands, received) = mpsc::channel();
        let target = shared.clone();
        let spawned =
            std::thread::Builder::new().name("Titel".into()).spawn(move || watch(&target, &received));
        if let Err(e) = spawned {
            eprintln!("Titel: {e}");
        }
        Self { shared, commands }
    }

    /// Neuer Titel oder nachgereichtes Cover.
    pub fn poll(&self) -> Option<Song> {
        lock(&self.shared).song.take()
    }

    /// Nichts, solange kein Player angemeldet ist.
    pub fn controls(&self) -> Option<Controls> {
        lock(&self.shared).controls
    }

    pub fn send(&self, command: Command) {
        // Ohne Mediensteuerung gibt es niemanden, der zuhört, und dann auch keine Knöpfe.
        let _ = self.commands.send(command);
    }
}

fn watch(shared: &Mutex<Shared>, commands: &mpsc::Receiver<Command>) {
    // Fehlt die Mediensteuerung, etwa in einer abgespeckten Windows-Ausgabe, bleibt es bei der festen Palette.
    let Ok(manager) = Manager::RequestAsync().and_then(|request| request.join()) else { return };
    let mut known: Option<Song> = None;
    let mut polls = 0;
    loop {
        let session = chosen(&manager);
        lock(shared).controls = session.as_ref().and_then(|session| controls(session).ok());
        if let Some((properties, song)) = session.as_ref().and_then(current_song) {
            let same = known.as_ref().is_some_and(|k| (&k.title, &k.artist) == (&song.title, &song.artist));
            if !same {
                (known, polls) = (Some(song), 0);
            } else if let Some(song) = &mut known {
                polls += 1;
                if COVER_POLLS.contains(&polls) {
                    let cover = cover(&properties).ok();
                    if polls == COVER_POLLS[0] || cover != song.cover {
                        song.cover = cover;
                        lock(shared).song = Some(song.clone());
                    }
                }
            }
        }
        match commands.recv_timeout(POLL) {
            Ok(command) => {
                // Lehnt der Player ab, ändert sich eben nichts.
                let _ = session.map(|session| perform(&session, command));
                std::thread::sleep(AFTER_COMMAND);
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            // `Media` gibt es nicht mehr.
            Err(mpsc::RecvTimeoutError::Disconnected) => return,
        }
    }
}

/// Spotify geht vor, sonst gilt, was Windows für die aktuelle Wiedergabe hält. Wer spielt, geht vor dem, der pausiert.
fn chosen(manager: &Manager) -> Option<Session> {
    let is_playing = |session: &Session| {
        let status = session.GetPlaybackInfo().and_then(|info| info.PlaybackStatus());
        status.is_ok_and(|status| status == PlaybackStatus::Playing)
    };
    let is_spotify = |session: &Session| {
        session.SourceAppUserModelId().is_ok_and(|id| id.to_string_lossy().to_lowercase().contains("spotify"))
    };
    let spotify = manager.GetSessions().ok()?.into_iter().find(is_spotify);
    let candidates = [spotify, manager.GetCurrentSession().ok()];
    let playing = candidates.iter().flatten().find(|session| is_playing(session));
    playing.or_else(|| candidates.iter().flatten().next()).cloned()
}

fn controls(session: &Session) -> Result<Controls> {
    let info = session.GetPlaybackInfo()?;
    let allowed = info.Controls()?;
    let playing = info.PlaybackStatus()? == PlaybackStatus::Playing;
    // Manche Player melden nur Play und Pause einzeln.
    let single = if playing { allowed.IsPauseEnabled() } else { allowed.IsPlayEnabled() };
    Ok(Controls {
        playing,
        previous: allowed.IsPreviousEnabled()?,
        toggle: allowed.IsPlayPauseToggleEnabled()? || single?,
        next: allowed.IsNextEnabled()?,
    })
}

fn perform(session: &Session, command: Command) -> Result<bool> {
    match command {
        Command::Previous => session.TrySkipPreviousAsync()?,
        Command::Next => session.TrySkipNextAsync()?,
        Command::Toggle if controls(session)?.playing => session.TryPauseAsync()?,
        Command::Toggle => session.TryPlayAsync()?,
    }
    .join()
}

/// Titel und Cover stammen aus derselben Auskunft, damit sie zusammenpassen.
fn current_song(session: &Session) -> Option<(Properties, Song)> {
    let properties = session.TryGetMediaPropertiesAsync().and_then(|request| request.join()).ok()?;
    let song = song(&properties).ok().filter(|song| !song.title.is_empty())?;
    Some((properties, song))
}

fn song(properties: &Properties) -> Result<Song> {
    let (title, artist) = (properties.Title()?.to_string_lossy(), properties.Artist()?.to_string_lossy());
    Ok(Song { title, artist, cover: None })
}

fn cover(properties: &Properties) -> Result<Image> {
    let stream = properties.Thumbnail()?.OpenReadAsync()?.join()?;
    let decoder = BitmapDecoder::CreateAsync(&stream)?.join()?;
    let (width, height) = (decoder.OrientedPixelWidth()?.max(1), decoder.OrientedPixelHeight()?.max(1));
    let scale = (f64::from(COVER_SIDE) / f64::from(width.max(height))).min(1.0);
    let size = [width, height].map(|side| ((f64::from(side) * scale).round() as u32).max(1));
    let transform = BitmapTransform::new()?;
    transform.SetScaledWidth(size[0])?;
    transform.SetScaledHeight(size[1])?;
    transform.SetInterpolationMode(BitmapInterpolationMode::Fant)?;
    let data = decoder
        .GetPixelDataTransformedAsync(
            BitmapPixelFormat::Rgba8,
            BitmapAlphaMode::Straight,
            &transform,
            ExifOrientationMode::RespectExifOrientation,
            ColorManagementMode::ColorManageToSRgb,
        )?
        .join()?
        .DetachPixelData()?;
    let mut pixels = data.to_vec();
    // Zu kurze Daten dürfen die Anzeige nicht stören.
    pixels.resize((size[0] * size[1] * 4) as usize, 0);
    Ok(Image { size, pixels })
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use windows::{
        Foundation::TypedEventHandler,
        Media::{
            MediaPlaybackStatus, MediaPlaybackType, SystemMediaTransportControls as Buttons,
            SystemMediaTransportControlsButton as Button,
            SystemMediaTransportControlsButtonPressedEventArgs as Pressed,
        },
        Storage::Streams::{DataWriter, InMemoryRandomAccessStream, RandomAccessStreamReference},
        Win32::{
            System::WinRT::ISystemMediaTransportControlsInterop as Interop,
            UI::WindowsAndMessaging::{
                CreateWindowExW, DestroyWindow, DispatchMessageW, MSG, PM_REMOVE, PeekMessageW,
                WINDOW_EX_STYLE, WS_OVERLAPPED,
            },
        },
        core::{HSTRING, factory, w},
    };

    use super::*;
    use crate::cover;

    fn publish(controls: &Buttons, title: &str, artist: &str, cover: &Image) -> Result<()> {
        let mut file = Vec::new();
        let mut encoder = png::Encoder::new(&mut file, cover.size[0], cover.size[1]);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        encoder.write_header().unwrap().write_image_data(&cover.pixels).unwrap();
        let stream = InMemoryRandomAccessStream::new()?;
        let writer = DataWriter::CreateDataWriter(&stream)?;
        writer.WriteBytes(&file)?;
        writer.StoreAsync()?.join()?;
        writer.DetachStream()?;
        stream.Seek(0)?;
        let updater = controls.DisplayUpdater()?;
        updater.SetType(MediaPlaybackType::Music)?;
        updater.MusicProperties()?.SetTitle(&HSTRING::from(title))?;
        updater.MusicProperties()?.SetArtist(&HSTRING::from(artist))?;
        updater.SetThumbnail(&RandomAccessStreamReference::CreateFromStream(&stream)?)?;
        updater.Update()
    }

    fn serve_window() {
        let mut message = MSG::default();
        // SAFETY: `message` lebt über den Aufruf hinaus, das Fenster gehört diesem Thread.
        while unsafe { PeekMessageW(&mut message, None, 0, 0, PM_REMOVE) }.as_bool() {
            // SAFETY: Die Nachricht kam gerade von Windows.
            unsafe { DispatchMessageW(&message) };
        }
    }

    /// Wartet, bis dieser Titel mit Cover ankommt, und bedient dabei das Testfenster.
    fn wait_for(media: &Media, title: &str) -> (Song, Duration) {
        let started = Instant::now();
        while started.elapsed() < Duration::from_secs(8) {
            serve_window();
            if let Some(song) = media.poll().filter(|song| song.title == title && song.cover.is_some()) {
                return (song, started.elapsed());
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("{title} kam nicht an. Spielt gerade etwas anderes?");
    }

    /// Meldet Windows zwei erfundene Titel, wie es ein Player täte.
    #[test]
    #[ignore = "zeigt kurz einen erfundenen Titel in der Mediensteuerung, nur ohne laufende Wiedergabe"]
    fn song_changes_arrive_with_their_covers() {
        // SAFETY: Ein unsichtbares Fenster der vorhandenen Klasse STATIC ohne eigene Zeiger.
        let window = unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE(0),
                w!("STATIC"),
                w!("Glimmertone-Test"),
                WS_OVERLAPPED,
                0,
                0,
                1,
                1,
                None,
                None,
                None,
                None,
            )
        }
        .unwrap();
        let interop = factory::<Buttons, Interop>().unwrap();
        // SAFETY: Das Fenster lebt bis zum Ende des Tests.
        let controls: Buttons = unsafe { interop.GetForWindow(window) }.unwrap();
        controls.SetIsEnabled(true).unwrap();
        controls.SetIsPlayEnabled(true).unwrap();
        controls.SetIsPauseEnabled(true).unwrap();
        controls.SetIsNextEnabled(true).unwrap();
        controls.SetPlaybackStatus(MediaPlaybackStatus::Playing).unwrap();

        let plain = |side: u32, color: [u8; 4]| Image {
            size: [side, side],
            pixels: color.repeat((side * side) as usize),
        };
        let media = Media::start();
        publish(&controls, "Erster Testtitel", "Testband", &plain(600, [200, 40, 30, 255])).unwrap();
        let (song, waited) = wait_for(&media, "Erster Testtitel");
        println!("Erster Titel nach {:.1} s", waited.as_secs_f32());
        assert_eq!(song.artist, "Testband");
        let image = song.cover.unwrap();
        assert!(image.size[0].max(image.size[1]) <= COVER_SIDE, "{:?}", image.size);
        assert_eq!(image.pixels.len(), (image.size[0] * image.size[1] * 4) as usize);
        assert!(cover::stops(&image).is_some());

        publish(&controls, "Zweiter Testtitel", "Testband", &plain(300, [128, 128, 128, 255])).unwrap();
        let (song, waited) = wait_for(&media, "Zweiter Testtitel");
        println!("Wechsel erkannt nach {:.1} s", waited.as_secs_f32());
        assert!(waited < Duration::from_secs(4));
        // Graues Cover: Der Ring nimmt die feste Palette.
        assert!(cover::stops(&song.cover.unwrap()).is_none());

        // Die Knöpfe der Leiste kommen beim Player an, und nur erlaubte sind frei.
        let (sender, pressed) = mpsc::channel();
        let handler = TypedEventHandler::new(move |_, args: windows::core::Ref<Pressed>| {
            let _ = sender.send(args.ok()?.Button()?);
            Ok(())
        });
        controls.ButtonPressed(&handler).unwrap();
        let wait_until = |what: &str, mut done: Box<dyn FnMut() -> bool + '_>| {
            let started = Instant::now();
            while !done() {
                serve_window();
                assert!(started.elapsed() < Duration::from_secs(3), "{what} blieb aus");
                std::thread::sleep(Duration::from_millis(10));
            }
        };
        let expected = Controls { playing: true, previous: false, toggle: true, next: true };
        wait_until("Stand", Box::new(|| media.controls() == Some(expected)));
        for (command, button) in [(Command::Next, Button::Next), (Command::Toggle, Button::Pause)] {
            media.send(command);
            wait_until("Knopf", Box::new(|| pressed.try_recv() == Ok(button)));
        }
        controls.SetPlaybackStatus(MediaPlaybackStatus::Paused).unwrap();
        wait_until("Pause", Box::new(|| media.controls().is_some_and(|now| !now.playing)));
        media.send(Command::Toggle);
        wait_until("Weiter", Box::new(|| pressed.try_recv() == Ok(Button::Play)));

        controls.SetPlaybackStatus(MediaPlaybackStatus::Closed).unwrap();
        controls.SetIsEnabled(false).unwrap();
        // SAFETY: Das Fenster gehört diesem Thread und wird nicht mehr gebraucht.
        unsafe { DestroyWindow(window) }.unwrap();
    }

    /// Zeigt nur, ob etwas ankommt, nicht was gerade gehört wird.
    #[test]
    #[ignore = "braucht eine laufende Wiedergabe, mit --nocapture"]
    fn the_current_song_arrives() {
        let media = Media::start();
        for _ in 0..40 {
            std::thread::sleep(Duration::from_millis(100));
            if let Some(song) = media.poll() {
                let cover = song.cover.as_ref().map(|cover| cover.size);
                println!("Titel mit {} Zeichen, Cover {cover:?}", song.title.chars().count());
                return;
            }
        }
        println!("Gerade läuft nichts.");
    }
}
