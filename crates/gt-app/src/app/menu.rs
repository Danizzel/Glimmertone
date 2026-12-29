//! Tafeln über der Leiste: Anpassen, Farben und Einstellungen.

use egui::{
    Button, Color32, ComboBox, FontId, ProgressBar, RichText, ScrollArea, Slider, TextEdit, Ui, vec2,
};
use gt_audio::DeviceInfo;

use super::{
    bar::{self, Bar},
    library::{Library, MAX_STOPS, Preset, own_palette},
    media::Command,
    settings::{self, Settings},
    update::{self, VERSION},
};
use crate::{
    Mode, OutputKind,
    overlay::SEMIBOLD,
    palette::{self, COVER, FIXED, OWN, PALETTES, Palette, Stop, Table},
};

/// Breite von Auswahlfeldern über die ganze Zeile.
const WIDE: f32 = 320.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Panel {
    /// Regler und Presets des Modus.
    Adjust,
    Colors,
    Settings,
}

impl Panel {
    pub fn name(self) -> &'static str {
        match self {
            Self::Adjust => "Anpassen",
            Self::Colors => "Farben",
            Self::Settings => "Einstellungen",
        }
    }
}

/// Platz für die Namen vor den Reglern.
const NAMES: f32 = 122.0;

/// Was die Tafeln anzeigen, aber nicht ändern.
pub struct Status {
    pub fps: f32,
    pub output: OutputKind,
    pub peak_nits: f32,
    pub monitors: Vec<String>,
    pub current_monitor: Option<String>,
    pub error: Option<String>,
    /// Alle Ausgabegeräte.
    pub devices: Vec<DeviceInfo>,
    /// Woher der Ton gerade kommt.
    pub device: Option<DeviceInfo>,
    /// Format der Quelle, etwa „48 kHz, 24 Bit".
    pub format: String,
    pub update: update::State,
}

/// Was die Tafeln verändern können.
pub struct Model<'a> {
    pub settings: &'a mut Settings,
    pub modes: &'a [Box<dyn Mode>],
    pub current: usize,
    pub params: &'a mut Vec<f32>,
    /// Beschriftung dauerhaft zeigen.
    pub labels: &'a mut bool,
    pub presets: &'a mut Library<Preset>,
    pub palettes: &'a mut Library<Palette>,
    /// Farben, die der Modus gerade zeigt.
    pub colors: &'a Table,
    pub cover: Option<&'a [Stop]>,
    pub form: &'a mut Form,
}

/// Eingaben, die nur die Tafeln selbst brauchen.
#[derive(Default)]
pub struct Form {
    /// Zuletzt gewähltes Preset: Modus und Name.
    preset: Option<(String, String)>,
    preset_name: String,
    palette_name: String,
    /// Kennung der Palette, zu der `palette_name` gehört.
    palette_shown: String,
    /// Löschen braucht einen zweiten Klick auf denselben Knopf.
    confirm: Option<&'static str>,
    /// Geänderte Palette, die noch nicht auf der Platte steht.
    unsaved: Option<usize>,
    message: Option<String>,
}

/// Wünsche aus Leiste und Tafeln, die das Fenster ausführt.
#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    SelectMode(usize),
    Fullscreen(bool),
    /// Szene durchsichtig auf den Desktop legen oder zurück ins Fenster holen.
    Desktop(bool),
    /// Die Szene ist angeordnet.
    DesktopDone,
    MoveToMonitor(String),
    /// Andere Palette gewählt, sie blendet weich ein.
    PaletteChosen,
    /// Palette bearbeitet, das wirkt sofort.
    PaletteEdited,
    /// `None` folgt dem Standardgerät von Windows.
    SelectDevice(Option<String>),
    Music(Command),
    /// Auf GitHub nachsehen. Nur dafür und fürs Laden geht das Programm ins Internet.
    SearchUpdate,
    InstallUpdate,
}

pub fn show(
    context: &egui::Context,
    panel: Panel,
    alpha: f32,
    mut model: Model,
    status: &Status,
) -> Vec<Action> {
    let mut actions = Vec::new();
    // Rand der Tafel, Überschrift und etwas Abstand nach oben.
    let room = (Bar::top(context) - 110.0).max(120.0);
    bar::panel_area(context, alpha, |ui| {
        ui.spacing_mut().slider_width = 126.0;
        ui.set_width(WIDE + 14.0);
        let title = match panel {
            Panel::Settings => panel.name(),
            _ => model.modes[model.current].info().name,
        };
        ui.label(RichText::new(title).font(FontId::new(18.0, SEMIBOLD.clone())));
        // Jede Tafel merkt sich ihre Höhe selbst. Ohne Mindesthöhe bliebe sie so klein wie eine neue Fläche in egui.
        let scroll = ScrollArea::vertical().id_salt(panel.name()).max_height(room).min_scrolled_height(room);
        scroll.show(ui, |ui| {
            ui.set_width(WIDE + 14.0);
            for error in status.error.iter().chain(&model.form.message) {
                ui.colored_label(Color32::from_rgb(255, 120, 100), error);
            }
            match panel {
                Panel::Adjust => {
                    sliders(ui, &mut model);
                    presets(ui, &mut model, &mut actions);
                }
                Panel::Colors => colors(ui, &mut model, &mut actions),
                Panel::Settings => {
                    picture(ui, model.settings, model.labels, status);
                    sequence(ui, model.settings);
                    sound(ui, model.settings, status, &mut actions);
                    window(ui, status, &mut actions);
                    program(ui, &status.update, &mut actions);
                    footer(ui, status);
                }
            }
        });
    });
    // Während des Ziehens an einem Regler nicht bei jedem Bild schreiben.
    if !context.egui_is_using_pointer() {
        model.form.write_unsaved(model.palettes);
    }
    actions
}

impl Form {
    fn report(&mut self, result: Result<(), String>) -> bool {
        self.message = result.err();
        self.message.is_none()
    }

    /// Schreibt eine geänderte Palette auf die Platte. Auch nötig, wenn die Tafel mitten im Ziehen zugeht.
    pub fn write_unsaved(&mut self, palettes: &mut Library<Palette>) {
        let palette = self.unsaved.take().and_then(|index| palettes.items.get(index).cloned());
        if let Some(Err(message)) = palette.map(|palette| palettes.save(palette)) {
            self.message = Some(message);
        }
    }

    /// Knopf, der erst beim zweiten Klick wirkt.
    fn confirmed(&mut self, ui: &mut Ui, enabled: bool, id: &'static str) -> bool {
        let asked = self.confirm == Some(id);
        let text = if asked { "Wirklich löschen?" } else { "Löschen" };
        let button = ui.add_enabled(enabled, Button::new(text));
        if button.clicked() {
            self.confirm = if asked { None } else { Some(id) };
            return asked;
        }
        if asked && button.clicked_elsewhere() {
            self.confirm = None;
        }
        false
    }
}

fn sliders(ui: &mut Ui, model: &mut Model) {
    let mode = &model.modes[model.current];
    ui.label(RichText::new(mode.info().description).weak());
    ui.add_space(4.0);
    for (value, param) in model.params.iter_mut().zip(mode.params()) {
        row(ui, param.name, true, Slider::new(value, param.min..=param.max).suffix(suffix(param.unit)));
    }
    if !model.params.is_empty() && ui.button("Regler zurücksetzen").clicked() {
        *model.params = crate::mode::defaults(mode.params());
    }
}

fn presets(ui: &mut Ui, model: &mut Model, actions: &mut Vec<Action>) {
    heading(ui, "Presets");
    let mode = model.modes[model.current].as_ref();
    let id = mode.info().id;
    let position = |presets: &Library<Preset>, name: &str| {
        presets.items.iter().position(|preset| preset.mode == id && preset.name == name)
    };
    let chosen = model.form.preset.as_ref().filter(|(mode, _)| mode == id);
    let chosen = chosen.and_then(|(_, name)| position(model.presets, name));
    let any = model.presets.items.iter().any(|preset| preset.mode == id);
    let shown = match chosen.map(|index| &model.presets.items[index]) {
        Some(preset) => {
            let same = preset.values(mode) == *model.params
                && preset.palette.as_deref().unwrap_or(mode.default_palette())
                    == model.settings.palette_of(mode);
            format!("{}{}", preset.name, if same { "" } else { " (geändert)" })
        }
        None if any => "auswählen".into(),
        None => "noch keine gespeichert".into(),
    };
    ComboBox::from_id_salt("preset").width(WIDE).selected_text(shown).show_ui(ui, |ui| {
        for (index, preset) in model.presets.items.iter().enumerate().filter(|(_, p)| p.mode == id) {
            if ui.selectable_label(chosen == Some(index), &preset.name).clicked() {
                *model.params = preset.values(mode);
                model.settings.set_palette(mode, preset.palette.as_deref());
                model.form.preset = Some((id.into(), preset.name.clone()));
                model.form.preset_name.clone_from(&preset.name);
                actions.push(Action::PaletteChosen);
            }
        }
    });
    ui.add(TextEdit::singleline(&mut model.form.preset_name).hint_text("Name").desired_width(WIDE - 8.0));
    let name = model.form.preset_name.trim().to_owned();
    ui.horizontal(|ui| {
        let hint = "Regler und Palette unter diesem Namen speichern. Gleiche Namen werden überschrieben.";
        let save = ui.add_enabled(!name.is_empty(), Button::new("Speichern")).on_hover_text(hint);
        if save.clicked() {
            let preset = Preset::new(&name, mode, model.params, model.settings.palettes.get(id));
            let saved = model.presets.save(preset);
            if model.form.report(saved) {
                model.form.preset = Some((id.into(), name.clone()));
            }
        }
        let other = chosen.filter(|index| !name.is_empty() && model.presets.items[*index].name != name);
        if ui.add_enabled(other.is_some(), Button::new("Umbenennen")).clicked()
            && let Some(index) = other
        {
            let renamed = model.presets.rename(index, &name);
            if model.form.report(renamed) {
                model.form.preset = Some((id.into(), name.clone()));
            }
        }
        if model.form.confirmed(ui, chosen.is_some(), "preset")
            && let Some(index) = chosen
        {
            let removed = model.presets.remove(index);
            if model.form.report(removed) {
                model.form.preset = None;
                model.form.preset_name.clear();
            }
        }
    });
}

fn colors(ui: &mut Ui, model: &mut Model, actions: &mut Vec<Action>) {
    let mode = model.modes[model.current].as_ref();
    let id = model.settings.palette_of(mode).to_owned();
    let special = match mode.default_palette() {
        FIXED => Some((FIXED, "Feste Farben")),
        COVER => Some((COVER, "Albumcover")),
        _ => None,
    };
    let mut choices: Vec<(String, String)> =
        special.iter().map(|(id, name)| (id.to_string(), name.to_string())).collect();
    choices
        .extend(PALETTES.iter().chain(&model.palettes.items).map(|p| (p.id.to_string(), p.name.to_string())));
    let shown = choices.iter().find(|(other, _)| *other == id).map(|(_, name)| name.clone());
    let shown = shown.unwrap_or_else(|| format!("{} fehlt", id.trim_start_matches(OWN)));
    ComboBox::from_id_salt("palette").width(WIDE).selected_text(shown).show_ui(ui, |ui| {
        for (other, name) in &choices {
            if ui.selectable_label(*other == id, name).clicked() && *other != id {
                model.settings.set_palette(mode, Some(other));
                actions.push(Action::PaletteChosen);
            }
        }
    });
    if id == FIXED {
        ui.label(RichText::new("Jede Farbe hat hier ihre Bedeutung, siehe oben.").weak());
    } else {
        gradient(ui, model.colors);
        if id == COVER && model.cover.is_none() {
            ui.label(RichText::new("Kein buntes Cover da, daher Glut.").weak());
        }
    }
    let own = model.palettes.items.iter().position(|palette| palette.id == id);
    // Feste Farben sind kein Verlauf, dann beginnt die neue Palette mit Glut.
    let label = if id == FIXED { "Neue Palette" } else { "Neue Palette hieraus" };
    if ui.button(label).clicked() {
        let known = PALETTES.iter().chain(&model.palettes.items).find(|palette| palette.id == id);
        let from_cover = model.cover.filter(|_| id == COVER);
        let stops = from_cover.unwrap_or_else(|| known.map_or(&PALETTES[0].stops, |palette| &palette.stops));
        let taken = |name: &String| model.palettes.items.iter().any(|palette| palette.name == *name);
        let name = (1..).map(|n| format!("Eigene {n}")).find(|name| !taken(name)).unwrap_or_default();
        let palette = own_palette(&name, stops.to_vec());
        let id = palette.id.clone();
        let saved = model.palettes.save(palette);
        if model.form.report(saved) {
            model.settings.set_palette(mode, Some(&id));
            actions.push(Action::PaletteChosen);
        }
    }
    if let Some(index) = own {
        edit_palette(ui, model, index, actions);
    }
}

fn edit_palette(ui: &mut Ui, model: &mut Model, index: usize, actions: &mut Vec<Action>) {
    let palette = &model.palettes.items[index];
    let (id, old_name) = (palette.id.to_string(), palette.name.to_string());
    let mut stops = palette.stops.to_vec();
    ui.label(RichText::new("Farbe, Lage im Verlauf, Leuchtkraft (über 1 nur in HDR)").weak());
    let mut removed = None;
    for i in 0..stops.len() {
        // Zwischen den Nachbarn bleiben, dann muss nie neu sortiert werden.
        let from = if i == 0 { 0.0 } else { stops[i - 1].at };
        let to = stops.get(i + 1).map_or(1.0, |stop| stop.at);
        let more_than_two = stops.len() > 2;
        ui.horizontal(|ui| {
            ui.spacing_mut().slider_width = 74.0;
            let stop = &mut stops[i];
            let [_, r, g, b] = stop.rgb.to_be_bytes();
            let mut color = [r, g, b];
            if ui.color_edit_button_srgb(&mut color).changed() {
                stop.rgb = u32::from_be_bytes([0, color[0], color[1], color[2]]);
            }
            ui.add(german(Slider::new(&mut stop.at, from..=to).fixed_decimals(2)));
            ui.add(german(Slider::new(&mut stop.light, 0.0..=4.0).fixed_decimals(1)));
            if ui.add_enabled(more_than_two, Button::new("×")).clicked() {
                removed = Some(i);
            }
        });
    }
    if let Some(i) = removed {
        stops.remove(i);
    }
    if ui.add_enabled(stops.len() < MAX_STOPS, Button::new("Stufe hinzufügen")).clicked() {
        let gap = |i: &usize| stops[i + 1].at - stops[*i].at;
        if let Some(i) = (0..stops.len() - 1).max_by(|a, b| gap(a).total_cmp(&gap(b))) {
            stops.insert(i + 1, palette::between(stops[i], stops[i + 1]));
        }
    }
    if stops != *model.palettes.items[index].stops {
        model.palettes.items[index] = own_palette(&old_name, stops);
        model.form.unsaved = Some(index);
        actions.push(Action::PaletteEdited);
    }

    if model.form.palette_shown != id {
        model.form.palette_shown.clone_from(&id);
        model.form.palette_name.clone_from(&old_name);
    }
    ui.add(TextEdit::singleline(&mut model.form.palette_name).hint_text("Name").desired_width(WIDE - 8.0));
    let name = model.form.palette_name.trim().to_owned();
    ui.horizontal(|ui| {
        let differs = !name.is_empty() && name != old_name;
        if ui.add_enabled(differs, Button::new("Umbenennen")).clicked() {
            let renamed = model.palettes.rename(index, &name);
            if model.form.report(renamed) {
                let new = model.palettes.items[index].id.to_string();
                replace_palette(model, &id, Some(&new));
            }
        }
        if model.form.confirmed(ui, true, "palette") {
            let removed = model.palettes.remove(index);
            if model.form.report(removed) {
                model.form.unsaved = None;
                replace_palette(model, &id, None);
                actions.push(Action::PaletteChosen);
            }
        }
    });
}

/// Eine Palette heißt jetzt anders oder ist gelöscht: Modi und Presets, die sie nutzen, ziehen mit. Ohne neue Palette
/// gilt der Standard des Modus.
fn replace_palette(model: &mut Model, old: &str, new: Option<&str>) {
    let palettes = &mut model.settings.palettes;
    match new {
        Some(new) => palettes.values_mut().filter(|used| *used == old).for_each(|used| *used = new.into()),
        None => palettes.retain(|_, used| used != old),
    }
    let affected: Vec<Preset> =
        model.presets.items.iter().filter(|preset| preset.palette.as_deref() == Some(old)).cloned().collect();
    for mut preset in affected {
        preset.palette = new.map(Into::into);
        let saved = model.presets.save(preset);
        if !model.form.report(saved) {
            return;
        }
    }
}

fn gradient(ui: &mut Ui, table: &Table) {
    let (rect, _) = ui.allocate_exact_size(vec2(WIDE, 14.0), egui::Sense::hover());
    let mut mesh = egui::Mesh::default();
    let last = (table.colors().len() - 1) as f32;
    for (i, [r, g, b, _]) in table.colors().iter().enumerate() {
        let [r, g, b] = [r, g, b].map(|v| (255.0 * palette::linear_to_srgb(v.clamp(0.0, 1.0))) as u8);
        let x = rect.left() + i as f32 / last * rect.width();
        let index = 2 * i as u32;
        for y in [rect.top(), rect.bottom()] {
            mesh.colored_vertex(egui::pos2(x, y), Color32::from_rgb(r, g, b));
        }
        if i > 0 {
            mesh.add_triangle(index - 2, index - 1, index);
            mesh.add_triangle(index - 1, index, index + 1);
        }
    }
    ui.painter().add(mesh);
}

fn picture(ui: &mut Ui, settings: &mut Settings, labels: &mut bool, status: &Status) {
    heading(ui, "Bild");
    row(ui, "Glühen", true, Slider::new(&mut settings.bloom, settings::BLOOM));
    if settings.desktop.on {
        let hint = "Dunkelt den Desktop rund um das Licht ab. So ist die Szene auch auf hellen Bildern gut zu sehen.";
        let slider = Slider::new(&mut settings.desktop.shade, settings::SHADE).custom_formatter(percent);
        row(ui, "Abdunkeln", true, slider).on_hover_text(hint);
    } else {
        let hint = "Weiches Albumcover hinter Modi ohne Achsen. Es wird heller, wenn die Musik voller wird.";
        let slider = Slider::new(&mut settings.backdrop, settings::BACKDROP).custom_formatter(percent);
        row(ui, "Cover dahinter", true, slider).on_hover_text(hint);
    }
    row(
        ui,
        "HDR-Spitzen",
        status.output != OutputKind::Sdr,
        Slider::new(&mut settings.hdr_peak, settings::HDR_PEAK).custom_formatter(percent),
    );
    ui.checkbox(labels, "Beschriftung immer zeigen").on_hover_text("Taste B");
}

fn percent(value: f64, _: std::ops::RangeInclusive<usize>) -> String {
    format!("{:.0} %", value * 100.0)
}

fn sequence(ui: &mut Ui, settings: &mut Settings) {
    heading(ui, "Ablauf");
    let hint = "Kommt aus der Mediensteuerung von Windows, ohne Internet.";
    ui.checkbox(&mut settings.titles, "Titel und Cover bei Songwechsel").on_hover_text(hint);
    let hint = "Jede Bedienung beginnt die Wartezeit von vorn.";
    ui.checkbox(&mut settings.auto, "Modus automatisch wechseln").on_hover_text(hint);
    let slider = Slider::new(&mut settings.auto_seconds, settings::AUTO_SECONDS).step_by(5.0).suffix(" s");
    row(ui, "Wechsel nach", settings.auto, slider);
}

fn sound(ui: &mut Ui, settings: &mut Settings, status: &Status, actions: &mut Vec<Action>) {
    heading(ui, "Ton");
    let chosen = settings.sound.device.as_ref();
    let name = chosen.and_then(|id| status.devices.iter().find(|device| device.id == *id));
    let shown = name.map_or("Standardgerät", |device| device.name.as_str());
    ComboBox::from_id_salt("geraet").width(WIDE).selected_text(shown).show_ui(ui, |ui| {
        if ui.selectable_label(chosen.is_none(), "Standardgerät").clicked() {
            actions.push(Action::SelectDevice(None));
        }
        for device in &status.devices {
            if ui.selectable_label(chosen == Some(&device.id), &device.name).clicked() {
                actions.push(Action::SelectDevice(Some(device.id.clone())));
            }
        }
    });
    if let Some(device) = &status.device {
        let mut delay = settings.sound.delay_ms.get(&device.id).copied().unwrap_or(0.0);
        let slider = Slider::new(&mut delay, 0.0..=500.0).step_by(5.0).suffix(" ms");
        let hint = "Bild später zeigen, bis es zum Ton passt. Gilt nur für dieses Gerät.";
        if row(ui, "Versatz", true, slider).on_hover_text(hint).changed() {
            settings.sound.delay_ms.insert(device.id.clone(), delay);
        }
        let line = [device.name.as_str(), &status.format].into_iter().filter(|part| !part.is_empty());
        ui.label(RichText::new(line.collect::<Vec<_>>().join(" · ")).weak());
    }
}

fn window(ui: &mut Ui, status: &Status, actions: &mut Vec<Action>) {
    let shown = status.current_monitor.as_deref().unwrap_or("unbekannt");
    named(ui, "Monitor", |ui| {
        ComboBox::from_id_salt("monitor").selected_text(shown).show_ui(ui, |ui| {
            for name in &status.monitors {
                let same = Some(name) == status.current_monitor.as_ref();
                if ui.selectable_label(same, name).clicked() && !same {
                    actions.push(Action::MoveToMonitor(name.clone()));
                }
            }
        });
    });
}

fn program(ui: &mut Ui, update: &update::State, actions: &mut Vec<Action>) {
    heading(ui, "Programm");
    let line = match update {
        update::State::Newest => format!("Version {VERSION} ist die neueste."),
        update::State::Found(release) => format!("Version {} ist da, du hast {VERSION}.", release.version),
        _ => format!("Version {VERSION}"),
    };
    ui.label(line);
    match update {
        update::State::Searching => {
            ui.add_enabled(false, Button::new("Suche läuft …"));
        }
        update::State::Found(_) => {
            let hint = "Lädt den Installer von GitHub, prüft ihn und öffnet danach die neue Version.";
            if ui.button("Jetzt aktualisieren").on_hover_text(hint).clicked() {
                actions.push(Action::InstallUpdate);
            }
        }
        update::State::Loading(part) => {
            ui.add(ProgressBar::new(*part).desired_width(WIDE).text(percent(f64::from(*part), 0..=0)));
        }
        update::State::Installing => {
            ui.add_enabled(false, Button::new("Installer startet …"));
        }
        update::State::Unasked | update::State::Newest | update::State::Failed(_) => {
            if let update::State::Failed(message) = update {
                ui.colored_label(Color32::from_rgb(255, 120, 100), message);
            }
            let hint = "Fragt einmal bei GitHub nach. Von allein geht das Programm nie ins Internet.";
            if ui.button("Nach Updates suchen").on_hover_text(hint).clicked() {
                actions.push(Action::SearchUpdate);
            }
        }
    }
}

fn footer(ui: &mut Ui, status: &Status) {
    ui.separator();
    let output = match status.output {
        OutputKind::Sdr => "SDR".to_owned(),
        _ => format!("HDR bis {:.0} nits", status.peak_nits),
    };
    ui.label(RichText::new(format!("{:.0} Bilder/s · {output}", status.fps)).weak());
    let keys = "1 bis 9, Pfeile: Modus · F: Vollbild · M: Anpassen\n\
                B: Beschriftung · D: Desktop";
    ui.label(RichText::new(keys).weak());
}

fn heading(ui: &mut Ui, text: &str) {
    ui.add_space(8.0);
    ui.label(RichText::new(text).font(FontId::new(15.0, SEMIBOLD.clone())));
}

/// Regler mit Namen davor.
fn row(ui: &mut Ui, name: &str, enabled: bool, slider: Slider) -> egui::Response {
    ui.add_enabled_ui(enabled, |ui| named(ui, name, |ui| ui.add(german(slider)))).inner
}

fn named<R>(ui: &mut Ui, name: &str, content: impl FnOnce(&mut Ui) -> R) -> R {
    ui.horizontal(|ui| {
        let size = vec2(NAMES, ui.spacing().interact_size.y);
        ui.allocate_ui_with_layout(size, egui::Layout::left_to_right(egui::Align::Center), |ui| {
            ui.set_min_width(NAMES);
            ui.label(name);
        });
        content(ui)
    })
    .inner
}

/// Nimmt beim Eintippen auch Zahlen mit Komma an, so wie sie dastehen.
fn german(slider: Slider) -> Slider {
    slider.custom_parser(|text| text.trim().replace(',', ".").parse().ok())
}

fn suffix(unit: &str) -> String {
    if unit.is_empty() { String::new() } else { format!(" {unit}") }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use gt_analysis::{Analyzer, SourceFormat};
    use gt_signals::{Style, song};

    use super::*;
    use crate::{
        Gpu, Layer, Layout, Offscreen, Output, Overlay, Renderer, TextureFormat, Visual,
        app::{
            bar::{Content, thumbnails},
            desktop::draw_frame,
            media::{Controls, Song},
            title::Title,
        },
        cover, modes,
    };

    /// Leiste und Tafeln ohne Fenster.
    struct Bench {
        size: [u32; 2],
        gpu: Gpu,
        renderer: Renderer,
        modes: Vec<Box<dyn Mode>>,
        current: usize,
        params: Vec<Vec<f32>>,
        settings: Settings,
        presets: Library<Preset>,
        palettes: Library<Palette>,
        cover: Option<Vec<Stop>>,
        title: Option<Title>,
        form: Form,
        bar: Bar,
        thumbnails: Vec<egui::TextureHandle>,
        controls: Option<Controls>,
        desktop: bool,
        update: update::State,
        actions: Vec<Action>,
    }

    impl Bench {
        fn new(size: [u32; 2]) -> Self {
            let gpu = Gpu::headless().expect("Grafikkarte");
            let renderer = Renderer::new(&gpu, Output::sdr(TextureFormat::Rgba8Unorm));
            let modes = modes::all(&renderer.setup(&gpu));
            let thumbnails = thumbnails(&renderer.overlay.context, &modes);
            let settings = Settings::default();
            Self {
                params: modes.iter().map(|mode| settings.params_of(mode.as_ref())).collect(),
                size,
                gpu,
                renderer,
                modes,
                thumbnails,
                current: 0,
                settings,
                presets: Library::load(None),
                palettes: Library::load(None),
                cover: None,
                title: None,
                form: Form::default(),
                bar: Bar::default(),
                controls: Some(Controls { playing: true, previous: false, toggle: true, next: true }),
                desktop: false,
                update: update::State::Unasked,
                actions: Vec::new(),
            }
        }

        /// Zeigt genau diese Tafel.
        fn open(&mut self, panel: Panel) {
            self.bar.close_panel();
            self.bar.toggle(panel);
        }

        fn table(&self) -> Table {
            let mode = self.modes[self.current].as_ref();
            let id = self.settings.palette_of(mode);
            crate::app::colors::table(id, mode.default_palette(), &self.palettes.items, self.cover.as_deref())
        }

        fn pass(&mut self, events: Vec<egui::Event>) -> egui::FullOutput {
            let status = Status {
                fps: 165.0,
                output: OutputKind::Sdr,
                peak_nits: 80.0,
                monitors: vec!["Monitor 1".into()],
                current_monitor: Some("Monitor 1".into()),
                error: None,
                devices: Vec::new(),
                device: None,
                format: String::new(),
                update: self.update.clone(),
            };
            let table = self.table();
            let input = egui::RawInput { events, ..Overlay::headless_input(self.size) };
            let context = self.renderer.overlay.context.clone();
            self.bar.advance(0.2, &context);
            context.run_pass(input, |context| {
                if self.desktop {
                    draw_frame(context, None);
                }
                if let Some(title) = &self.title {
                    title.draw(context, Layout::new(self.size), 1.0 - self.bar.alpha());
                }
                let content = Content {
                    modes: &self.modes,
                    thumbnails: &self.thumbnails,
                    current: self.current,
                    title: self.title.as_ref(),
                    controls: self.controls,
                    fullscreen: false,
                    desktop: self.desktop,
                };
                self.actions.extend(self.bar.show(context, &content));
                let Some(panel) = self.bar.panel() else { return };
                let model = Model {
                    settings: &mut self.settings,
                    modes: &self.modes,
                    current: self.current,
                    params: &mut self.params[self.current],
                    labels: &mut false,
                    presets: &mut self.presets,
                    palettes: &mut self.palettes,
                    colors: &table,
                    cover: self.cover.as_deref(),
                    form: &mut self.form,
                };
                self.actions.extend(show(context, panel, self.bar.alpha(), model, &status));
            })
        }

        /// Mitte des letzten Textes mit diesem Wortlaut. Aufgeklappte Listen liegen zuoberst, also hinten.
        fn find(&mut self, wanted: &str) -> Option<egui::Pos2> {
            fn visit(shape: &egui::Shape, wanted: &str, found: &mut Option<egui::Pos2>) {
                match shape {
                    egui::Shape::Vec(shapes) => shapes.iter().for_each(|shape| visit(shape, wanted, found)),
                    egui::Shape::Text(text) if text.galley.text() == wanted => {
                        *found = Some(text.pos + 0.5 * text.galley.size());
                    }
                    _ => {}
                }
            }
            let mut found = None;
            // Neue Fenster misst egui erst einmal unsichtbar aus.
            for _ in 0..3 {
                let mut output = self.pass(Vec::new());
                output.textures_delta.clear();
                found = None;
                output.shapes.iter().for_each(|shape| visit(&shape.shape, wanted, &mut found));
            }
            found
        }

        fn click(&mut self, text: &str) {
            let pos = self.find(text).unwrap_or_else(|| panic!("{text} steht nirgends"));
            self.press(pos);
        }

        /// Lage eines Knopfs der Leiste.
        fn button(&mut self, name: &str) -> Option<egui::Rect> {
            self.bar.touched();
            for _ in 0..3 {
                self.pass(Vec::new()).textures_delta.clear();
            }
            let id = egui::Id::unique(("leiste", name));
            self.renderer.overlay.context.read_response(id).map(|response| response.rect)
        }

        /// Klickt auf einen Knopf der Leiste und liefert, was das auslöst.
        fn push(&mut self, name: &str) -> Vec<Action> {
            let rect = self.button(name).unwrap_or_else(|| panic!("{name} fehlt in der Leiste"));
            self.actions.clear();
            self.press(rect.center());
            std::mem::take(&mut self.actions)
        }

        fn press(&mut self, pos: egui::Pos2) {
            self.bar.touched();
            let button = |pressed| egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            };
            for event in [egui::Event::PointerMoved(pos), button(true), button(false)] {
                self.pass(vec![event]).textures_delta.clear();
            }
        }

        fn write(&mut self, text: &str) {
            self.pass(vec![egui::Event::Text(text.into())]).textures_delta.clear();
        }
    }

    #[test]
    fn every_button_of_the_bar_works() {
        let mut bench = Bench::new([1920, 1080]);
        assert_eq!(bench.thumbnails.len(), modes::KEYED, "jeder Modus braucht ein Vorschaubild");
        for index in 0..modes::KEYED {
            let name = bench.modes[index].info().name;
            assert_eq!(bench.push(name), [Action::SelectMode(index)]);
        }
        assert_eq!(bench.push("Vollbild"), [Action::Fullscreen(true)]);
        assert_eq!(bench.push("Pause"), [Action::Music(Command::Toggle)]);
        assert_eq!(bench.push("Nächster Titel"), [Action::Music(Command::Next)]);
        // Der Player erlaubt gerade kein Zurück.
        assert_eq!(bench.push("Voriger Titel"), []);

        for panel in [Panel::Adjust, Panel::Colors, Panel::Settings] {
            bench.push(panel.name());
            assert_eq!(bench.bar.panel(), Some(panel));
        }
        bench.push(Panel::Settings.name());
        assert_eq!(bench.bar.panel(), None);

        bench.controls = None;
        assert_eq!(bench.button("Pause"), None);
    }

    #[test]
    fn only_dust_can_go_to_the_desktop() {
        let mut bench = Bench::new([1920, 1080]);
        assert_eq!(bench.push("Szene auf den Desktop"), [Action::Desktop(true)]);
        bench.desktop = true;
        assert_eq!(bench.push("Zurück ins Fenster"), [Action::Desktop(false)]);
        assert_eq!(bench.push("Fertig"), [Action::DesktopDone]);
        assert_eq!(bench.button("Vollbild"), None);
        let mut shown = Vec::new();
        for index in 0..modes::KEYED {
            let info = bench.modes[index].info();
            if bench.button(info.name).is_some() {
                assert_eq!(bench.push(info.name), [Action::SelectMode(index)]);
                shown.push(info.id);
            }
        }
        // Das Feuerwerk mit See und Himmel bleibt im Fenster.
        assert_eq!(shown, ["partikel", "kugel", "figuren", "cover"]);
    }

    #[test]
    fn behind_the_scene_is_the_cover_or_the_desktop() {
        let mut bench = Bench::new([1920, 2400]);
        bench.open(Panel::Settings);
        assert!(bench.find("Cover dahinter").is_some() && bench.find("Abdunkeln").is_none());
        bench.settings.desktop.on = true;
        assert!(bench.find("Cover dahinter").is_none() && bench.find("Abdunkeln").is_some());
    }

    #[test]
    fn updates_are_searched_and_installed_only_by_a_click() {
        let mut bench = Bench::new([1920, 2400]);
        bench.open(Panel::Settings);
        bench.click("Nach Updates suchen");
        assert_eq!(std::mem::take(&mut bench.actions), [Action::SearchUpdate]);
        for (state, shown) in [
            (update::State::Searching, "Suche läuft …"),
            (update::State::Loading(0.42), "42 %"),
            (update::State::Installing, "Installer startet …"),
        ] {
            bench.update = state;
            bench.click(shown);
            assert!(bench.find("Nach Updates suchen").is_none() && bench.actions.is_empty());
        }
        bench.update = update::State::Found(update::Release::named("9.0.0"));
        assert!(bench.find(&format!("Version 9.0.0 ist da, du hast {VERSION}.")).is_some());
        bench.click("Jetzt aktualisieren");
        assert_eq!(std::mem::take(&mut bench.actions), [Action::InstallUpdate]);
        // Danach geht es immer weiter.
        for state in [update::State::Newest, update::State::Failed("Keine Verbindung".into())] {
            bench.update = state;
            bench.click("Nach Updates suchen");
            assert_eq!(std::mem::take(&mut bench.actions), [Action::SearchUpdate]);
        }
    }

    #[test]
    fn numbers_are_shown_and_read_with_a_comma() {
        let mut bench = Bench::new([1920, 1080]);
        bench.open(Panel::Adjust);
        bench.click("0,240");
        let key = |key| egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };
        bench.write("0,29");
        bench.pass(vec![key(egui::Key::Enter)]).textures_delta.clear();
        assert_eq!(bench.params[0][0], 0.29);
    }

    #[test]
    fn the_bar_fits_into_every_window() {
        for width in [480, 720, 1_000, 1_280, 1_600, 1_920, 3_840] {
            let mut bench = Bench::new([width, 540]);
            let song =
                Song { title: "Lang ".repeat(30), artist: "Band".into(), cover: Some(painted_cover()) };
            let context = bench.renderer.overlay.context.clone();
            Title::update(&mut bench.title, &context, song);
            for desktop in [false, true] {
                bench.desktop = desktop;
                let order =
                    ["Voriger Titel", "Pause", "Nächster Titel", "Farben", "Anpassen", "Einstellungen"];
                let last = if desktop {
                    ["Zurück ins Fenster", "Fertig"]
                } else {
                    ["Szene auf den Desktop", "Vollbild"]
                };
                let order = order.into_iter().chain(last);
                let rects: Vec<_> = order.map(|name| (name, bench.button(name).unwrap())).collect();
                for pair in rects.windows(2) {
                    assert!(pair[0].1.right() <= pair[1].1.left(), "Breite {width}: {pair:?}");
                }
                assert!(rects[0].1.left() > 0.0 && rects[7].1.right() < width as f32, "Breite {width}");
            }
        }
    }

    #[test]
    fn the_bar_goes_when_the_mouse_rests() {
        let context = egui::Context::default();
        let mut bar = Bar::default();
        let seconds_until_gone = |bar: &mut Bar| {
            bar.touched();
            bar.advance(1.0, &context);
            assert!(bar.is_visible());
            let steps = (0..4_000).take_while(|_| {
                bar.advance(0.01, &context);
                bar.is_visible()
            });
            1.0 + steps.count() as f32 / 100.0
        };
        assert!((2.0..4.0).contains(&seconds_until_gone(&mut bar)));
        bar.toggle(Panel::Adjust);
        assert!((15.0..25.0).contains(&seconds_until_gone(&mut bar)));
        // Mit der Leiste geht auch die Tafel zu.
        assert_eq!(bar.panel(), None);
    }

    #[test]
    fn presets_work_with_the_mouse() {
        let mut bench = Bench::new([1920, 2400]);
        bench.open(Panel::Adjust);
        bench.params[0][0] = 0.29;
        bench.settings.set_palette(bench.modes[0].as_ref(), Some("eis"));
        bench.click("Name");
        bench.write("Abend");
        bench.click("Speichern");
        assert_eq!(bench.form.message, None);
        assert_eq!(bench.presets.items.len(), 1);
        assert_eq!(
            (bench.presets.items[0].name.as_str(), bench.presets.items[0].params["radius"]),
            ("Abend", 0.29)
        );

        // Verstellen, dann das Preset wieder laden.
        bench.click("Regler zurücksetzen");
        bench.settings.set_palette(bench.modes[0].as_ref(), None);
        assert_ne!(bench.params[0][0], 0.29);
        bench.click("Abend (geändert)");
        bench.click("Abend");
        assert_eq!(bench.params[0][0], 0.29);
        assert_eq!(bench.settings.palette_of(bench.modes[0].as_ref()), "eis");
        assert!(bench.actions.contains(&Action::PaletteChosen));

        // In anderen Modi gibt es dieses Preset nicht.
        bench.current = 1;
        assert!(bench.find("noch keine gespeichert").is_some());
        bench.current = 0;

        bench.click("Löschen");
        assert_eq!(bench.presets.items.len(), 1);
        bench.click("Wirklich löschen?");
        assert!(bench.presets.items.is_empty());
    }

    #[test]
    fn palettes_work_with_the_mouse() {
        let mut bench = Bench::new([1920, 2400]);
        bench.open(Panel::Colors);
        bench.current = 1;
        bench.click("Albumcover");
        bench.click("Aurora");
        assert_eq!(bench.settings.palettes["spektrogramm"], "aurora");
        bench.click("Neue Palette hieraus");
        assert_eq!(bench.settings.palettes["spektrogramm"], "eigene:Eigene 1");
        assert_eq!(bench.palettes.items[0].stops, palette::find("aurora").unwrap().stops);
        bench.click("Stufe hinzufügen");
        assert_eq!(bench.palettes.items[0].stops.len(), 7);
        assert!(bench.actions.contains(&Action::PaletteEdited));
        assert_eq!(bench.form.unsaved, None);

        // Ein Preset nutzt die Palette und zieht beim Umbenennen mit.
        bench.open(Panel::Adjust);
        bench.click("Name");
        bench.write("Nacht");
        bench.click("Speichern");
        bench.open(Panel::Colors);
        bench.click("Eigene 1");
        bench.click("Eigene 1");
        bench.palettes.rename(0, "Meer").unwrap();
        let Bench { settings, modes, presets, palettes, form, .. } = &mut bench;
        let mut model = Model {
            settings,
            modes,
            current: 1,
            params: &mut Vec::new(),
            labels: &mut false,
            presets,
            palettes,
            colors: &Table::fixed(),
            cover: None,
            form,
        };
        replace_palette(&mut model, "eigene:Eigene 1", Some("eigene:Meer"));
        assert_eq!(bench.presets.items[0].palette.as_deref(), Some("eigene:Meer"));
        assert_eq!(bench.settings.palettes["spektrogramm"], "eigene:Meer");

        bench.click("Löschen");
        bench.click("Wirklich löschen?");
        assert!(bench.palettes.items.is_empty() && bench.settings.palettes.is_empty());
        assert_eq!(bench.presets.items[0].palette, None);
    }

    #[test]
    fn palettes_are_neither_lost_nor_half_created() {
        let root = std::env::temp_dir().join(format!("glimmertone-menue-{}", std::process::id()));
        let load = || Library::<Palette>::load(Some(&root));
        let mut bench = Bench::new([1920, 2400]);
        bench.current = 1;
        bench.palettes = load();
        bench.open(Panel::Colors);
        bench.click("Albumcover");
        bench.click("Aurora");

        // Der Ordner lässt sich nicht anlegen: Der Modus behält seine Farben, und es gibt eine Meldung.
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(root.join("paletten"), "").unwrap();
        bench.click("Neue Palette hieraus");
        assert_eq!(bench.settings.palettes["spektrogramm"], "aurora");
        assert!(bench.form.message.is_some() && bench.palettes.items.is_empty());
        std::fs::remove_file(root.join("paletten")).unwrap();
        bench.click("Neue Palette hieraus");
        assert_eq!(bench.settings.palettes["spektrogramm"], "eigene:Eigene 1");

        // Das Menü geht zu, während noch an einem Regler gezogen wird.
        let mut stops = bench.palettes.items[0].stops.to_vec();
        stops[1].light = 3.5;
        bench.palettes.items[0] = own_palette("Eigene 1", stops.clone());
        bench.form.unsaved = Some(0);
        bench.form.write_unsaved(&mut bench.palettes);
        assert_eq!(*load().items[0].stops, *stops);
        std::fs::remove_dir_all(root).unwrap();
    }

    /// Selbst gemaltes Cover: Kreis vor einem Verlauf.
    fn painted_cover() -> cover::Image {
        let side = 256u32;
        let pixels = (0..side * side).flat_map(|i| {
            let (x, y) = ((i % side) as f32 / side as f32, (i / side) as f32 / side as f32);
            let sun = (x - 0.62).hypot(y - 0.40) < 0.20;
            let night = [(18.0 + 60.0 * y) as u8, (60.0 + 90.0 * y) as u8, (120.0 + 90.0 * y) as u8, 255];
            if sun { [255, 150, 40, 255] } else { night }
        });
        cover::Image { size: [side, side], pixels: pixels.collect() }
    }

    fn picture(bench: &mut Bench, name: &str) {
        let audio = song(Style::Electronic, 48_000, 12.4).audio;
        let samples: Vec<[f32; 2]> = audio.left.iter().zip(&audio.right).map(|(l, r)| [*l, *r]).collect();
        let mut analyzer = Analyzer::new(SourceFormat { rate: 48_000, channels: 2, bits: 32 }).unwrap();
        let (mut visual, dt) = (Visual::default(), 512.0 / 48_000.0);
        let screen = Offscreen::new(&bench.gpu, bench.size, TextureFormat::Rgba8Unorm);
        let mut frames = Vec::new();
        analyzer.push(&samples, 0, |frame| frames.push(*frame));
        // Am Ende so viele Bilder zeichnen, dass das Menü ganz eingeblendet ist.
        let drawn_from = frames.len() - 60;
        for (i, frame) in frames.iter().enumerate() {
            visual.feed(frame);
            bench.modes[bench.current].feed(&bench.gpu, &visual);
            visual.advance(dt, 0.0);
            if i >= drawn_from {
                bench.bar.touched();
                let (ui, table) = (bench.pass(Vec::new()), bench.table());
                let mode = bench.modes[bench.current].as_mut();
                let mut layers = [Layer { mode, params: &bench.params[bench.current], palette: &table }];
                let view = screen.view();
                bench.renderer.render(&bench.gpu, bench.size, &view, &mut layers, 0.0, &visual, dt, Some(ui));
            }
        }
        let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../out");
        std::fs::create_dir_all(&folder).unwrap();
        let file = std::fs::File::create(folder.join(name)).unwrap();
        let mut encoder = png::Encoder::new(std::io::BufWriter::new(file), bench.size[0], bench.size[1]);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        encoder.write_header().unwrap().write_image_data(&screen.read(&bench.gpu)).unwrap();
    }

    #[test]
    #[ignore = "schreibt Bilder für die Abnahme nach out/"]
    fn acceptance_pictures() {
        let mut bench = Bench::new([1920, 1080]);
        let cover = painted_cover();
        bench.cover = cover::stops(&cover);
        let song = Song { title: "Beispieltitel".into(), artist: "Beispielband".into(), cover: Some(cover) };
        let context = bench.renderer.overlay.context.clone();
        Title::update(&mut bench.title, &context, song);
        picture(&mut bench, "leiste.png");
        bench.open(Panel::Adjust);
        picture(&mut bench, "leiste_anpassen.png");
        bench.open(Panel::Settings);
        bench.controls = Some(Controls { playing: false, previous: true, toggle: true, next: true });
        picture(&mut bench, "leiste_einstellungen.png");
        bench.size = [1920, 1440];
        bench.update = update::State::Found(update::Release::named("9.0.0"));
        picture(&mut bench, "leiste_update.png");
        bench.size = [1920, 1080];

        bench.current = 1;
        let own = own_palette("Abendrot", PALETTES[0].stops.to_vec());
        bench.settings.set_palette(bench.modes[1].as_ref(), Some(&own.id));
        bench.palettes.save(own).unwrap();
        bench.open(Panel::Colors);
        picture(&mut bench, "leiste_farben.png");

        bench.size = [1280, 720];
        bench.current = 3;
        bench.bar.close_panel();
        picture(&mut bench, "leiste_klein.png");

        // Beim Anordnen auf dem Desktop, mit Deckkraft im Alphakanal.
        (bench.desktop, bench.renderer.see_through) = (true, Some(1.0));
        bench.current = 8;
        for (size, name) in [([1152, 648], "anordnen.png"), ([560, 320], "anordnen_klein.png")] {
            bench.size = size;
            picture(&mut bench, name);
        }
    }
}
