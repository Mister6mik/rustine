//! Commande `son` : relève ce que la carte son sait faire, sans rien changer.
//!
//! Le relevé s'affiche et reste dans `/data/son.txt`. Il sert à trouver comment allumer le
//! haut-parleur : chaque téléphone a ses propres interrupteurs.

mod control;

use std::{fs, path::Path, process::ExitCode};

const REPORT: &str = "/data/son.txt";
/// Dossier où le fabricant décrit les chemins du son. Il est ouvert avec le Wi-Fi.
const VENDOR: &str = "/vendor/etc";

fn main() -> ExitCode {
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
