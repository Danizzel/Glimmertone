// Ohne Konsolenfenster, außer in der Entwicklung.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

const HELP: &str = "\
glimmertone [Optionen]
  --geraet <name>   nur für diesen Start dieses Ausgabegerät mithören
  --selbsttest      Fenster auf allen Monitoren prüfen und Bildrate messen
  --dauertest <min> so lange im Zeitraffer bedienen, für dauertest.ps1";

fn main() {
    if let Err(message) = options(std::env::args().skip(1)).and_then(gt_app::run) {
        eprintln!("{message}");
        std::process::exit(1);
    }
}

fn options(mut args: impl Iterator<Item = String>) -> Result<gt_app::Options, String> {
    let mut options = gt_app::Options::default();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--selbsttest" => options.self_test = true,
            "--dauertest" => {
                let minutes = args.next().and_then(|minutes| minutes.parse().ok());
                options.endurance = Some(minutes.filter(|m: &f32| *m > 0.0).ok_or(HELP)?);
            }
            "--geraet" => options.device = Some(args.next().ok_or(HELP)?),
            _ => return Err(HELP.into()),
        }
    }
    Ok(options)
}
