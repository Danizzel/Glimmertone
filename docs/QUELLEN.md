# Quellen

Worauf sich Analyse, Bild und Technik stützen. „Geprüft" heißt: Textstelle an der Quelle nachgelesen. „Kurzfassung" heißt: nur den Abstract.

## Windows-Ton
- [WASAPI-Loopback](https://learn.microsoft.com/en-us/windows/win32/coreaudio/loopback-recording) (geprüft) geht nur im Shared Mode.

## Gestaltung
- Hochwertig wirken: wenige Farben, dunkler Hintergrund, sparsames Glühen, schneller Anstieg und langsames Ausklingen.

## Ton sichtbar machen
**Welche Größe wofür**
- Lautheit: Helligkeit passt am besten, dann Größe ([2022](https://doi.org/10.1163/22134808-bja10079), geprüft). Genau ablesen lassen sich aber nur
  Lage und Länge, nicht Winkel oder Fläche ([Heer und Bostock 2010](https://homes.cs.washington.edu/~jheer/files/2010-MTurk-CHI.pdf), geprüft).
  Szenen dürfen also leuchten, Messansichten brauchen eine Achse.
- Tonhöhe: Höhe im Bild. Alle 64 Versuchspersonen bewegten sich mit dem Ton nach oben
  ([2014](https://www.frontiersin.org/articles/10.3389/fpsyg.2014.00789/full), geprüft).
- Klangfarbe: weich wirkt rund, rau wirkt zackig ([2014](https://www.frontiersin.org/articles/10.3389/fnhum.2014.00352/full), geprüft).
- Anschlag: Nur ein plötzlicher Lichtwechsel verschmilzt mit dem Ton, ein Übergang von 266 ms nicht
  ([2010](https://journals.plos.org/plosone/article?id=10.1371/journal.pone.0010664), geprüft). Blitzen ist über 2 Hz schwer zu folgen, einer Bewegung
  leicht ([2012](https://sccn.ucsd.edu/~jiversen/pdfs/hove_etal_2012.pdf), geprüft). Das stützt „Licht sofort, Form fließend" (`docs/AUFBAU.md`).

**Zeit**
- Es fällt auf, wenn der Ton 45 ms zu früh oder 125 ms zu spät kommt
  ([ITU-R BT.1359-1](https://www.itu.int/dms_pubrec/itu-r/rec/bt/R-REC-BT.1359-1-199811-I!!PDF-E.pdf), geprüft). Die EBU erlaubt 40 und 60 ms
  ([R 37](https://tech.ebu.ch/files/live/sites/tech/files/shared/r/r037.pdf), geprüft). Beim Schlagzeug verträgt das Auge nur rund 25 ms Rückstand
  ([2009](https://vbn.aau.dk/ws/files/65338241/PetriniDahlRocchessoWaadelandAvanziniPucePollick09_ExpBrRes.pdf), geprüft).
- Nach einem Modell steigt die gehörte Lautheit in 22 ms und fällt in 50 ms, über längere Zeit in 100 ms und 2 s
  ([2016](https://doi.org/10.1177/2331216516682698), geprüft).

**Helligkeit und Farbe**
- 10 dB mehr klingen doppelt so laut. Damit es doppelt so hell aussieht, braucht eine Fläche achtmal, ein Lichtpunkt viermal so viel Licht. Gerechnet
  aus den Exponenten 1/3 und 1/2 ([1973](https://opg.optica.org/abstract.cfm?URI=josa-63-8-913), Kurzfassung). Achsen bleiben linear in dB.
- Ein Verlauf soll gleichmäßig heller werden (L* 10 bis 95) und nur ganz oben weiß sein. Ungleichmäßige Stellen können ein Zehntel des Wertebereichs verstecken
  ([Kovesi 2015](https://arxiv.org/abs/1509.03700), geprüft). Gerechnet sind das 11 bis 15 unterscheidbare Stufen, also 4 bis 5 dB je Stufe.

**Ruhe**
- Höchstens drei Blitze je Sekunde. Als Blitz zählt ein Wechsel um 10 % der vollen Helligkeit auf mehr als einem Viertel eines 10°-Ausschnitts
  ([WCAG 2.3.1](https://www.w3.org/WAI/WCAG22/Understanding/three-flashes-or-below-threshold.html),
  [ITU-R BT.1702-3](https://www.itu.int/dms_pubrec/itu-r/rec/bt/R-REC-BT.1702-3-202311-I!!PDF-E.pdf), beide geprüft). `tests/comfort.rs` prüft strenger.
- Neben einer Aufgabe lenkt wandernde Bewegung am meisten ab, dann Zoomen, Blinken am wenigsten
  ([2003](https://www.interruptions.net/literature/Bartram-IJHCS03.pdf), geprüft). Darum bleibt die Szene auf dem Desktop an ihrem Platz.

**Was Zuschauer bewerten**
- Am stärksten wirkt, dass Bild und Ton gleichzeitig sind (62 Personen, [2025](https://www.frontiersin.org/articles/10.3389/frvir.2025.1552321/full), geprüft).
  Bilder, die auf den Ton reagieren, bekamen 7,1 und 6,8 von 10 Punkten, andere 4,5. Erwartet wird, dass jedes Teil der Musik folgt
  (34 Personen, [2021](https://arxiv.org/abs/2106.10134), geprüft).
- Nicht gefunden: Versuche zu Anstiegs- und Abklingzeiten in Visualizern und zu stundenlangem Betrieb.

## Töne genau und schnell
- Trennen und schnell sein widersprechen sich. Eigene Rechnung: Ein Fenster, das bei 55 Hz Halbtöne trennt, zeigt einen Ton frühestens nach etwa
  128 ms. Das Programm schafft 99 ms, weil es nach dem Fenster noch schärft (`docs/AUFBAU.md`).
- Die Idee dafür stammt aus dem Reassignment: Der Schwerpunkt verrät, welcher Ton wirklich klingt
  ([Flandrin u. a.](https://perso.ens-lyon.fr/patrick.flandrin/0003889.pdf), geprüft).
- Verworfen: Hann-Fenster minimalphasig machen bringt nichts ([2016](https://arxiv.org/abs/1606.09047), geprüft). Eine
  [fensterlose DFT](https://arxiv.org/abs/2410.07982) (geprüft) verlor in einer Simulation ein Viertel der kräftigen Töne einer dichten Mischung.
- Die Höhe im Spektrum folgt keiner Hörkurve. Bis 1 kHz hebt das Programm 1,5 dB je Oktave an, darüber 3 dB. Das nutzt das Bild gleichmäßig aus,
  zeigt aber 50 Hz rund 15 dB stärker, als man es hört (gerechnet mit
  [ISO 226](https://cdn.standards.iteh.ai/samples/83117/7d18fe0f9ae04beaa6f5567980201e7f/ISO-PRF-226.pdf), Vorschau geprüft).
- Ideen für später: [SuperFlux](http://phenicx.upf.edu/system/files/publications/Boeck_DAFx-13.pdf) (geprüft) meldet bei Vibrato weniger falsche Anschläge.

## Lichtstaub
- Ein Korn darf in ein einziges zufällig gewähltes Pixel fallen, im Mittel stimmt das Bild ([2024](https://arxiv.org/abs/2407.06107), geprüft).
- Liegen Punkte im Speicher so wie im Bild, geht das Zählen doppelt so schnell, gemessen auf derselben Grafikkarte: 0,52 statt 1,12 ms für 4 Millionen
  Punkte ([Schütz 2021](https://arxiv.org/abs/2104.07526), geprüft). Hier bestätigt.
- Gleichmäßiger als Zufall verteilt die [R2-Folge](https://docs.rs/roberts-sequence/0.1.0/src/roberts_sequence/lib.rs.html) (geprüft).
- [flam3](https://github.com/scottdraves/flam3) steht unter GPL: Formeln ja, Code nein.
- Ideen für später: Körner je nach Dichte weichzeichnen ([flam3-Wiki](https://github.com/scottdraves/flam3/wiki/Density-Estimation), geprüft), ein grobes
  3D-Gitter für Schatten im Staub ([NVIDIA 2013](https://d29g4g2dyqv443.cloudfront.net/sites/default/files/akamai/gamedev%2Fdocs%2FBAVOIL_ParticleShadowsAndCacheEfficientPost.pdf), geprüft).

## Licht auf dem Desktop
- Ziel für Grafik ist ein Kontrast von 3:1 ([WCAG 1.4.11](https://www.w3.org/WAI/WCAG22/Understanding/non-text-contrast.html), geprüft).
- Ein Bild dahinter bleibt erkennbar, solange mindestens 10 bis 20 % davon durchkommen
  ([Harrison 1995](https://www.interruptions.net/literature/Harrison-CHI95-p317-harrison.html), geprüft).
- Windows kann ein Fenster nur darüberlegen, umkehren oder das Dunklere nehmen, Licht addieren geht nicht
  ([Microsoft](https://learn.microsoft.com/en-us/windows/win32/api/dcomptypes/ne-dcomptypes-dcomposition_composite_mode), geprüft). Rosa Licht wirkt auf
  hellem Grund darum wie Farbe. Abdunkeln hilft: [Apple](https://developer.apple.com/design/human-interface-guidelines/materials.md) nimmt 35 % Schwarz,
  [Material](https://m1.material.io/style/imagery.html) 20 bis 40 % mit langem Verlauf (beide geprüft).
- Mit HDR mischt Windows linear ([Microsoft](https://learn.microsoft.com/en-us/windows/win32/direct3darticles/high-dynamic-range), geprüft).
- Dass ein Fenster verdeckt ist, meldet Windows bei dieser Art der Ausgabe nie ([Microsoft](https://learn.microsoft.com/en-us/windows/win32/direct3ddxgi/dxgi-status),
  geprüft). Das Programm prüft es selbst.
- Bewusst nicht gebaut: Bildschirm aufnehmen, und die Stärke am Hintergrundbild ausrichten. Animierte Hintergründe malen darüber, dann passte es
  nicht ([Beispiel](https://steamcommunity.com/app/431960/discussions/0/1697221160916833027), geprüft). Es gibt einen Regler.

## wgpu 30 und die Grafikkarte
- Ein Uniform-Puffer ist nur schnell, wenn alle dieselbe Stelle lesen, sonst Textur oder Speicherpuffer
  ([NVIDIA](https://developer.nvidia.com/blog/advanced-api-performance-shaders), geprüft). Hier gemessen: Das war die halbe Zeit des Staubs.
- Im Quelltext von wgpu 30.0.2 gelesen: DX12 übersetzt mit FXC, solange keine `dxcompiler.dll` da ist. Einen Zwischenspeicher für fertige Pipelines gibt es
  nur unter Vulkan. DXC darf nicht aus mehreren Threads zugleich laufen ([Microsoft](https://github.com/microsoft/DirectXShaderCompiler/wiki/Using-dxc.exe-and-dxcompiler.dll), geprüft).
- Ohne messbaren Einfluss auf die Zeit je Bild: DXC statt FXC, abgeschaltete Laufzeitprüfungen (`ShaderRuntimeChecks`), `MemoryHints`.
