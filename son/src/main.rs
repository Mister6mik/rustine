//! Commande `son`.
//!
//! - `son` relève ce que la carte son sait faire, sans rien changer. Le relevé s'affiche et
//!   reste dans `/data/son.txt`.
//! - `son essai` joue une sonnerie par chaque chemin connu, en disant son numéro.
//! - `son micro` écoute deux secondes par chaque chemin du micro, et dit ce qu'il a entendu.
//! - `son choisir 2` retient le chemin numéro 2 pour tous les sons de Rustine.

use std::{env, fs, io, path::Path, process::ExitCode, thread, time::Duration};

use son::{CHOICE, Microphone, Route, Sound, Speaker, control};

const REPORT: &str = "/data/son.txt";
/// Dossier où le fabricant décrit les chemins du son. Il est ouvert avec le Wi-Fi.
const VENDOR: &str = "/vendor/etc";

/// Volume des essais, sur 10.
const LEVEL: u8 = 7;

fn main() -> ExitCode {
    let words: Vec<String> = env::args().skip(1).collect();
    let words: Vec<&str> = words.iter().map(String::as_str).collect();
    match words.as_slice() {
        [] => describe(),
        ["essai"] => try_all(),
        ["micro"] => hear_all(),
        ["choisir", number] => choose(number),
        _ => {
            eprintln!("Usage : son, son essai, son micro, ou son choisir <numéro>");
            ExitCode::FAILURE
        }
    }
}

/// Joue une sonnerie par chaque chemin.
fn try_all() -> ExitCode {
    let mut heard = false;
    for (index, route) in Route::ALL.iter().enumerate() {
        println!("Essai {} : {}", index + 1, route.name);
        match play(route) {
            Ok(()) => heard = true,
            Err(e) => eprintln!("  {e}"),
        }
        thread::sleep(Duration::from_secs(1));
    }
    if !heard {
        return ExitCode::FAILURE;
    }
    println!("Si un essai s'entend mieux que les autres : son choisir <son numéro>");
    ExitCode::SUCCESS
}

fn play(route: &'static Route) -> io::Result<()> {
    let speaker = Speaker::open(route)?;
    speaker.play(&Sound::Ring.samples(LEVEL))?;
    speaker.finish()
}

/// Écoute par chaque chemin du micro. Rien n'est gardé.
fn hear_all() -> ExitCode {
    println!("Parle ou siffle pendant tout l'essai.");
    for (index, trail) in son::trails().into_iter().enumerate() {
        let name = trail.name.clone();
        let heard = Microphone::open(trail).and_then(|mut microphone| {
            let mut peak = 0;
            // Une centaine de blocs, sans les premiers : l'allumage claque.
            for block in 0..94 {
                let loudest = microphone.hear()?.iter().map(|s| s.unsigned_abs()).max();
                if block > 10 {
                    peak = peak.max(loudest.unwrap_or(0));
                }
            }
            Ok(peak)
        });
        match heard {
            Ok(peak) => println!("Micro {} : {name} : maximum {peak}", index + 1),
            Err(e) => println!("Micro {} : {name} : {e}", index + 1),
        }
    }
    ExitCode::SUCCESS
}

/// Retient un chemin.
fn choose(number: &str) -> ExitCode {
    let Some(route) = Route::numbered(number) else {
        eprintln!("Il y a {} chemins, à partir de 1.", Route::ALL.len());
        return ExitCode::FAILURE;
    };
    if let Err(e) = fs::write(CHOICE, number) {
        eprintln!("{CHOICE} : {e}");
        return ExitCode::FAILURE;
    }
    println!("Retenu : {}", route.name);
    ExitCode::SUCCESS
}

fn describe() -> ExitCode {
    let mut report = Vec::new();
    for file in ["/proc/asound/cards", "/proc/asound/pcm"] {
        report.push(format!("--- {file}"));
        report.push(fs::read_to_string(file).unwrap_or_else(|e| e.to_string()));
    }
    let mut devices = names(Path::new("/dev/snd"));
    report.push(format!("--- /dev/snd : {}", devices.join(" ")));
    devices.retain(|name| name.starts_with("controlC"));
    for name in &devices {
        report.push(format!("--- {name}"));
        match control::all(&Path::new("/dev/snd").join(name)) {
            Ok(controls) => report.extend(controls.iter().map(control::Control::line)),
            Err(e) => report.push(e.to_string()),
        }
    }
    let mut files = names(Path::new(VENDOR));
    files.retain(|name| {
        let name = name.to_lowercase();
        name.contains("audio") || name.contains("mixer")
    });
    report.push(format!("--- {VENDOR} : {}", files.join(" ")));
    for name in files.iter().filter(|name| name.contains("device")) {
        let text = fs::read_to_string(Path::new(VENDOR).join(name)).unwrap_or_default();
        report.extend(speaker(&text));
    }
    let report = report.join("\n");
    println!("{report}");
    if let Err(e) = fs::write(REPORT, report) {
        eprintln!("{REPORT} : {e}");
    }
    if devices.is_empty() {
        eprintln!("Aucune carte son.");
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}

/// Noms des fichiers d'un dossier, dans l'ordre.
fn names(folder: &Path) -> Vec<String> {
    let entries = fs::read_dir(folder).into_iter().flatten().flatten();
    let mut names: Vec<_> = entries
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

/// Les chemins d'une description du fabricant : en entier ceux du haut-parleur, le nom
/// seul pour les autres.
fn speaker(text: &str) -> Vec<String> {
    let mut wanted = false;
    let mut lines = Vec::new();
    for line in text.lines().map(str::trim) {
        if line.starts_with("<path") {
            let name = line.to_lowercase();
            wanted = name.contains("speaker") || name.contains("init");
            lines.push(line.to_owned());
        } else if wanted && line.starts_with("<kctl") {
            lines.push(format!("  {line}"));
        }
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_speaker_is_detailed() {
        let text = r#"<path name="speaker_output" value="turnon">
            <kctl name="Ampli" value="On" />
        </path>
        <path name="receiver_output" value="turnon">
            <kctl name="Autre" value="On" />"#;
        let lines = speaker(text);
        assert_eq!(lines.len(), 3);
        assert!(lines.get(1).is_some_and(|line| line.contains("Ampli")));
    }
}
