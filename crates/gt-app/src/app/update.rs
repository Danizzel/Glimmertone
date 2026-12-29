//! Sucht auf GitHub nach einer neuen Version und startet deren Installer.
//!
//! Nur hier geht das Programm ins Internet, und nur, wenn jemand den Knopf in den Einstellungen drückt. Verschickt wird dabei nichts außer der
//! Anfrage und der eigenen Versionsnummer. Verbindung und Prüfsumme übernimmt Windows.

use std::{
    path::{Path, PathBuf},
    process::Command,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::{Duration, Instant},
};

use windows::{
    Data::Json::JsonObject,
    Foundation::Uri,
    Security::Cryptography::{
        Core::{HashAlgorithmNames, HashAlgorithmProvider},
        CryptographicBuffer,
    },
    Storage::Streams::{Buffer, DataReader, InputStreamOptions},
    Web::Http::{
        Filters::{
            HttpBaseProtocolFilter, HttpCacheReadBehavior, HttpCacheWriteBehavior, HttpCookieUsageBehavior,
        },
        HttpClient, HttpCompletionOption, HttpMethod, HttpRequestMessage, HttpStatusCode,
    },
    core::{HSTRING, RuntimeType, h},
};
use windows_future::{AsyncStatus, IAsyncOperationWithProgress};

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
/// So heißt der Installer in jeder Version.
const INSTALLER: &str = "Glimmertone-Setup.exe";
/// Größer ist er nie. Mehr wird gar nicht erst geladen.
const LARGEST: u64 = 200 << 20;
/// Kommt so lange nichts an, gilt die Verbindung als tot.
const PATIENCE: Duration = Duration::from_secs(30);
const CHUNK: u32 = 256 << 10;

#[derive(Clone, Debug, Default, PartialEq)]
pub enum State {
    #[default]
    Unasked,
    Searching,
    /// Es gibt nichts Neueres.
    Newest,
    Found(Release),
    /// Wie viel geladen ist, von 0 bis 1.
    Loading(f32),
    /// Der Installer läuft, das Programm soll Platz machen.
    Installing,
    Failed(String),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Release {
    pub version: String,
    url: String,
    sha256: String,
    size: u64,
}

#[cfg(test)]
impl Release {
    pub fn named(version: &str) -> Self {
        Self { version: version.into(), url: String::new(), sha256: String::new(), size: 0 }
    }
}

/// Woher die Versionen kommen. Nur Tests nehmen etwas anderes als GitHub.
#[derive(Clone)]
struct Server {
    latest: String,
    /// Damit muss die Adresse jedes Installers anfangen.
    files: String,
}

#[derive(Default)]
pub struct Updater {
    state: Arc<Mutex<State>>,
}

fn lock(state: &Mutex<State>) -> MutexGuard<'_, State> {
    state.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Updater {
    pub fn state(&self) -> State {
        lock(&self.state).clone()
    }

    pub fn search(&self) {
        if matches!(self.state(), State::Searching | State::Loading(_) | State::Installing) {
            return;
        }
        self.work(State::Searching, |_| {
            let found = Server::github().newest(VERSION)?;
            Ok(found.map_or(State::Newest, State::Found))
        });
    }

    /// Lädt die gefundene Version, prüft sie und startet ihren Installer.
    pub fn install(&self) {
        let State::Found(release) = self.state() else { return };
        self.work(State::Loading(0.0), move |state| {
            let installer =
                Server::github().load(&release, &folder(), |part| *lock(state) = State::Loading(part))?;
            // Mit Fortschrittsfenster, aber ohne Fragen. Danach öffnet er das Programm wieder.
            let started = Command::new(&installer).args(["/SILENT", "/UPDATE=1"]).spawn();
            started.map_err(|e| format!("Der Installer ließ sich nicht starten: {e}"))?;
            Ok(State::Installing)
        });
    }

    fn work(
        &self,
        meanwhile: State,
        task: impl FnOnce(&Mutex<State>) -> Result<State, String> + Send + 'static,
    ) {
        *lock(&self.state) = meanwhile;
        let state = self.state.clone();
        let spawned = std::thread::Builder::new().name("Update".into()).spawn(move || {
            let result = task(&state).unwrap_or_else(State::Failed);
            *lock(&state) = result;
        });
        if let Err(e) = spawned {
            *lock(&self.state) = State::Failed(e.to_string());
        }
    }
}

fn folder() -> PathBuf {
    std::env::temp_dir().join("Glimmertone-Update")
}

/// Räumt den Installer vom letzten Mal weg. Läuft er gerade noch, klappt es beim nächsten Start.
pub fn clean() {
    let _ = std::fs::remove_dir_all(folder());
}

impl Server {
    fn github() -> Self {
        let project = "Danizzel/Glimmertone";
        Self {
            latest: format!("https://api.github.com/repos/{project}/releases/latest"),
            files: format!("https://github.com/{project}/releases/download/"),
        }
    }

    /// Die neueste Version, wenn sie neuer ist als diese hier.
    fn newest(&self, own: &str) -> Result<Option<Release>, String> {
        let answer = fetch(&self.latest, 4 << 20, |_| {})?;
        let answer = String::from_utf8(answer).map_err(|e| e.to_string())?;
        let release = self.read(&answer)?;
        Ok((number(&release.version) > number(own)).then_some(release))
    }

    fn read(&self, answer: &str) -> Result<Release, String> {
        let odd = |what: &str| format!("Die Antwort von GitHub passt nicht: {what}.");
        let json = JsonObject::Parse(&HSTRING::from(answer)).map_err(|_| odd("kein JSON"))?;
        let version = json.GetNamedString(h!("tag_name")).map_err(|_| odd("keine Version"))?.to_string();
        let version = version.trim_start_matches('v').to_owned();
        number(&version).ok_or_else(|| odd("unbekannte Versionsnummer"))?;

        let files = json.GetNamedArray(h!("assets")).map_err(|_| odd("keine Dateien"))?;
        let installer = (0..files.Size().unwrap_or(0))
            .filter_map(|index| files.GetObjectAt(index).ok())
            .find(|file| file.GetNamedString(h!("name")).is_ok_and(|name| name == INSTALLER))
            .ok_or_else(|| odd("kein Installer dabei"))?;
        let url = installer.GetNamedString(h!("browser_download_url")).unwrap_or_default().to_string();
        if !url.starts_with(&self.files) {
            return Err(odd("der Installer liegt woanders"));
        }
        let digest = installer.GetNamedString(h!("digest")).unwrap_or_default().to_string();
        let sha256 = digest.strip_prefix("sha256:").filter(|sum| sum.len() == 64);
        let sha256 = sha256.ok_or_else(|| odd("keine Prüfsumme"))?.to_ascii_lowercase();
        let size = installer.GetNamedNumber(h!("size")).unwrap_or(0.0) as u64;
        if !(1..=LARGEST).contains(&size) {
            return Err(odd("die Größe des Installers"));
        }
        Ok(Release { version, url, sha256, size })
    }

    /// Legt den Installer erst auf die Platte, wenn Größe und Prüfsumme stimmen.
    fn load(&self, release: &Release, folder: &Path, progress: impl Fn(f32)) -> Result<PathBuf, String> {
        let file = fetch(&release.url, release.size, |loaded| progress(loaded as f32 / release.size as f32))?;
        if file.len() as u64 != release.size || sha256(&file).map_err(|e| e.message())? != release.sha256 {
            return Err("Die geladene Datei ist beschädigt oder verändert. Sie wurde verworfen.".into());
        }
        let path = folder.join(INSTALLER);
        let written = std::fs::create_dir_all(folder).and_then(|()| std::fs::write(&path, file));
        written.map_err(|e| format!("Der Installer ließ sich nicht speichern: {e}"))?;
        Ok(path)
    }
}

/// Zahlen einer Version und ob sie fertig ist. „0.3.0-beta.1" kommt vor „0.3.0".
fn number(version: &str) -> Option<([u32; 3], bool)> {
    let (numbers, extra) = version.split_once('-').map_or((version, None), |(n, extra)| (n, Some(extra)));
    let parts: Vec<u32> = numbers.split('.').map(|part| part.parse().ok()).collect::<Option<_>>()?;
    Some((parts.try_into().ok()?, extra.is_none()))
}

fn sha256(bytes: &[u8]) -> windows::core::Result<String> {
    let provider = HashAlgorithmProvider::OpenAlgorithm(&HashAlgorithmNames::Sha256()?)?;
    let sum = provider.HashData(&CryptographicBuffer::CreateFromByteArray(bytes)?)?;
    Ok(CryptographicBuffer::EncodeToHexString(&sum)?.to_string().to_ascii_lowercase())
}

/// Lädt höchstens `limit` Bytes und meldet zwischendurch, wie viele es schon sind.
fn fetch(url: &str, limit: u64, progress: impl Fn(u64)) -> Result<Vec<u8>, String> {
    let offline = |e: windows::core::Error| format!("Keine Verbindung zu GitHub: {}", e.message().trim());
    let response = request(url).map_err(offline)?;
    match response.StatusCode().map_err(offline)? {
        HttpStatusCode::Ok => {}
        HttpStatusCode::NotFound => return Err("Auf GitHub gibt es dazu noch keine Version.".into()),
        HttpStatusCode::Forbidden | HttpStatusCode::TooManyRequests => {
            return Err(
                "GitHub nimmt gerade keine weiteren Anfragen an. Versuch es in einer Stunde noch einmal."
                    .into(),
            );
        }
        other => return Err(format!("GitHub antwortet mit Fehler {}.", other.0)),
    }
    let read = || -> windows::core::Result<Option<Vec<u8>>> {
        let stream = wait(response.Content()?.ReadAsInputStreamAsync()?)?;
        let (mut all, buffer) = (Vec::new(), Buffer::Create(CHUNK)?);
        loop {
            let part = wait(stream.ReadAsync(&buffer, CHUNK, InputStreamOptions::Partial)?)?;
            let length = part.Length()? as usize;
            if length == 0 {
                return Ok(Some(all));
            }
            if (all.len() + length) as u64 > limit {
                return Ok(None);
            }
            let start = all.len();
            all.resize(start + length, 0);
            DataReader::FromBuffer(&part)?.ReadBytes(&mut all[start..])?;
            progress(all.len() as u64);
        }
    };
    read().map_err(offline)?.ok_or_else(|| "Die Datei auf GitHub ist größer als angekündigt.".into())
}

fn request(url: &str) -> windows::core::Result<windows::Web::Http::HttpResponseMessage> {
    let filter = HttpBaseProtocolFilter::new()?;
    // Keine Fenster von Windows, keine Cookies, keine alten Antworten.
    filter.SetAllowUI(false)?;
    filter.SetCookieUsageBehavior(HttpCookieUsageBehavior::NoCookies)?;
    let cache = filter.CacheControl()?;
    cache.SetReadBehavior(HttpCacheReadBehavior::NoCache)?;
    cache.SetWriteBehavior(HttpCacheWriteBehavior::NoCache)?;
    let client = HttpClient::Create(&filter)?;
    // Ohne diese Angabe lehnt GitHub ab.
    client.DefaultRequestHeaders()?.UserAgent()?.ParseAdd(&format!("Glimmertone/{VERSION}").into())?;
    let request = HttpRequestMessage::Create(&HttpMethod::Get()?, &Uri::CreateUri(&url.into())?)?;
    wait(client.SendRequestWithOptionAsync(&request, HttpCompletionOption::ResponseHeadersRead)?)
}

/// Wartet auf Windows, aber nicht ewig.
fn wait<T: RuntimeType, P: RuntimeType>(
    operation: IAsyncOperationWithProgress<T, P>,
) -> windows::core::Result<T> {
    let start = Instant::now();
    while operation.Status()? == AsyncStatus::Started && start.elapsed() < PATIENCE {
        std::thread::sleep(Duration::from_millis(5));
    }
    if operation.Status()? == AsyncStatus::Started {
        operation.Cancel()?;
        return Err(windows::core::Error::new(
            windows::Win32::Foundation::E_ABORT,
            "Die Gegenseite antwortet nicht.",
        ));
    }
    operation.GetResults()
}

#[cfg(test)]
mod tests {
    use std::{
        io::{BufRead, BufReader, Write},
        net::TcpListener,
    };

    use super::*;

    const FILE: &[u8] = b"MZ nur zum Pruefen";

    /// Kleiner Webserver, der sich wie GitHub benimmt.
    fn server(tag: &str, digest: &str, sent: &'static [u8]) -> Server {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let files = format!("{base}/files/");
        let answer = format!(
            r#"{{"tag_name":"{tag}","assets":[
                {{"name":"anderes.zip","browser_download_url":"{files}x","size":1,"digest":null}},
                {{"name":"{INSTALLER}","browser_download_url":"{files}{INSTALLER}","size":{},"digest":"{digest}"}}]}}"#,
            FILE.len()
        );
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let mut stream = stream.unwrap();
                let lines: Vec<String> = BufReader::new(&stream)
                    .lines()
                    .map_while(Result::ok)
                    .take_while(|line| !line.is_empty())
                    .collect();
                let Some(first) = lines.first() else { continue };
                let agent =
                    lines.iter().any(|line| line.to_lowercase().starts_with("user-agent: glimmertone/"));
                let (status, body) = match first.split(' ').nth(1).unwrap() {
                    _ if !agent => ("403 Forbidden", &b""[..]),
                    "/latest" => ("200 OK", answer.as_bytes()),
                    path if path.starts_with("/files/") => ("200 OK", sent),
                    _ => ("404 Not Found", &b""[..]),
                };
                let head = format!(
                    "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = stream.write_all(&[head.as_bytes(), body].concat());
            }
        });
        Server { latest: format!("{base}/latest"), files }
    }

    fn right_sum() -> String {
        format!("sha256:{}", sha256(FILE).unwrap())
    }

    fn own_folder(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!("glimmertone-update-{name}-{}", std::process::id()))
    }

    #[test]
    fn a_newer_version_is_found_loaded_and_checked() {
        let server = server("v0.3.0", &right_sum(), FILE);
        let release = server.newest("0.2.0").unwrap().expect("neuere Version");
        assert_eq!(release.version, "0.3.0");
        let folder = own_folder("gut");
        let (seen, path) = {
            let seen = std::cell::Cell::new(0.0);
            let path = server.load(&release, &folder, |part| seen.set(part)).unwrap();
            (seen.get(), path)
        };
        assert_eq!((seen, std::fs::read(&path).unwrap()), (1.0, FILE.to_vec()));
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn only_newer_versions_count() {
        for (tag, own, newer) in [
            ("v0.2.0", "0.2.0", false),
            ("v0.1.9", "0.2.0", false),
            ("v0.10.0", "0.9.0", true),
            ("v1.0.0", "0.9.9", true),
            ("v0.3.0", "0.3.0-beta.1", true),
            ("v0.3.0-beta.1", "0.3.0", false),
        ] {
            let found = server(tag, &right_sum(), FILE).newest(own).unwrap();
            assert_eq!(found.is_some(), newer, "{tag} für {own}");
        }
    }

    #[test]
    fn a_changed_file_never_reaches_the_disk() {
        for sent in [&b"MZ nur zum Pruefem"[..], b"MZ", b"MZ nur zum Pruefen und mehr", b""] {
            let server = server("v0.3.0", &right_sum(), sent);
            let release = server.newest("0.2.0").unwrap().unwrap();
            let folder = own_folder("falsch");
            assert!(server.load(&release, &folder, |_| {}).is_err());
            assert!(!folder.exists());
        }
    }

    #[test]
    fn odd_answers_give_a_message() {
        let server = Server { latest: String::new(), files: "https://github.com/a/b/".into() };
        let answer = |tag: &str, name: &str, url: &str, digest: &str, size: u64| {
            format!(
                r#"{{"tag_name":"{tag}","assets":[{{"name":"{name}","browser_download_url":"{url}","size":{size},"digest":"{digest}"}}]}}"#
            )
        };
        let (url, sum) = ("https://github.com/a/b/x.exe", right_sum());
        assert!(server.read(&answer("v1.0.0", INSTALLER, url, &sum, 5)).is_ok());
        for (odd, reason) in [
            ("<html>".into(), "kein JSON"),
            ("{}".into(), "keine Version"),
            (answer("neu", INSTALLER, url, &sum, 5), "Versionsnummer"),
            (answer("v1.0.0", "x.exe", url, &sum, 5), "kein Installer"),
            (answer("v1.0.0", INSTALLER, "https://example.com/x.exe", &sum, 5), "woanders"),
            (answer("v1.0.0", INSTALLER, url, "", 5), "Prüfsumme"),
            (answer("v1.0.0", INSTALLER, url, &sum, 0), "Größe"),
            (answer("v1.0.0", INSTALLER, url, &sum, LARGEST + 1), "Größe"),
        ] {
            let message = server.read(&odd).unwrap_err();
            assert!(message.contains(reason), "{message}");
        }
    }

    #[test]
    fn without_a_version_or_a_connection_there_is_a_message() {
        let mut server = server("v0.3.0", "", FILE);
        server.latest = server.latest.replace("latest", "nichts");
        assert!(server.newest("0.2.0").unwrap_err().contains("noch keine Version"));
        // Auf diesem Anschluss hört niemand.
        let free = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap();
        server.latest = format!("http://{free}/latest");
        assert!(server.newest("0.2.0").unwrap_err().contains("Keine Verbindung"));
    }

    /// Fragt das echte GitHub: `cargo test -p gt-app -- --ignored github`.
    #[test]
    #[ignore = "braucht Internet"]
    fn github_offers_the_installer() {
        let server = Server::github();
        let release = server.newest("0.0.1").unwrap().expect("ein Release");
        assert_eq!(server.newest(&release.version).unwrap(), None);
        let folder = own_folder("github");
        let path = server.load(&release, &folder, |_| {}).unwrap();
        println!("{} mit {} Bytes", release.version, std::fs::metadata(path).unwrap().len());
        std::fs::remove_dir_all(folder).unwrap();
    }
}
