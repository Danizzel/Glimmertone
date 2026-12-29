# Glimmertone

Audio-Visualizer für Windows 11 in Rust und wgpu. Sechs Messansichten und fünf Szenen, die Musik ablesbar machen.

## Wo steht was
- `README.md`: Anleitung für Nutzer (Installation, Tasten, Modi, Meldungen). Sie beschreibt nur, was das Programm heute kann.
- `docs/AUFBAU.md`: Aufbau, Datengrenze, Modi, Entscheidungen und Messwerte
- `docs/QUELLEN.md`: worauf sich Analyse, Bild und Technik stützen
- `docs/logo/`: Logo und `logo.py`, das es samt Programmsymbol erzeugt
- `check.ps1`: Format, Lint, Tests, Skripte. `dauertest.ps1`: Speicher und Handles im Zeitraffer (braucht den Release-Bau).
  `target/release/glimmertone.exe --selbsttest`: Bildrate je Monitor, Tasten und Wechsel auf den Desktop im echten Fenster
- `release.ps1`: Installer bauen und veröffentlichen. `lizenzen.ps1`: Lizenztexte der Bibliotheken sammeln

## Feste Regeln
1. **Dieses Repo ist öffentlich.** Keine persönlichen Daten, keine Pfade oder Geräte einzelner PCs, keine fremden Cover oder Musik. Beads bleibt
   lokal (`dolt.local-only`).
2. **Ins Internet nur auf Knopfdruck.** Allein `app/update.rs` greift aufs Netz zu, und nur, wenn jemand nach Updates sucht. Keine Statistik,
   keine Suche im Hintergrund.
3. **Keine Aufnahme.** Kein Audio auf die Platte, kein Export, auch nicht „nur zum Testen". Tests nutzen selbst erzeugte Signale.
   Rohes Audio bleibt im Aufnahme-Thread, weiter gehen nur Merkmale. Grenzwerte stehen in `docs/AUFBAU.md` und sind durch Tests abgesichert.
4. **Nicht in Player eingreifen.** Der Ton kommt nur über den Windows-Loopback. Kein Hook, keine DLL, keine fremden Programmordner, kein DRM,
   keine Tokens, keine Schnittstellen von Musikdiensten. Kein neuronales Netz und keine KI im Programm: Musikdienste verbieten, ihre Inhalte in
   solche Modelle einzuspeisen.
5. **Nichts umgehen, nichts tarnen.** Blockieren ein Player, Windows oder ein Virenscanner etwas, wird es gemeldet und nicht umgangen.
6. **Das Bild zeigt nur die Musik.** Keine Maus als Kraft im Bild und keine Effekte ohne Anlass in der Musik. Ablesen, Drehen und Zoomen
   mit der Maus sind in Ordnung.
   Partikelstrom, Klangkugel, Klangfiguren und Feuerwerk trennen nicht nach Bass, Mitten und Höhen: Jeder Ton ist eine Welle durch den ganzen
   Körper, jeder Klang hat sein eigenes Muster, nichts ist Zufall. In den ersten drei kommt Licht sofort, die Form aber fließt und springt nie
   (`src/sound.rs`, `tests/shapes.rs`, `tests/comfort.rs`). Die führende Melodie hebt und senkt dort einen Teil der Form (`src/melody.rs`,
   `tests/voice.rs`).
7. **Fremder Code** kommt nur mit Lizenz ins Projekt, die zu MIT passt, und mit Hinweis. Aus GPL-Projekten höchstens Formeln.

## Technik
- Rust-Workspace, wgpu 30 (nicht 31, solange egui-wgpu wgpu 30 verlangt), Oberfläche auf Deutsch.
- `FeatureFrame` hat genau eine Definition in `gt-core`. Schreiber und Leser dürfen nie verschiedene Layouts nutzen.
- Im Audio-Thread nur kopieren: keine Speicheranforderung, keine Sperren, kein Log.
- Tests im Exclusive Mode laufen nur mit dem eigenen Testplayer.
- Tests, die Fenster öffnen (`--selbsttest`, `dauertest.ps1`), startet ein Agent erst, wenn 10 Minuten lang niemand Maus oder Tastatur benutzt hat.
- Sichtbare Änderungen immer mit Bildern und einem kurzen stummen Clip zeigen (`cargo run --release -p gt-tools --bin bild -- --hilfe`).

## Neue Version
Nur, wenn es jemand ausdrücklich möchte: `version` in `Cargo.toml` erhöhen, `check.ps1`, committen und hochladen, dann
`release.ps1 -Veroeffentlichen -Neues <Markdown-Datei>`. Der Installer muss `Glimmertone-Setup.exe` heißen und das Release darf keine
Vorabversion sein, sonst findet ihn der Update-Knopf nicht. Danach `cargo test -p gt-app --lib -- --ignored github`.
