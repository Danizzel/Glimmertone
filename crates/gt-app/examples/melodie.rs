//! Bewertet die Melodie-Erkennung an echten Stimmen mit bekannter Tonhöhe: Ordner mit `Audio/*.wav` (16 Bit, mono, 44,1 kHz) und
//! `Annotations/F0/*_f0.csv`, etwa vocadito (https://zenodo.org/records/5578807, CC BY 4.0). Die Stimme wird im Speicher in das dichte
//! Teststück gemischt, geschrieben wird nichts. `--liste` zeigt jede Aufnahme einzeln, `--allein` lässt die Begleitung weg, `--schnell` nimmt nur
//! jede vierte Aufnahme.

use std::{error::Error, fs, path::Path};

use gt_analysis::{Analyzer, SourceFormat};
use gt_app::Visual;
use gt_signals::{Stereo, produced, produced_melody, produced_with};

const RATE: u32 = 48_000;
/// So lange pendelt sich die Pegelanpassung ein.
const FROM: f64 = 3.0;
const SECONDS: f64 = 22.0;

struct Seen {
    truth: Option<f64>,
    hz: f64,
    clear: f64,
}

#[derive(Default)]
struct Score {
    /// Anteil der gesungenen Zeit, in der die Tonhöhe auf einen Halbton stimmt, und ohne Rücksicht auf die Oktave.
    right: f64,
    class: f64,
    /// Wie wahrscheinlich `clear` beim Singen höher ist als in einer Pause, 0,5 ist geraten.
    voicing: f64,
    /// Sprünge um mehr als vier Halbtöne je gesungener Sekunde, erkannt und wirklich.
    jumps: f64,
    true_jumps: f64,
}

fn read_wav(path: &Path) -> Result<Stereo, Box<dyn Error>> {
    let bytes = fs::read(path)?;
    let at = bytes.windows(4).position(|name| name == b"data").ok_or("kein Ton in der Datei")? + 8;
    let old: Vec<f32> =
        bytes[at..].as_chunks::<2>().0.iter().map(|b| f32::from(i16::from_le_bytes(*b)) / 32_768.0).collect();
    let step = 44_100.0 / f64::from(RATE);
    let count =
        ((old.len() as f64 / step) as usize).saturating_sub(2).min((SECONDS * f64::from(RATE)) as usize);
    let new: Vec<f32> = (0..count)
        .map(|i| {
            let x = i as f64 * step;
            let (at, share) = (x as usize, x.fract() as f32);
            old[at] + (old[at + 1] - old[at]) * share
        })
        .collect();
    Ok(Stereo { rate: RATE, left: new.clone(), right: new })
}

fn read_pitch(path: &Path) -> Result<Vec<(f64, f64)>, Box<dyn Error>> {
    let text = fs::read_to_string(path)?;
    let pair = |line: &str| {
        let (time, hz) = line.split_once(',')?;
        Some((time.trim().parse().ok()?, hz.trim().parse().ok()?))
    };
    Ok(text.lines().filter_map(pair).collect())
}

fn rms(values: &[f32]) -> f32 {
    (values.iter().map(|x| x * x).sum::<f32>() / values.len().max(1) as f32).sqrt()
}

/// Verschiebt das Stück in die Tonart der Stimme: So viele gesungene Töne wie möglich liegen in a-Moll.
fn key_for(pitch: &[(f64, f64)]) -> f64 {
    let fits = |shift: i32| {
        let inside = |hz: f64| {
            let note = (12.0 * (hz / 55.0).log2()).round() as i32 - shift;
            [0, 2, 3, 5, 7, 8, 10].contains(&note.rem_euclid(12))
        };
        pitch.iter().filter(|(_, hz)| *hz > 0.0 && inside(*hz)).count()
    };
    let best = (-5..=6).max_by_key(|shift| fits(*shift)).unwrap_or(0);
    2f64.powf(f64::from(best) / 12.0)
}

fn listen(audio: &Stereo, truth: impl Fn(f64) -> Option<f64>) -> Result<Vec<Seen>, Box<dyn Error>> {
    let samples: Vec<[f32; 2]> = audio.left.iter().zip(&audio.right).map(|(l, r)| [*l, *r]).collect();
    let mut analyzer = Analyzer::new(SourceFormat { rate: RATE, channels: 2, bits: 32 })?;
    let mut visual = Visual::default();
    let mut seen = Vec::new();
    analyzer.push(&samples, 0, |frame| {
        visual.feed(frame);
        visual.advance(frame.hop as f32 / RATE as f32, 0.0);
        let time = frame.sample_pos as f64 / f64::from(RATE);
        if time > FROM {
            let melody = visual.melody;
            seen.push(Seen { truth: truth(time), hz: f64::from(melody.hz), clear: f64::from(melody.clear) });
        }
    });
    Ok(seen)
}

/// `late` ist die erlaubte Verzögerung in Analyseschritten.
fn score(seen: &[Seen], late: usize) -> Score {
    let off = |a: f64, b: f64| 12.0 * (a.max(1.0) / b).log2();
    let pairs: Vec<(f64, &Seen)> =
        seen.iter().zip(&seen[late..]).filter_map(|(a, b)| Some((a.truth?, b))).collect();
    let count = pairs.len().max(1) as f64;
    let share = |good: &dyn Fn(f64) -> bool| {
        pairs.iter().filter(|(truth, seen)| good(off(seen.hz, *truth))).count() as f64 / count
    };
    let mut clear: Vec<(f64, bool)> =
        seen.iter().zip(&seen[late..]).map(|(a, b)| (b.clear, a.truth.is_some())).collect();
    clear.sort_by(|a, b| a.0.total_cmp(&b.0));
    let (mut below, mut wins, mut sung, mut at) = (0.0, 0.0, 0.0, 0);
    while at < clear.len() {
        let same = clear[at..].iter().take_while(|value| value.0 == clear[at].0).count();
        let voiced = clear[at..at + same].iter().filter(|value| value.1).count() as f64;
        let quiet = same as f64 - voiced;
        wins += voiced * (below + 0.5 * quiet);
        (below, sung, at) = (below + quiet, sung + voiced, at + same);
    }
    let seconds = count * 512.0 / f64::from(RATE);
    let jumps = |value: &dyn Fn(&(f64, &Seen)) -> f64| {
        pairs.windows(2).filter(|two| off(value(&two[1]), value(&two[0]).max(1.0)).abs() > 4.0).count() as f64
            / seconds
    };
    Score {
        right: share(&|off| off.abs() < 1.0),
        class: share(&|off| (off - 12.0 * (off / 12.0).round()).abs() < 1.0),
        voicing: wins / (below * sung).max(1.0),
        jumps: jumps(&|pair| pair.1.hz),
        true_jumps: jumps(&|pair| pair.0),
    }
}

/// `clear` beim Singen und in Pausen, die schon seit 120 ms still sind: unteres Viertel, Mitte, oberes Viertel.
fn clarity(runs: &[Vec<Seen>]) -> [[f64; 3]; 2] {
    let (mut sung, mut quiet) = (Vec::new(), Vec::new());
    for last in runs.iter().flat_map(|run| run.windows(12)) {
        if last.iter().all(|seen| seen.truth.is_some()) {
            sung.push(last[11].clear);
        } else if last.iter().all(|seen| seen.truth.is_none()) {
            quiet.push(last[11].clear);
        }
    }
    [sung, quiet].map(|mut values| {
        values.sort_by(f64::total_cmp);
        [1, 2, 3].map(|part| values.get(values.len() * part / 4).copied().unwrap_or(0.0))
    })
}

fn report(name: &str, runs: &[Vec<Seen>]) {
    let mean = |late: usize| {
        let mut sum = Score::default();
        for run in runs {
            let one = score(run, late);
            sum.right += one.right;
            sum.class += one.class;
            sum.voicing += one.voicing;
            sum.jumps += one.jumps;
            sum.true_jumps += one.true_jumps;
        }
        let n = runs.len().max(1) as f64;
        [sum.right, sum.class, sum.voicing, sum.jumps, sum.true_jumps].map(|value| value / n)
    };
    // Erlaubt sind höchstens zehn Schritte, das sind 107 ms.
    let late = (0..=10).max_by(|a, b| mean(*a)[0].total_cmp(&mean(*b)[0])).unwrap_or(0);
    let [right, class, voicing, jumps, true_jumps] = mean(late);
    println!(
        "{name:26} Halbton {:3.0} %  Tonklasse {:3.0} %  Singen/Pause {voicing:.2}  Sprünge {jumps:4.1}/s (wirklich {true_jumps:.1})  {:3.0} ms spät, sofort {:3.0} %",
        100.0 * right,
        100.0 * class,
        late as f64 * 512.0 / f64::from(RATE) * 1e3,
        100.0 * mean(0)[0],
    );
    let [sung, quiet] = clarity(runs);
    println!("{:26} klar beim Singen {sung:.2?}, in Pausen {quiet:.2?} (Viertel, Mitte, drei Viertel)", "");
}

fn main() -> Result<(), Box<dyn Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let has = |name: &str| args.iter().any(|arg| arg == name);
    report("künstlicher Gesang", &[listen(&produced(RATE, SECONDS), produced_melody)?]);
    let Some(folder) = args.iter().find(|arg| !arg.starts_with("--")) else { return Ok(()) };
    let mut files: Vec<_> = fs::read_dir(Path::new(folder).join("Audio"))?
        .filter_map(|entry| Some(entry.ok()?.path()))
        .filter(|path| path.extension().is_some_and(|kind| kind == "wav"))
        .collect();
    files.sort();
    if has("--schnell") {
        files = files.into_iter().step_by(4).collect();
    }
    let band = produced_with(&Stereo::silence(RATE, SECONDS), 1.0);
    // Der Begrenzer im Stück macht alles lauter, die Begleitung davor hat etwa die Hälfte.
    let band = 0.5 * rms(&band.left);
    // Lautstärke der Stimme gegen die ganze Begleitung in dB.
    let levels: &[f32] = if has("--allein") { &[0.0] } else { &[0.0, -5.0] };
    for level in levels {
        let threads: Vec<_> = files
            .iter()
            .map(|path| {
                let (path, level, alone) = (path.clone(), *level, has("--allein"));
                let name = path.file_stem().unwrap_or_default().to_string_lossy().into_owned();
                let pitch = Path::new(folder).join(format!("Annotations/F0/{name}_f0.csv"));
                std::thread::spawn(move || -> Result<(String, Vec<Seen>), String> {
                    let run = || -> Result<Vec<Seen>, Box<dyn Error>> {
                        let pitch = read_pitch(&pitch)?;
                        let mut voice = read_wav(&path)?;
                        let key = key_for(&pitch);
                        let sung: Vec<f32> = voice.left.iter().copied().filter(|x| x.abs() > 0.003).collect();
                        voice.scale(band / rms(&sung).max(1e-4) * 10f32.powf(level / 20.0));
                        let mix = if alone { voice } else { produced_with(&voice, key) };
                        let truth = |time: f64| {
                            let at = pitch.partition_point(|(t, _)| *t < time);
                            pitch.get(at).map(|(_, hz)| *hz).filter(|hz| *hz > 0.0)
                        };
                        listen(&mix, truth)
                    };
                    run().map(|seen| (name, seen)).map_err(|error| error.to_string())
                })
            })
            .collect();
        let mut runs = Vec::new();
        for thread in threads {
            let (name, seen) = thread.join().map_err(|_| "abgestürzt")??;
            if has("--liste") {
                report(&name, std::slice::from_ref(&seen));
            }
            runs.push(seen);
        }
        report(&format!("echte Stimmen, {level:+} dB"), &runs);
    }
    Ok(())
}
