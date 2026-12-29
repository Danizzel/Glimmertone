//! Presets und eigene Paletten: je eine TOML-Datei in `%APPDATA%\Glimmertone`.
//!
//! Eine fehlerhafte Datei wird gemeldet und bleibt unverändert liegen, alle anderen funktionieren weiter.

use std::{
    borrow::Cow,
    collections::BTreeMap,
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize, de::DeserializeOwned};

use crate::{
    Mode,
    palette::{OWN, Palette, Stop},
};

/// So viele Farbstufen passen in eine eigene Palette.
pub const MAX_STOPS: usize = 12;

/// Etwas mit Namen, das in einer eigenen Datei liegt.
pub trait Item: Clone {
    /// So sieht es in der Datei aus.
    type File: Serialize + DeserializeOwned;
    const FOLDER: &'static str;

    fn to_file(&self) -> Self::File;
    fn from_file(file: Self::File) -> Result<Self, String>;
    /// Dateiname ohne Endung, noch mit beliebigen Zeichen.
    fn label(&self) -> String;
    fn rename(&mut self, name: &str);
}

/// Regler und Palette eines Modus unter einem Namen.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Preset {
    pub name: String,
    #[serde(rename = "modus")]
    pub mode: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub palette: Option<String>,
    #[serde(default, rename = "regler")]
    pub params: BTreeMap<String, f32>,
}

impl Preset {
    pub fn new(name: &str, mode: &dyn Mode, values: &[f32], palette: Option<&String>) -> Self {
        let params =
            mode.params().iter().zip(values).map(|(param, value)| (param.key.into(), *value)).collect();
        Self { name: name.into(), mode: mode.info().id.into(), palette: palette.cloned(), params }
    }

    /// Werte für alle Regler. Was es inzwischen nicht mehr gibt, entfällt; was neu ist, bekommt den Standard.
    pub fn values(&self, mode: &dyn Mode) -> Vec<f32> {
        super::settings::values(mode, Some(&self.params))
    }
}

impl Item for Preset {
    type File = Self;
    const FOLDER: &'static str = "presets";

    fn to_file(&self) -> Self {
        self.clone()
    }

    fn from_file(file: Self) -> Result<Self, String> {
        if file.name.trim().is_empty() { Err("Name fehlt".into()) } else { Ok(file) }
    }

    fn label(&self) -> String {
        format!("{} - {}", self.mode, self.name)
    }

    fn rename(&mut self, name: &str) {
        self.name = name.into();
    }
}

#[derive(Serialize, Deserialize)]
pub struct PaletteFile {
    name: String,
    #[serde(rename = "stufe")]
    stops: Vec<StopLine>,
}

#[derive(Serialize, Deserialize)]
struct StopLine {
    #[serde(rename = "lage")]
    at: f32,
    #[serde(rename = "farbe")]
    color: String,
    #[serde(rename = "licht", default = "one")]
    light: f32,
}

fn one() -> f32 {
    1.0
}

impl Item for Palette {
    type File = PaletteFile;
    const FOLDER: &'static str = "paletten";

    fn to_file(&self) -> PaletteFile {
        let line =
            |stop: &Stop| StopLine { at: stop.at, color: format!("#{:06x}", stop.rgb), light: stop.light };
        PaletteFile { name: self.name.to_string(), stops: self.stops.iter().map(line).collect() }
    }

    fn from_file(file: PaletteFile) -> Result<Self, String> {
        if file.name.trim().is_empty() {
            return Err("Name fehlt".into());
        }
        let stop = |line: &StopLine| {
            let digits = line.color.strip_prefix('#').filter(|digits| digits.len() == 6);
            let rgb = digits.and_then(|digits| u32::from_str_radix(digits, 16).ok());
            let rgb = rgb.ok_or_else(|| format!("Farbe {} ist nicht wie #ff8800", line.color))?;
            if !line.at.is_finite() || !line.light.is_finite() {
                return Err("Lage oder Licht ist keine Zahl".into());
            }
            Ok(Stop { at: line.at.clamp(0.0, 1.0), rgb, light: line.light.clamp(0.0, 8.0) })
        };
        let mut stops = file.stops.iter().map(stop).collect::<Result<Vec<_>, String>>()?;
        if stops.len() < 2 {
            return Err("mindestens zwei Stufen nötig".into());
        }
        if stops.len() > MAX_STOPS {
            return Err(format!("höchstens {MAX_STOPS} Stufen möglich"));
        }
        stops.sort_by(|a, b| a.at.total_cmp(&b.at));
        Ok(own_palette(&file.name, stops))
    }

    fn label(&self) -> String {
        format!("Palette - {}", self.name)
    }

    fn rename(&mut self, name: &str) {
        *self = own_palette(name, self.stops.to_vec());
    }
}

pub fn own_palette(name: &str, stops: Vec<Stop>) -> Palette {
    Palette {
        id: Cow::Owned(format!("{OWN}{name}")),
        name: Cow::Owned(name.to_owned()),
        stops: Cow::Owned(stops),
    }
}

/// Alle Dateien einer Art. Ohne Ordner (Selbsttest) bleibt alles im Speicher.
pub struct Library<T> {
    folder: Option<PathBuf>,
    pub items: Vec<T>,
    paths: Vec<PathBuf>,
    /// Was sich nicht lesen ließ.
    pub errors: Vec<String>,
}

impl<T: Item> Library<T> {
    /// `root` ist der Ordner der Einstellungen.
    pub fn load(root: Option<&Path>) -> Self {
        let folder = root.map(|root| root.join(T::FOLDER));
        let mut library = Self { folder, items: Vec::new(), paths: Vec::new(), errors: Vec::new() };
        let entries = library.folder.as_ref().and_then(|folder| std::fs::read_dir(folder).ok());
        let mut paths: Vec<PathBuf> =
            entries.into_iter().flatten().flatten().map(|entry| entry.path()).collect();
        paths.retain(|path| path.extension().is_some_and(|extension| extension == "toml"));
        paths.sort();
        for path in paths {
            let read = std::fs::read_to_string(&path).map_err(|e| e.to_string());
            let file = read.and_then(|text| toml::from_str(&text).map_err(|e| e.message().to_owned()));
            match file.and_then(T::from_file) {
                // Zwei gleiche Namen ließen sich im Menü nicht unterscheiden.
                Ok(item) if library.items.iter().any(|other| other.label() == item.label()) => {
                    library.errors.push(format!("{}: Name doppelt, Datei wird übergangen", path.display()));
                }
                Ok(item) => {
                    library.items.push(item);
                    library.paths.push(path);
                }
                Err(e) => library.errors.push(format!("{}: {e}", path.display())),
            }
        }
        library
    }

    /// Speichert neu oder überschreibt den Eintrag mit demselben Namen.
    pub fn save(&mut self, item: T) -> Result<(), String> {
        match self.items.iter().position(|old| old.label() == item.label()) {
            Some(index) => {
                self.write(&self.paths[index], &item)?;
                self.items[index] = item;
            }
            None => {
                let path = self.free_path(&item.label());
                self.write(&path, &item)?;
                self.items.push(item);
                self.paths.push(path);
            }
        }
        Ok(())
    }

    pub fn rename(&mut self, index: usize, name: &str) -> Result<(), String> {
        let mut item = self.items[index].clone();
        item.rename(name);
        if self.items.iter().enumerate().any(|(i, other)| i != index && other.label() == item.label()) {
            return Err(format!("{name} gibt es schon"));
        }
        // Erst die neue Datei, dann die alte weg: So geht bei einem Fehler nichts verloren.
        let path = self.free_path(&item.label());
        self.write(&path, &item)?;
        self.erase(index).inspect_err(|_| {
            // Sonst gäbe es den Eintrag beim nächsten Start doppelt.
            let _ = std::fs::remove_file(&path);
        })?;
        (self.items[index], self.paths[index]) = (item, path);
        Ok(())
    }

    pub fn remove(&mut self, index: usize) -> Result<(), String> {
        self.erase(index)?;
        self.items.remove(index);
        self.paths.remove(index);
        Ok(())
    }

    fn erase(&self, index: usize) -> Result<(), String> {
        let path = &self.paths[index];
        match std::fs::remove_file(path) {
            Err(e) if self.folder.is_some() && e.kind() != std::io::ErrorKind::NotFound => {
                Err(format!("{}: {e}", path.display()))
            }
            _ => Ok(()),
        }
    }

    fn write(&self, path: &Path, item: &T) -> Result<(), String> {
        if self.folder.is_none() {
            return Ok(());
        }
        super::settings::write_file(path, &item.to_file())
    }

    /// Dateiname, den es noch nicht gibt. Verschiedene Namen können ohne Sonderzeichen gleich aussehen.
    fn free_path(&self, label: &str) -> PathBuf {
        let safe = |c: char| if c.is_alphanumeric() || " -_".contains(c) { c } else { '_' };
        let name: String = label.chars().map(safe).take(80).collect();
        let folder = self.folder.clone().unwrap_or_default();
        let numbered = (2..).map(|n| format!("{} {n}", name.trim()));
        std::iter::once(name.trim().to_owned())
            .chain(numbered)
            .map(|name| folder.join(name + ".toml"))
            .find(|path| !path.exists() && !self.paths.contains(path))
            .expect("irgendeine Zahl ist frei")
    }
}

#[cfg(test)]
mod tests {
    use std::os::windows::fs::OpenOptionsExt;

    use super::*;

    struct Folder(PathBuf);

    impl Folder {
        fn new(name: &str) -> Self {
            Self(std::env::temp_dir().join(format!("glimmertone-{name}-{}", std::process::id())))
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn preset(name: &str, value: f32) -> Preset {
        let params = [("radius".to_owned(), value)].into();
        Preset { name: name.into(), mode: "ring".into(), palette: Some("eis".into()), params }
    }

    #[test]
    fn presets_can_be_saved_renamed_and_removed() {
        let folder = Folder::new("presets");
        let load = || Library::<Preset>::load(Some(&folder.0));
        let mut library = load();
        assert!(library.items.is_empty() && library.errors.is_empty());
        library.save(preset("Groß / hell?", 0.3)).unwrap();
        library.save(preset("Groß _ hell_", 0.2)).unwrap();
        library.save(preset("Groß / hell?", 0.35)).unwrap();
        assert_eq!(load().items.len(), 2);
        assert!(load().items.contains(&preset("Groß / hell?", 0.35)));

        assert!(library.rename(0, "Groß _ hell_").is_err());
        library.rename(0, "Abend").unwrap();
        library.remove(1).unwrap();
        assert_eq!(load().items, [preset("Abend", 0.35)]);
        assert_eq!(library.items, load().items);
    }

    #[test]
    fn broken_files_are_reported_and_kept() {
        let folder = Folder::new("kaputt");
        let presets = folder.0.join("presets");
        std::fs::create_dir_all(&presets).unwrap();
        std::fs::write(presets.join("a.toml"), "name = [").unwrap();
        std::fs::write(presets.join("b.toml"), "name = \"Ohne Modus\"").unwrap();
        std::fs::write(presets.join("c.toml"), "name = \"Alt\"\nmodus = \"ring\"\nvon_frueher = 3").unwrap();
        let library = Library::<Preset>::load(Some(&folder.0));
        assert_eq!(library.items.len(), 1, "{:?}", library.errors);
        assert_eq!(library.errors.len(), 2);
        assert!(presets.join("a.toml").exists());
    }

    #[test]
    fn two_files_with_the_same_name_do_not_get_mixed_up() {
        let folder = Folder::new("doppelt");
        let load = || Library::<Preset>::load(Some(&folder.0));
        // Zwei Fenster speichern denselben Namen, ohne voneinander zu wissen.
        let (mut first, mut second) = (load(), load());
        first.save(preset("Abend", 0.3)).unwrap();
        second.save(preset("Abend", 0.2)).unwrap();
        let mut library = load();
        assert_eq!((library.items.len(), library.errors.len()), (1, 1));

        // Lässt sich die alte Datei beim Umbenennen nicht löschen, weil sie woanders offen ist, bleibt alles beim Alten.
        let share_only_reading = 1;
        let path = &library.paths[0];
        let open = std::fs::OpenOptions::new().read(true).share_mode(share_only_reading).open(path).unwrap();
        assert!(library.rename(0, "Morgen").is_err());
        drop(open);
        assert_eq!(library.items[0].name, "Abend");
        assert!(load().items.iter().all(|preset| preset.name == "Abend"));
    }

    #[test]
    fn palettes_survive_and_are_checked() {
        let folder = Folder::new("paletten");
        let stops = vec![
            Stop { at: 0.0, rgb: 0x000010, light: 1.0 },
            Stop { at: 0.4, rgb: 0x20a0ff, light: 1.5 },
            Stop { at: 1.0, rgb: 0xffffff, light: 2.5 },
        ];
        let palette = own_palette("Meer", stops);
        let mut library = Library::<Palette>::load(Some(&folder.0));
        library.save(palette.clone()).unwrap();
        assert_eq!(Library::<Palette>::load(Some(&folder.0)).items, [palette]);

        let read = |text: &str| Palette::from_file(toml::from_str(text).unwrap());
        assert!(read("name = 'x'\nstufe = [{ lage = 0, farbe = '#000000' }]").is_err());
        assert!(
            read("name = 'x'\nstufe = [{ lage = 0, farbe = 'rot' }, { lage = 1, farbe = '#ffffff' }]")
                .is_err()
        );
        let many = "{ lage = 0.5, farbe = '#123456' },".repeat(MAX_STOPS + 1);
        assert!(read(&format!("name = 'x'\nstufe = [{many}]")).is_err());
        let unsorted =
            "name = 'x'\nstufe = [{ lage = 1, farbe = '#ffffff' }, { lage = 0, farbe = '#000000' }]";
        assert_eq!(read(unsorted).unwrap().stops[0].rgb, 0);
    }
}
