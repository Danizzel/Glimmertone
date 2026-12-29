<img src="docs/logo/glimmertone.png" width="140" alt="Logo: drei geschlossene Wellen um einen leuchtenden Kern">

# Glimmertone

Glimmertone macht unter Windows sichtbar, was dein PC gerade abspielt. Sechs Messansichten und fünf Szenen aus Lichtstaub zeigen
Tonhöhe, Rhythmus, Stereobild und Lautstärke. Vier der Szenen kannst du auch ohne Fenster auf deinen Desktop legen.

![Alle elf Ansichten](docs/bilder/ansichten.jpg)

## Installieren

1. Lade [`Glimmertone-Setup.exe`](https://github.com/Danizzel/Glimmertone/releases/latest/download/Glimmertone-Setup.exe) herunter und
   öffne die Datei.
2. Windows warnt eventuell vor einem unbekannten Herausgeber, denn der Installer ist nicht signiert. Seine Prüfsumme (SHA-256) steht beim
   [Release](https://github.com/Danizzel/Glimmertone/releases/latest).
3. Danach findest du Glimmertone im Startmenü.

Du brauchst Windows 11 mit 64 Bit und eine Grafikkarte, die DirectX 12 und Vulkan kann. Adminrechte sind nicht nötig. Windows 10 ist nicht
getestet.

**Aktualisieren:** Öffne die Einstellungen und drück ganz unten auf „Nach Updates suchen“. Gibt es eine neue Version, lädt „Jetzt
aktualisieren“ den Installer, prüft ihn und öffnet danach die neue Version. Deine Einstellungen bleiben.

**Entfernen:** Windows-Einstellungen, Apps, Glimmertone. Deine Einstellungen bleiben in `%APPDATA%\Glimmertone` liegen, den Ordner kannst
du selbst löschen.

**Vorsicht bei Lichtempfindlichkeit:** Das Bild leuchtet und bewegt sich im Takt der Musik. Wer auf flackerndes Licht empfindlich reagiert,
etwa bei Epilepsie, sollte das Programm nicht benutzen.

## Die Leiste

Bewege die Maus, dann erscheint unten eine Leiste. Damit erreichst du alles ohne Tasten. Ruht die Maus, verschwindet sie
nach ein paar Sekunden wieder, im Vollbild mit dem Mauszeiger.

- **Links:** Cover und Titel, dazu voriger Titel, Pause und nächster Titel. Das läuft über die Mediensteuerung von
  Windows, genau wie die Medientasten auf der Tastatur. Knöpfe, die der Player gerade nicht erlaubt, sind blass.
- **Mitte:** ein Vorschaubild je Modus. Der gewählte hat einen Rahmen in einer Farbe des Covers. Passen in einem schmalen Fenster nicht
  alle hin, schiebst du sie mit dem Mausrad.
- **Rechts:** Farben, Anpassen, Einstellungen, Szene auf den Desktop und Vollbild.

## Tasten und Maus

| Eingabe | Wirkung |
|---|---|
| `1` bis `9` | Wechselt direkt zu Modus 1 bis 9 (7 ist der Partikelstrom, 8 die Klangkugel, 9 sind die Klangfiguren) |
| `Pfeil links` / `Pfeil rechts` | Wechselt zum vorherigen oder nächsten Modus, auch zu den übrigen Szenen |
| `0` | Zeigt das Testbild (mit den Pfeiltasten nicht erreichbar) |
| `F` oder `F11` | Schaltet Vollbild ein oder aus |
| `D` | Legt die Szene durchsichtig auf den Desktop oder holt sie zurück ins Fenster |
| `Esc` | Schließt eine offene Tafel, sonst verlässt es das Vollbild |
| `M` | Öffnet oder schließt die Tafel „Anpassen“ |
| `B` | Schaltet die Beschriftung dauerhaft ein oder aus |
| Maus bewegen | Zeigt die Leiste und Werte unter dem Zeiger |
| Doppelklick aufs Bild | Schaltet Vollbild ein oder aus |
| Linke Maustaste ziehen | Dreht und neigt räumliche Modi (3D-Wasserfall und alle Szenen) |
| Mausrad | Zoomt in räumlichen Modi |

Ohne `B` erscheint die Beschriftung nur kurz nach
dem Start und jedem Moduswechsel.

## Die sechs Messansichten

1. **Spektrum-Ring:** Zeigt die Tonhöhen für links und rechts rund um einen Kern (Bass unten, Höhen oben). Bass bewegt den Kern,
   jeder Bassschlag löst eine Welle aus, je lauter, desto heller, und Höhen streuen Funken.
2. **Spektrogramm:** Zeigt jeden Ton über die Zeit mit hohen Tönen oben (rechts ist jetzt), wobei hellere Stellen
   lauter sind. Tiefe Töne sind erst nach bis zu einer Zehntelsekunde sicher erkannt. Das ist ausgeglichen, ein Schlag steht also
   senkrecht.
3. **3D-Wasserfall:** Zeigt das Spektrum als drehbare Landschaft (vorn ist jetzt), deren Höhe und Farbe die
   Lautstärke angeben.
4. **Stereofeld:** Zeigt, wo zwischen links (blau), Mitte (weiß) und rechts (orange) etwas klingt. Jede Zeile ist eine Tonlage, tiefe
   unten, hohe oben. Ein Hügel steht dort, wo der Klang herkommt: hoch heißt laut, breit heißt, dass er im Stereobild streut.
   Was gerade neu erklingt, leuchtet kurz auf.
5. **Vektorskop:** Ein senkrechter Strich steht für Mono, ein breiteres Bild für Stereo. Jeder Bassschlag löst die Hülle ab und lässt sie
   nach außen laufen. Rot gestreifte Ausschläge zur Seite
   und rote Bögen am Rand warnen, wenn links und rechts insgesamt gegeneinander arbeiten (Gegenphase). Die Bögen oben zeigen den Pegel
   links und rechts.
6. **Wellenform:** Zeigt die Schwingung getrennt für Bass (rot), Mitten (gelb) und Höhen (blau), mit größerem
   Ausschlag bei lauterem Ton.

## Szenen

Sie liegen in der Leiste hinter den Messansichten, die ersten drei auch auf den Tasten 7 bis 9.

Partikelstrom, Klangkugel, Klangfiguren und Feuerwerk zeigen den Klang als Ganzes und nicht nach Bass, Mitten und Höhen sortiert. Jeder
Ton läuft als eigene Welle durch den ganzen Körper: tiefe wölben ihn weit, hohe kräuseln ihn fein. Zusammen ergeben sie ein Muster, das
nur dieser Klang hat, und das langsam mit der Musik fließt. Zufällig ist daran nichts.

- Links Gespieltes bewegt die linke Seite, rechts Gespieltes die rechte.
- Ein Anschlag leuchtet im ersten Bild nach seiner Erkennung auf, so hell, wie er laut ist. In Partikelstrom, Klangkugel und Klangfiguren
  läuft er danach als Welle nach außen: Abstand von der Mitte ist Zeit, du siehst dort den Rhythmus der letzten Sekunde.
- Die Form selbst springt in diesen drei Szenen nicht, sie gleitet in Sekundenbruchteilen zum neuen Klang. Das schont die Augen.
- In denselben drei Szenen formt die Stimme einen Teil des Bildes mit: Singt sie höher, wölbt es sich nach oben, singt sie tiefer, sinkt
  es. Jede Silbe leuchtet kurz auf, in Pausen wird dieser Teil ruhig. Ohne Gesang führt das Instrument mit der deutlichsten Melodie.
  Wie stark, stellst du mit dem Regler „Stimme“ ein, bei 0 ist es aus.
- Hohe Klänge wie Becken, Zupfen und Zischlaute glitzern fein auf den Kämmen. Leise Instrumente gehen neben dem Bass nicht unter.
- Volle Teile sind groß, dicht und hell, ruhige klein, dünn und dunkel, gemessen am jeweiligen Stück.
- Die Farben kommen aus dem Albumcover. Welche davon gerade führt, folgt der Harmonie.
- `B` blendet die Beschriftung ein. Die Maus liest den lautesten Ton auf der jeweiligen Seite ab, im Feuerwerk den Ton der Batterie,
  mit Frequenz, Note und Pegel.

Die Szenen:

- **Partikelstrom:** Rund drei Millionen Staubkörner strömen als weite Scheibe um die Mitte. Der Klang wirft sie in Falten wie ein Tuch,
  Anschläge laufen als Wellen hindurch.
- **Klangkugel:** Ein Planet aus Lichtstaub, dessen Oberfläche mit der Musik schwingt. Wo ein Anschlag ihn trifft, brechen Fontänen aus,
  und eine Welle läuft durch seinen Ring.
- **Klangfiguren:** Eine durchscheinende Blüte aus ineinanderliegenden Hüllen, geformt wie Chladnis Sandfiguren vom Klang selbst. Leise
  Musik schließt sie, volle öffnet sie. Ihr Bauplan folgt über einige Sekunden dem Stück: Dunkle Musik hat wenige große Blätter, helle
  viele kleine, breite Mischungen tief eingeschnittene, und dichter Rhythmus verdreht sie.
- **Feuerwerk:** Am Ufer stehen feste Batterien. Bei jedem Anschlag knallt es sofort darüber, je stärker, desto höher und größer. Jede
  Blüte ist ein Bild des Klangs, der sie ausgelöst hat: Sterne, Schweife, Blätter und Knistern ergeben sich aus ihm. Sehr starke Schläge
  und der Einsatz nach einer ruhigen Stelle feuern ganze Salven. Unten wogt ein Funkenvorhang mit der Musik, darüber schweben
  gehaltene Töne als Lichter, jeder Akkord als eigenes Sternbild. Was in der Mitte gemischt ist, siehst du auf beiden Seiten gleich.
- **Cover aus Licht:** Das Albumcover als Tuch aus Lichtstaub. Jeder Ton leuchtet als feiner Ring, tiefe in der Mitte, hohe am Rand. Wo es
  laut ist, wölbt sich das Tuch nach vorn, und jeder Bassschlag läuft als Welle nach außen. Beim nächsten Stück zerstäubt es und setzt sich
  mit dem neuen Cover wieder zusammen.
  Ohne Cover siehst du eine Schallplatte. Mit einer anderen Palette als „Albumcover" zeigt sie nur die Helligkeit des Bildes.

## Szene auf dem Desktop

Partikelstrom, Klangkugel, Klangfiguren und Cover aus Licht können ohne Hintergrund auf dem Desktop schweben. Du siehst nur das Leuchten,
dahinter dein Hintergrundbild und die Symbole. Das Feuerwerk bleibt im Fenster.

1. Drück `D` oder den Knopf mit dem Monitor in der Leiste. Nach gut einer Sekunde steht die Szene mit einem Rahmen vor den Fenstern.
2. Zieh sie an ihren Platz, am Rand änderst du die Größe. Szene, Farben und Regler wählst du in der Leiste, das Mausrad zoomt.
3. Drück `Esc`, den Haken oder klick irgendwo daneben. Jetzt liegt sie auf dem Desktop: unter allen Fenstern, und Klicks gehen durch
   sie hindurch auf Symbole und Hintergrund.

- **Wieder verschieben:** Klick in der Taskleiste auf Glimmertone, oder starte das Programm einfach noch einmal.
- **Zurück ins Fenster:** Dann `D` oder der Knopf mit dem Fenster.
- **Beenden:** Rechtsklick auf Glimmertone in der Taskleiste, „Fenster schließen“. Beim nächsten Start liegt die Szene wieder dort.
- Ohne Musik ist nichts zu sehen. Texte und Titel erscheinen auf dem Desktop nie.
- Verdecken andere Fenster die Szene ganz, zeichnet das Programm nur noch viermal pro Sekunde und schont so die Grafikkarte, zum Beispiel
  beim Spielen im Vollbild. Sonst läuft sie im Takt des Monitors mit 60 bis etwa 90 Bildern pro Sekunde. Der Prozessor hört weiter zu und
  braucht dafür rund 3 bis 5 % eines Kerns.
- „Desktop anzeigen“ (`Win` + `D`) blendet nur die Fenster aus, die Szene bleibt stehen.
- **Abdunkeln:** Rund um das Licht wird der Hintergrund weich dunkler, damit die Musik auch vor hellen Bildern oder einem Sternenhimmel
  gut zu sehen ist. Dein Bild bleibt überall erkennbar, und wo nichts leuchtet, bleibt es, wie es ist. Wie stark, stellst du mit dem
  Regler „Abdunkeln“ in den Einstellungen ein, solange die Szene auf dem Desktop liegt. Bei 0 ist es aus.

## Stimmung und Reaktion

- **Farben aus dem Cover:** Wo die Farbe nichts Bestimmtes bedeutet, kommt sie vom Albumcover und blendet beim Songwechsel
  weich um. Stereofeld und Wellenform behalten ihre festen Farben, denn dort trägt die Farbe
  eine Aussage. Beides lässt sich je Modus unter „Farben“ ändern.
- **Cover dahinter:** Modi mit freiem Platz zeigen das Cover stark weichgezeichnet im Hintergrund.
- **Ruhig, voll, Einsatz:** Das Programm lernt in den ersten zehn Sekunden, was in diesem Stück ruhig und was voll ist. An
  ruhigen Stellen nimmt sich das Bild zurück, bei vollen greift es weiter aus. Setzt nach einer leisen Strecke alles auf
  einmal ein, gibt es einen Stoß.

## Tafeln und Dateien

- **Anpassen:** Regler des aktuellen Modus. Presets speichern Regler und Palette unter einem Namen. Gleiche Namen werden
  überschrieben; Löschen braucht einen zweiten Klick.
- **Farben:** Jeder Modus hat eine eigene Wahl aus `Albumcover` (ohne buntes Cover gilt `Glut`) oder `Feste Farben`, dazu
  `Glut`, `Eis`, `Aurora` und eigene Paletten. Über „Neue
  Palette hieraus“ baust du eigene Verläufe mit 2 bis 12 Farbstufen und HDR-Leuchtkraft.
- **Einstellungen, Bild und Ablauf:** Glühen, das Cover dahinter (auf dem Desktop stattdessen „Abdunkeln“), bei aktivem Windows-HDR die HDR-Spitzen, dauerhafte Beschriftung, Titel mit
  Cover bei Songwechsel und der automatische Moduswechsel (15 bis 300 Sekunden; jede Bedienung
  startet die Wartezeit neu).
- **Einstellungen, Ton:** Wähle dein Ausgabegerät (oder das Standardgerät). Für Funkkopfhörer verzögert „Versatz“
  (0 bis 500 ms) das Bild, getrennt gespeichert für jedes Gerät. Darunter verschiebst du das Fenster auf einen anderen Monitor.
- **Einstellungen, Programm:** Deine Version und die Suche nach Updates.

Alle Dateien liegen in `%APPDATA%\Glimmertone\`: die Einstellungen in `einstellungen.toml`, Presets im Unterordner
`presets` und eigene Paletten in `paletten`. Ist `einstellungen.toml` kaputt, startet Glimmertone mit
Standardwerten, zeigt den Fehler an und legt eine Sicherung als `einstellungen.kaputt.toml` an. Gelingt die Sicherung
nicht, bleibt die Datei unangetastet, und Änderungen werden bei diesem Start nicht gespeichert. Ist eine Preset-
oder Palettendatei kaputt oder ein Name doppelt, wird sie gemeldet, übersprungen und unverändert liegen gelassen; die übrigen Dateien
funktionieren weiter.

## Exclusive Mode

Belegt ein Player das Ausgabegerät im Exclusive Mode, gibt Windows den Ton nicht weiter, und Glimmertone bleibt dunkel. Schalte
den Exclusive Mode im Player aus, solange du die Visualisierung willst. Damit Windows dabei möglichst nichts umrechnet, stell das
Ausgabegerät in den Windows-Toneinstellungen auf die Rate deiner Musik, meist 44 100 Hz.

## Fehlerhilfe

| Meldung oder Beobachtung | Was tun |
|---|---|
| `„<Gerät>“ ist exklusiv belegt, Windows gibt den Ton dann nicht weiter. Bitte den Exclusive Mode im Player ausschalten` | Schalte den Exclusive Mode in den Einstellungen des Players aus. Das Bild läuft danach von selbst an. |
| `Kein Ausgabegerät gefunden` | Schalte DAC oder Kopfhörer ein und wähle das Gerät in den Einstellungen unter „Ton“. |
| `…\einstellungen.toml ist fehlerhaft: …` | Glimmertone nutzt Standardwerte; deine alte Datei liegt als Sicherung in `einstellungen.kaputt.toml`. |
| Die Szene auf dem Desktop ist nicht zu sehen | Sie liegt unter den Fenstern, und ohne Musik bleibt sie dunkel. Klick in der Taskleiste auf Glimmertone, dann kommt sie nach vorn. |
| `Keine Verbindung zu GitHub: …` | Prüf die Internetverbindung und such noch einmal. Alles andere läuft auch ohne Internet. |
| `Die geladene Datei ist beschädigt oder verändert. Sie wurde verworfen.` | Such noch einmal nach Updates. Bleibt es dabei, melde es bitte auf GitHub. |
| Bild und Ton laufen bei Funkkopfhörern auseinander | In den Einstellungen unter „Ton“ den Regler „Versatz“ hochziehen, bis Bild und Ton zusammenpassen. |

## Was das Programm nicht tut

- **Keine Aufnahme:** Es schreibt keinen Ton auf die Festplatte und hat keinen Export.
- **Kein Internet von allein:** Nur wenn du nach Updates suchst, fragt es bei GitHub nach. GitHub sieht dabei wie bei jedem Aufruf deine
  IP-Adresse, dazu die Version des Programms. Sonst wird nichts gesendet, auch keine Statistik.
- **Kein Eingriff in Player:** Es hört nur den Ton mit, den Windows ausgibt. Titel und Cover liest es lokal aus der Mediensteuerung von
  Windows. Mit Konten, Kopierschutz und Schnittstellen von Musikdiensten hat es nichts zu tun.
- **Keine KI:** Alles ist klassisch gerechnet.

## Selbst bauen

Du brauchst [Rust](https://rustup.rs) ab Version 1.95 mit den Bauwerkzeugen von Visual Studio.

```powershell
cargo build --release
.\target\release\glimmertone.exe
```

`check.ps1` prüft Format, Lint, Tests und Skripte, `release.ps1` baut den Installer. Wie alles zusammenhängt, steht in
[`docs/AUFBAU.md`](docs/AUFBAU.md), worauf es sich stützt, in [`docs/QUELLEN.md`](docs/QUELLEN.md).

## Lizenz

[MIT](LICENSE). Die Lizenzen der eingebauten Bibliotheken liegen nach der Installation neben dem Programm.
