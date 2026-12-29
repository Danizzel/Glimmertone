# Aufbau

Wie Glimmertone arbeitet und warum es so gebaut ist. Worauf sich die Entscheidungen stützen, steht in `docs/QUELLEN.md`.

## Ziel

Ein Programm, das Musik beim Hören wirklich sichtbar macht: sechs Messansichten und fünf Szenen, in denen jedes Bildelement etwas Hörbares
bedeutet.

**Nicht Teil des Projekts:** Aufnahme oder Export von Ton, Eingriffe in Player, Start mit Windows.

## Überblick

```
 Windows-Loopback
      │ Ton
      ▼
 gt-analysis
      │ FeatureFrame
      ▼
        gt-app: Pegelanpassung, Versatz, Modus, HDR-Bild, Leiste
```

| Crate | Aufgabe |
|---|---|
| `gt-core` | `FeatureFrame` und Konstanten. Einzige Definition im ganzen Projekt |
| `gt-signals` | Selbst erzeugte Prüfsignale und Musikstücke mit Sollwerten. Eigene Crate, damit Analysetests ohne Grafik bauen |
| `gt-analysis` | Ton rein, Merkmale raus. Reine Berechnung ohne Windows-Aufrufe, dadurch voll testbar |
| `gt-audio` | WASAPI: Loopback als Tonquelle, Ausgabe für den Testplayer (Shared und Exclusive) |
| `gt-app` | Fenster, Grafik, Modi, Leiste mit Tafeln, Titel, Cover, Musiksteuerung und Updates |
| `gt-tools` | Testplayer, Pegelanzeige, Bilder und Clips ohne Fenster |

wgpu bleibt auf Version 30, solange egui-wgpu sie verlangt.

## FeatureFrame

Etwa 86 bis 94 Frames pro Sekunde (Hop 512 bei 44,1/48 kHz, bei höheren Raten entsprechend größer). Das Programm interpoliert auf die Rate des
Monitors.

| Feld | Umfang |
|---|---|
| Spektrum L und R, 36 Stufen pro Oktave, 27,5 Hz bis 17,7 kHz | 2 × 336, je 8 Bit in dB, ohne Phase |
| Pegel und Spitze L/R, Bass/Mitten/Höhen | absolute dBFS-Werte |
| Stereobreite, Korrelation | 2 Werte |
| Vektorskop-Raster | 96 × 96, 8 Bit, jeder zweite Frame |
| Wellenkurve Bass/Mitten/Höhen | 3 × 192 Punkte, 8 Bit, mono |
| Anschläge (tief/mittel/hoch) | Ereignisse mit Zeitstempel |
| Zeitstempel, Format, Status | |

Die Pegelanpassung passiert erst im Programm, die Werte bleiben also absolut.

### Rechenzeit und Verzögerung
`cargo test -p gt-analysis --release --test cost -- --ignored --nocapture`

| Merkmal | Verzögerung bis zum Ende des Analyseschritts |
|---|---|
| Pegel | 13 ms |
| Anschläge tief / mittel / hoch | 13 / 11 / 10 ms im Median, 95 % unter 19 ms |
| Spektrum ab 1,7 kHz | 13 ms |
| Spektrum bei 440 / 110 / 55 Hz | 45 / 77 / 99 ms bis 6 dB unter Endwert |

Feine Trennung braucht lange Fenster, darum sind tiefe Töne im Spektrum träger. Schnelle Bassbewegungen nehmen die Modi aus Pegel und
Anschlägen. So kommen tiefe Töne trotzdem schnell, ohne dass Nachbartöne verschwimmen (`spectrum.rs`):
- Unter 220 Hz ist das Fenster geformt wie ein Gammaton: Neues zählt sofort viel, Altes klingt lange nach. Bis 440 Hz geht es in das
  Hann-Fenster über. Allein ließe das mehr von den Nachbartönen durch.
- Darum prüft jede tiefe Stufe am Schwerpunkt ihres FFT-Ausschnitts, ob sie ihren eigenen Ton hört oder den eines Nachbarn, und dämpft
  Fremdes ein zweites Mal. Das kostet keine Zeit.
- `spectrum::delay` sagt, wie spät jede Stufe dran ist. Das Spektrogramm gleicht das aus, ein Schlag steht dort senkrecht.

Die ganze Analyse braucht rund 3 % eines Prozessorkerns (Ryzen 7 5800X). Dazu kommen vom Hop-Ende bis zum Fenster 13,5 ms im Median.

### Keine KI
Alles ist klassisch gerechnet, denn Musikdienste verbieten, ihre Inhalte in KI-Modelle einzuspeisen. Tempo und Takt kennt das Programm deshalb
nicht, der automatische Wechsel richtet sich nach der Zeit.

### Datengrenze (fest, mit Tests abgesichert)
- Rohes Audio bleibt im Aufnahme-Thread, weiter gehen nur Merkmale. Nichts wird auf die Platte geschrieben, es gibt keine Exportfunktion.
- Wellenkurven decken höchstens **30 %** der Zeit ab und sind nicht fortlaufend.
- Der Tonpuffer der Analyse ist höchstens **0,4 s** lang. Kürzer geht nicht: So viel Ton braucht die Analyse, um Basstöne im
  Halbtonabstand zu trennen (55 Hz: 3,3 Hz Abstand).
- Einschränkung: Aus einem so feinen Spektrum ließe sich theoretisch eine grobe, schlecht klingende Annäherung berechnen.

## Messansichten

| Taste | Modus | Zeigt | Farbe bedeutet |
|---|---|---|---|
| 1 | **Spektrum-Ring** | Spektrum rund um einen Kern, L/R getrennt; Bass bewegt den Kern, jeder Bassschlag löst eine Welle aus (`Shocks`), Höhen erzeugen Partikel | nichts Festes, Albumcover |
| 2 | **Spektrogramm** | jeden Ton über die Zeit | Lautstärke |
| 3 | **3D-Wasserfall** | Spektrum mit Tiefe, drehbar | Lautstärke und Alter |
| 4 | **Stereofeld** | 24 gestaffelte Zeilen, eine je Tonlage; ein Hügel steht dort zwischen links und rechts, wo es klingt, seine Höhe ist die Lautstärke. Was eben erst erklingt, leuchtet eine Zehntelsekunde auf | Lage im Stereobild |
| 5 | **Vektorskop** | Breite und Phase | Dichte, Warnfarbe bei Gegenphase |
| 6 | **Wellenform** | Bass, Mitten, Höhen getrennt | Frequenzbereich |

**Ablesbar statt grell:**
- Im Spektrogramm und im 3D-Wasserfall läuft die Schärfung weich aus (`shoulder` in `common.wgsl`), Weiß bleibt dem Lautesten. Über 5 kHz
  glättet der Wasserfall, dort gibt es keine einzelnen Töne mehr.
- Das Vektorskop warnt erst, wenn die Korrelation insgesamt unter null fällt, denn einzelne gegenphasige Augenblicke hat jede breite Mischung.
- Die Wellenform verbindet ihre 192 Punkte als runde Kurve. Das ist nur Anzeige und ändert nichts an der Datengrenze.
- Im Stereofeld folgt die Höhe der Wurzel der Leistung. Was 10 dB leiser ist, hört man halb so laut, und es bekommt ein Drittel der Höhe.
- Leuchtpunkte und Höhenlinien sind für das Stereofeld verworfen: Die Punkte wirkten künstlich, die Linien mit dichter Musik unübersichtlich.

## Szenen

Partikelstrom, Klangkugel und Klangfiguren liegen auf 7 bis 9, Feuerwerk und Cover aus Licht erreicht man über Leiste und Pfeiltasten. Farbe
kommt aus dem Cover. Den Lichtstaub teilen sich mehrere (`modes/dust.rs`, `dust.wgsl`). Die Maus greift nicht ins Bild ein.

| Szene | Zeigt |
|---|---|
| **Partikelstrom** | bis 400 000 Punkte auf ruhigen Bahnen (`stream_step.wgsl`), aus jedem werden 14 Staubkörner, je Pixel zusammengezählt (`stream.wgsl`). Höhe, Dichte und Umriss der Scheibe kommen aus `sound_at`, der Staub rückt zu den Kämmen und bildet Falten |
| **Klangkugel** | bis 400 000 Punkte auf Kugel, Ring und in Fontänen (`planet.wgsl`); die Oberfläche hebt sich um `sound_at` an ihrer Stelle, durch den Ring laufen Anschläge als Wellen (`ripple`), Fontänen brechen dort aus, wo der Anschlag am stärksten trifft |
| **Klangfiguren** | Staub sammelt sich auf ineinanderliegenden Hüllen einer Blüte (`figure.wgsl`); `sound_at` verbiegt Hüllen und Umriss und wiederholt sich in jedem Blatt. `fullness` öffnet die Blüte, `Character` bestimmt Zahl, Tiefe und Drehung der Blätter |
| **Feuerwerk** | sieben feste Batterien je Seite, bis 48 Schüsse zugleich (`firework.wgsl`). `bloom_of` in `firework.rs` leitet jede Blüte stetig aus Note, Mitklang und Charakter ab. Dazu ein Funkenvorhang aus `sound_at`, Lichtkugeln für gehaltene Töne und das Spiegelbild; die zehn hellsten Schüsse beleuchten Rauch und Wasser. Jeder Funke folgt aus Schuss und Alter, nichts wird simuliert |
| **Cover aus Licht** | das Cover als Tuch aus 1,4 Millionen Staubkörnern in ihrer eigenen Farbe (`cover.wgsl`, `Dust::colored`), gehalten von 260 × 260 Punkten an Federn. Der Abstand von der Mitte ist die Tonhöhe, die Seite die Lage im Stereobild. Die Form folgt nur dem gemittelten Pegel einer knappen Oktave auf beiden Seiten, sonst zerrisse sie Schrift und Gesichter. Was aus dieser Umgebung herausragt, leuchtet als feiner Ring |

### Ein Klang, ein Körper
Gilt für Partikelstrom, Klangkugel, Klangfiguren und Feuerwerk. Sie trennen nicht nach Bass, Mitten und Höhen, weder in Zonen noch in Farben. Hätte
jeder Ton seinen festen Ort, wirkte das Bild sortiert statt organisch.
- Die Tonhöhe bestimmt nicht, wo etwas passiert, sondern welche Welle durch den ganzen Körper läuft. `sound.rs` hält dafür bis zu 16 Töne als
  Wellen, `sound_at` in `common.wgsl` überlagert sie: tiefe weit, hohe fein, die Richtung aus dem Notennamen. Der Raum ist
  leicht verbogen, sonst sähe man ein Gitter, und die Biegung fließt langsam mit der Musik.
- Eine Welle blendet ein und aus, sie wandert nie zu einem anderen Ton. Folgte sie dem lautesten Ton ihres Bereichs, zappelte das ganze Bild
  (gemessen 10 statt 2 bis 4 Wechsel je Sekunde).
- `Character` (hell, dicht, breit, reich an Tönen) lernt über rund sechs Sekunden und gibt jedem Stück seine Grundform. Die Farbmitte `tint` folgt der
  Harmonie, `Field.tint` legt daraus weiche Farbflächen über den Körper.
- Nichts davon ist Zufall: `tests/shapes.rs` misst, dass derselbe Klang immer dasselbe Bild gibt und vier verwandte Klänge vier verschiedene.
- `tests/places.rs` misst für jede Szene, dass links und rechts an verschiedenen Stellen leuchten, im Stereofeld, im Feuerwerk und beim Cover
  aus Licht auch tief und hoch.

### Licht sofort, Form fließend
Gilt für Partikelstrom, Klangkugel, Klangfiguren und das Cover. Spränge bei jedem Anschlag der ganze Körper, strengte das die Augen an.
- Ein Anschlag ist im ersten oder zweiten Bild als Licht da, auf den Kämmen seiner eigenen Töne (`Field.hit`, `ripple(…).y`). So hat jeder
  Schlag sein Muster, und es blitzt nicht der ganze Körper. Beim Cover leuchtet er dort auf, wo seine Töne liegen: die Bassdrum in der Mitte,
  Becken am Rand.
- Form, Größe und Farbe gleiten mit Schwung zum neuen Klang (`Glide` in `sound.rs`, halber Weg nach rund 0,17 s). Für Orte und Größen
  darum nur `wave.level`, `ripple(…).x`, `g.body` und `openness` nehmen, nie `struck()`, `field.hit` oder `fullness()`.
- `Sound` merkt sich die Anschläge der letzten 1,6 s, `ripple` macht daraus eine laufende Welle: Abstand von der Mitte ist Zeit. Jeder Schlag
  läuft bis zum Rand, auch wenn der nächste schon da ist. Beim Cover schickt nur die Bassdrum eine Welle.
- Laute Töne verbiegen nicht den Raum für die anderen. Sonst schöbe jeder Bassschlag alle feinen Falten auf einmal zur Seite.
- `tests/comfort.rs` misst, wie viel Licht je Sekunde an eine andere Stelle zieht: 1,4 bis 2,0, erlaubt sind 2,6.

### Die Stimme formt mit
Gilt für Partikelstrom, Klangkugel und Klangfiguren. Höher gesungen heißt weiter oben, ohne Gesang führt das Instrument mit der deutlichsten Melodie.
- `melody.rs` sagt, welche Tonhöhe gerade führt und wie klar (klassische Analyse, keine Trennung der Stimmen): schmale Spitzen, die sich
  von Nachbarn und stehenden Flächen abheben, Mitte vor Seite, Obertonsumme mit Schutz gegen falsche Oktaven, dann eine Bahn ohne Blick in die Zukunft.
  Gemessen mit `examples/melodie.rs` an 40 Solostimmen ([vocadito](https://zenodo.org/records/5578807), CC BY 4.0), im Speicher in ein dichtes Stück
  gemischt: gleich laut wie die ganze Begleitung 81 % der gesungenen Zeit auf den Halbton, 5 dB leiser 64 %, allein 95 %, rund 50 ms nach der
  Stimme, 0,03 ms je Schritt.
- `Lead` in `sound.rs` macht daraus Höhe, Deutlichkeit und Silbe. Die Mitte der Höhe lernt es in einigen Sekunden, denn jede Stimme liegt
  anders. Ist die Melodie unklar, folgt die Form ihr langsamer, sonst spränge sie in Gesangspausen zum Bass.
- Höhe und Deutlichkeit gleiten (`Glide`), die Form kommt rund 0,2 s nach der Stimme an. Nur die Silbe ist sofort da, und sie ist nur Licht. Im
  Partikelstrom hebt sich eine Kuppe, die Kugel wölbt sich dort aus, wo die Melodie liegt, aus der Blüte steigt ein Kelch.
- Regler „Stimme“ (`voice`): 0 schaltet das ab, 1 ist Standard. Dann kommen 35 bis 45 % der Formänderung von der Stimme.
- Bässe wiegen in `sound_at` weniger, mit Melodie noch weniger. Bei der Auswahl der 16 Wellen zählt mehr, wer sich von seiner Umgebung abhebt.
  So bekommen leise Instrumente einen Platz. `glitter` lässt bei Höhen einzelne Körner auf den Kämmen aufleuchten.
- `tests/voice.rs` misst an einem dichten Stück mit bekannter Melodie, ob das Licht mit ihr steigt und sinkt.

### Musik ablesen, ohne Verzögerung
- Was der Ton bewegt, rechnet der Shader in jedem Bild neu aus Spektrum und Anschlägen. Simuliert werden nur ruhige Grundorte, die Fontänen der
  Klangkugel und die Federn des Covers. Eigenbewegung ohne Anlass in der Musik gibt es kaum.
- Wie stark ein Anschlag ist, misst `Visual::force`: der Pegel, den er zum Klang dazugibt. `onset` im Frame taugt dafür nicht, er sagt nur,
  wie sicher ein Anschlag erkannt ist, und steht auch bei leisen meist auf 1.
- `fullness` (aus `mood.rs`) bestimmt Größe, Dichte und Helligkeit: Ruhige Teile eines Stücks sehen ruhig aus.
- Formen und Licht folgen `Visual::calm` (Spektrum, in dem Nachbartöne ineinanderfließen und Leiseres weich ausklingt) und `Visual::pulse`
  (Anschläge als Welle statt Blitz). In den ersten 60 ms nach einem Anschlag folgt sein Bereich ohne Glättung, sonst wäre das Verzögerung.
- `tests/comfort.rs` misst mit einem dichten Stück (`gt_signals::produced`), wie oft Bildfelder flackern, wie viel Fläche nach der WCAG-Regel
  blitzt und wie viel grell ist. Neue Ansichten immer mit `bild --signal dicht` beurteilen, die dünnen Teststücke täuschen.
- `tests/reaction.rs` misst: Ein Anschlag steht im ersten oder zweiten Bild, starke zeigen mindestens das 1,8-Fache von 10 dB leiseren, Bassdrum,
  Snare und Becken sehen verschieden aus, volle Teile sind mindestens doppelt so hell wie ruhige.
- Beschriftung und Ablesen brauchen die Kamera auch auf dem Prozessor, sie steht in `modes/view.rs`.

## Rechenzeit

Das Testbild liegt auf der 0. Rechenzeit der Grafikkarte je Bild bei 2560 x 1440 auf einer RTX 2070 SUPER, gemessen mit
`bild --tempo --groesse 2560x1440 --signal dicht --schnittstelle vulkan|dx12`. Es zeigt auch, wie lange jeder Teil braucht. Das Fenster läuft
über Vulkan, die Szene auf dem Desktop über DX12. Bei 165 Hz bleiben 6 ms.

| Ansicht | Vulkan | DX12 | Körner je Punkt |
|---|---|---|---|
| Messansichten | 0,4 bis 1,3 ms | 0,5 bis 1,3 ms | |
| Partikelstrom | 1,6 ms | 1,5 ms | 14 |
| Klangkugel | 2,0 ms | 1,9 ms | 14 |
| Klangfiguren | 1,8 ms | 1,7 ms | 14 |
| Feuerwerk | 2,7 ms | 2,7 ms | 13 |
| Cover aus Licht | 2,0 ms | 2,1 ms | 20 |

**Lichtstaub: fein und trotzdem schnell.** In den drei schwebenden Szenen spürt jedes Korn an seiner Stelle selbst jeden Ton. So bleiben feine
Wellen scharf. Was dabei zählt:
- Ein Korn fällt in ein einziges Pixel. Liegt es zwischen mehreren, entscheidet sein fester Zufall, im Mittel ist das Bild dasselbe wie auf vier verteilt.
- Punkte mit ähnlicher Nummer liegen auch im Bild beieinander (`in_order` in `dust.wgsl`). Dann passt ihr Teil des Zählers in den schnellen
  Zwischenspeicher, das Streuen dauert nur halb so lange. Neue Szenen aus Staub sollten das auch tun.
- Was nur vom Abstand abhängt, rechnet der Prozessor einmal je Bild vor (`Sound::ripples`, eine Textur mit 256 Stufen). Liest jedes Korn
  selbst im Verlauf nach, kostet das doppelt so viel Zeit. Tabellen im Uniform-Puffer sind langsam, wenn jedes Korn eine andere Stelle liest.
- Liest ein Korn Werte aus dem Puffer, in den gerade alle zählen, bremst das DX12 auf ein Drittel. Darum steht dessen Größe in `Globals.grid`.
- Erst messen, dann bauen: Weniger Winkelfunktionen brachten nichts.

## Bedienung und Bild

Pfeiltasten wechseln mit weicher Überblendung, der automatische Wechsel ist zuschaltbar. Alles geht auch mit der Maus: Eine Leiste unten erscheint
bei Mausbewegung (Titel, Musiksteuerung über Windows, Vorschaubilder, Tafeln für Farben, Anpassen und Einstellungen). Im Bild liest die Maus Frequenz,
Note und Pegel ab, räumliche Modi dreht und zoomt sie.

**Stimmung:** Farben aus dem Cover sind Standard, wo Farbe nichts Bestimmtes bedeutet. Modi mit freiem Platz (`Mode::stage`) zeigen das
Cover weichgezeichnet dahinter. `mood.rs` schätzt aus den Pegeln, wie voll die Musik gemessen am bisherigen Stück ist, und erkennt
Einsätze nach leisen Strecken.

**Bild:** Rate des Monitors im Vordergrund, 60 im Hintergrund, bei Stille sanft ausklingen und drosseln. HDR folgt der Windows-Einstellung,
Spitzen starten beim Maximum des Monitors, Regler nach unten.

**Presets:** alle Parameter als Regler, beliebig viele Presets je Modus, eigene Farbpaletten, gespeichert als TOML in
`%APPDATA%\Glimmertone` (`einstellungen.toml`, Ordner `presets` und `paletten`).

**Logo:** drei Wellen, zum Kreis geschlossen, im Verhältnis 1 : 2 : 3 wie ein Ton mit seinen Obertönen, in den Farben der Palette „Glut“. Unter
48 Pixeln bleiben nur eine Welle und der Kern.

**Exclusive Mode:** Belegt ein Player das Gerät exklusiv, liefert der Loopback nichts. Das Programm zeigt dann einen Hinweis, den Exclusive Mode
auszuschalten, und läuft danach von selbst weiter.

## Szene auf dem Desktop

Eine Szene liegt durchsichtig unter allen Fenstern, frei platzierbar.
- Welche Modi dürfen, sagt `Mode::floats`: Partikelstrom, Klangkugel, Klangfiguren und Cover aus Licht.
- Ein eigenes Fenster ohne Rahmen (`app/desktop.rs`). Durchsichtig wird es über DirectComposition, das kann in wgpu nur DX12, und nur beim
  Anlegen. Darum entsteht beim Wechsel alles neu, in einem eigenen Thread, während das alte Fenster weiterläuft. DX12 übersetzt die Shader jedes
  Mal, alle zugleich, jeder in seinem Thread (`shader.rs`). Das dauert rund eine Sekunde.
- `fs_final` gibt die Farbe vormultipliziert aus, die Deckkraft ist der hellste Kanal. Kein Cover dahinter, weniger Glühen, zum Rand hin
  läuft das Licht aus. Ohne Musik ist alles durchsichtig.
- Rund um das Licht dunkelt `shade` den Desktop weich ab (Regler „Abdunkeln“, Standard 0,6), sonst ginge die Szene auf hellem oder unruhigem
  Hintergrund unter. Ein schmaler Saum folgt dem Licht sofort, der weite Schatten mit 0,5 s Trägheit (`fs_shadow`). Folgte auch er sofort, pumpte das
  Hintergrundbild bei jedem Schlag mit. In HDR mischt Windows linear, darum dort der Exponent 2,2. Das Hintergrundbild selbst liest das Programm
  nicht.
- Nur dokumentierte Windows-Funktionen, kein Einhängen hinter die Symbole. Alle 250 ms prüft `Desktop::settle`, ob die Szene direkt über dem
  Desktop liegt, und wie viel von ihr zu sehen ist. Ganz verdeckt sinkt die Rate auf 4 Bilder pro Sekunde. Das spart nur die Grafikkarte,
  Aufnahme und Analyse laufen weiter und brauchen rund 3 bis 5 % eines Kerns.
- Klicks gehen hindurch (`WS_EX_TRANSPARENT`), den Fokus gibt es nur über die Taskleiste (`WS_EX_NOACTIVATE`). Mit Fokus wird angeordnet,
  ohne Fokus liegt sie unten. Schließt jemand das Fenster davor, gibt Windows ihr trotzdem den Fokus, `is_wanted` reicht ihn weiter.
- „Desktop anzeigen“ hebt den Desktop über alles. Zurück darüber kommt ein Fenster ohne Fokus nur auf dem Umweg `HWND_TOPMOST`, `HWND_NOTOPMOST`.
- Beim Öffnen des normalen Fensters behält Vulkan jedes Mal 3 Handles und rund 0,7 MB, sehr wahrscheinlich der Treiber. DX12 behält nichts.
- Die Bildrate ist ein ganzer Teil der des Monitors ab 60, bei 165 Hz also 82,5, damit jedes Bild gleich lang steht.

## Updates und Installer

- `app/update.rs` fragt auf Knopfdruck `releases/latest` bei GitHub ab. Vorabversionen liefert GitHub dort nicht. Sonst geht das Programm nie ins
  Internet.
- Den Installer nimmt es nur unter der Adresse dieses Projekts an und startet ihn erst, wenn Größe und SHA-256 zu den Angaben von GitHub passen.
  Das schützt vor kaputten und unterwegs veränderten Dateien, nicht vor jemandem mit Zugriff auf das GitHub-Konto. Dagegen hülfe nur eine Signatur.
- HTTPS, JSON und Prüfsumme kommen aus Windows, dafür braucht es keine weitere Bibliothek.
- Der Installer (`installer/glimmertone.iss`, Inno Setup) richtet das Programm ohne Adminrechte für den Benutzer ein. Beim Update läuft er mit
  `/SILENT /UPDATE=1`: Fortschritt ja, Fragen nein, und am Ende öffnet er das Programm wieder.
- Das Programm bringt die C-Laufzeit selbst mit (`.cargo/config.toml`), sonst startete es auf manchem PC nicht. `release.ps1` prüft das und
  entfernt die Pfade des PCs, auf dem gebaut wurde.
