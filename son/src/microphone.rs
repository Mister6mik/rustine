//! Le micro : quels interrupteurs l'allument, et le fil qui l'écoute.
//!
//! Le fabricant décrit ce chemin dans un fichier du téléphone, que Rustine lit s'il est là. Il
//! ne dit pas comment le micro est alimenté : plusieurs chemins sont donc connus.

use std::{
    fs::{self, File},
    io::{self, Write},
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::Duration,
};

use crate::{
    control::Mixer,
    pcm::{CHANNELS, Input, PERIOD},
    speaker::MIXER,
};

const INPUT: &str = "/dev/snd/pcmC0D1c";
/// Description des chemins par le fabricant. Elle est lisible une fois le Wi-Fi allumé.
const VENDOR: &str = "/vendor/etc/audio_device.xml";
/// Les chemins du fabricant pour le micro du bas, le premier trouvé est le bon.
const WANTED: [&str; 2] = ["builtin_Mic_SingleMic", "builtin_Mic_Mic1"];
/// Numéro du chemin retenu, à partir de 1. Sans ce fichier, c'est le premier.
const CHOICE: &str = "/data/micro";
/// Ce que le micro entend dans une pièce calme ne descend jamais aussi bas s'il est bien
/// branché.
const DEAF: u16 = 12;

/// Un réglage, et ce qu'il doit valoir.
type Step = (String, String);

/// Un chemin depuis le micro.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Trail {
    /// Ce qui le distingue, en quelques mots.
    pub name: String,
    steps: Vec<Step>,
}

/// Comment le micro est alimenté, et l'entrée de la puce où il est branché.
const KINDS: [(&str, &str, &str); 4] = [
    ("entrée 1", "ACCMODE", "IN_ADC1"),
    ("entrée 1, courant continu", "DCCMODE", "IN_ADC1"),
    ("entrée 2", "ACCMODE", "IN_ADC2"),
    ("entrée 2, courant continu", "DCCMODE", "IN_ADC2"),
];

fn step(name: &str, value: &str) -> Step {
    (name.to_owned(), value.to_owned())
}

/// Tous les chemins, du plus probable au moins probable.
fn paths(vendor: &str) -> Vec<Trail> {
    let told = WANTED.iter().find_map(|name| described(vendor, name));
    let mut paths = Vec::new();
    for (name, mode, input) in KINDS {
        let power = step("Audio_MIC1_Mode_Select", mode);
        if let Some(told) = &told
            && input == "IN_ADC1"
        {
            let mut steps = vec![power.clone()];
            steps.extend(told.iter().cloned());
            paths.push(Trail {
                name: format!("{name}, d'après le fabricant"),
                steps,
            });
        }
        paths.push(Trail {
            name: name.to_owned(),
            steps: vec![
                power,
                step("Audio_MicSource1_Setting", "ADC1"),
                step("Audio_ADC_1_Switch", "On"),
                step("Audio_Preamp1_Switch", input),
                step("Audio_ADC_1_Sel", "Preamp"),
            ],
        });
    }
    // Les deux du fabricant d'abord.
    paths.sort_by_key(|path| !path.name.ends_with("fabricant"));
    paths
}

/// Les réglages d'un chemin du fabricant. `None` s'il n'y est pas, ou s'il est vide.
fn described(text: &str, wanted: &str) -> Option<Vec<Step>> {
    let value = |line: &str, name: &str| {
        let (_, rest) = line.split_once(&format!("{name}=\""))?;
        Some(rest.split_once('"')?.0.to_owned())
    };
    let mut lines = text.lines().map(str::trim);
    lines.find(|line| {
        line.starts_with("<path")
            && value(line, "name").as_deref() == Some(wanted)
            && value(line, "value").as_deref() == Some("turnon")
    })?;
    let steps: Vec<_> = lines
        .take_while(|line| !line.starts_with("</path"))
        .filter_map(|line| Some((value(line, "name")?, value(line, "value")?)))
        .collect();
    (!steps.is_empty()).then_some(steps)
}

/// Les chemins de ce téléphone.
#[must_use]
pub fn trails() -> Vec<Trail> {
    paths(&fs::read_to_string(VENDOR).unwrap_or_default())
}

/// Le rang du chemin retenu parmi `count`.
fn chosen(count: usize) -> usize {
    let text = fs::read_to_string(CHOICE).unwrap_or_default();
    let number = text.trim().parse::<usize>().unwrap_or(1);
    number.clamp(1, count.max(1)) - 1
}

/// Retient le chemin suivant, et revient au premier après le dernier. Renvoie son nom.
///
/// # Errors
///
/// Si le choix ne peut pas être gardé.
pub fn try_next() -> io::Result<String> {
    let paths = trails();
    let next = (chosen(paths.len()) + 1) % paths.len().max(1);
    fs::write(CHOICE, (next + 1).to_string())?;
    Ok(paths.get(next).map_or_else(String::new, |p| p.name.clone()))
}

/// Le micro allumé. Il s'éteint quand on l'oublie.
pub struct Microphone {
    input: Input,
    mixer: Mixer,
    path: Trail,
    /// Énergie récente de chaque voie : un seul micro n'en remplit qu'une.
    energies: [f32; CHANNELS],
    louder: usize,
    filter: Filter,
}

impl Microphone {
    /// Allume le micro par ce chemin.
    ///
    /// # Errors
    ///
    /// Si la carte son est absente, occupée, ou refuse un réglage.
    pub fn open(path: Trail) -> io::Result<Self> {
        let mixer = Mixer::open(Path::new(MIXER))?;
        // Un refus du micro ne se voit que dans le Journal : il doit dire d'où il vient.
        let told = |e: io::Error| io::Error::new(e.kind(), format!("entree son : {e}"));
        let input = Input::open(Path::new(INPUT)).map_err(told)?;
        let microphone = Self {
            input,
            mixer,
            path,
            energies: [0.0; CHANNELS],
            louder: 0,
            filter: Filter::default(),
        };
        microphone.turn_off();
        microphone.mixer.choose("Audio_PGA1_Setting", "24Db")?;
        microphone.mixer.choose("Audio_PGA2_Setting", "24Db")?;
        for (name, value) in &microphone.path.steps {
            let told = |e: io::Error| io::Error::new(e.kind(), format!("{name} = {value} : {e}"));
            microphone.mixer.choose(name, value).map_err(told)?;
        }
        Ok(microphone)
    }

    fn turn_off(&self) {
        for (name, value) in self.path.steps.iter().rev() {
            let off = match value.as_str() {
                "On" => "Off",
                value if value.starts_with("IN_ADC") => "OPEN",
                _ => continue,
            };
            // Un interrupteur qui refuse n'empêche pas d'éteindre les autres.
            let _ = self.mixer.choose(name, off);
        }
    }

    /// Écoute un bloc, sur une seule voie. Attend qu'il soit plein.
    ///
    /// # Errors
    ///
    /// Si la carte s'arrête.
    pub fn hear(&mut self) -> io::Result<[i16; PERIOD]> {
        let mut block = [0; PERIOD * CHANNELS];
        self.input.read(&mut block)?;
        let (frames, _) = block.as_chunks::<CHANNELS>();
        for (channel, energy) in self.energies.iter_mut().enumerate() {
            let samples = frames.iter().filter_map(|frame| frame.get(channel));
            let now: f32 = samples.map(|s| f32::from(*s) * f32::from(*s)).sum();
            *energy = *energy * 0.9 + now;
        }
        // Une voie ne remplace l'autre que si elle est nettement plus forte.
        let energy = |channel: usize| self.energies.get(channel).copied().unwrap_or(0.0);
        let other = 1 - self.louder;
        if energy(other) > energy(self.louder) * 4.0 {
            self.louder = other;
        }
        let mut heard = [0; PERIOD];
        for (place, frame) in heard.iter_mut().zip(frames) {
            let sample = frame.get(self.louder).copied().unwrap_or(0);
            *place = self.filter.pass(sample);
        }
        Ok(heard)
    }
}

impl Drop for Microphone {
    fn drop(&mut self) {
        self.turn_off();
    }
}

/// Retire ce qui est plus grave que toute voix, et le décalage que laisse la puce.
#[derive(Debug, Default)]
struct Filter {
    before: f32,
    out: f32,
}

impl Filter {
    fn pass(&mut self, sample: i16) -> i16 {
        let sample = f32::from(sample);
        // Coupe vers 60 Hz à 48 000 trames par seconde.
        self.out = 0.992 * (self.out + sample - self.before);
        self.before = sample;
        #[allow(clippy::cast_possible_truncation, reason = "`as` borne la valeur")]
        let out = self.out.round() as i16;
        out
    }
}

/// Le fil qui écoute le micro pour une appli. Il s'arrête quand on l'oublie.
#[derive(Debug)]
pub struct Ear {
    stop: Arc<AtomicBool>,
    over: Arc<AtomicBool>,
}

impl Ear {
    /// Écoute, et écrit dans ce tuyau 48 000 échantillons de 16 bits par seconde. Il doit être
    /// en écriture immédiate (`O_NONBLOCK`) : ce que l'appli ne lit pas est perdu. `report`
    /// reçoit ce qu'il y a à dire à la fin.
    ///
    /// # Errors
    ///
    /// Si le fil ne démarre pas.
    pub fn start(pipe: File, report: impl Fn(&str) + Send + 'static) -> io::Result<Self> {
        let stop = Arc::new(AtomicBool::new(false));
        let stopped = Arc::clone(&stop);
        let over = Arc::new(AtomicBool::new(false));
        let finished = Arc::clone(&over);
        thread::Builder::new()
            .name("micro".to_owned())
            .spawn(move || {
                let paths = trails();
                let number = chosen(paths.len());
                let Some(path) = paths.into_iter().nth(number) else {
                    return;
                };
                let name = format!("micro {} ({})", number + 1, path.name);
                match listen(&path, pipe, &stopped) {
                    Ok(peak) if peak < DEAF => report(&format!("{name} : rien entendu")),
                    Ok(peak) => report(&format!("{name} : maximum {peak}")),
                    Err(e) => report(&format!("{name} : {e}")),
                }
                finished.store(true, Ordering::Relaxed);
            })?;
        Ok(Self { stop, over })
    }

    /// Vrai si elle s'est arrêtée toute seule : la carte a refusé, ou l'appli est partie.
    #[must_use]
    pub fn is_over(&self) -> bool {
        self.over.load(Ordering::Relaxed)
    }
}

impl Drop for Ear {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

/// Écoute jusqu'à l'arrêt, et renvoie l'échantillon le plus fort.
fn listen(path: &Trail, mut pipe: File, stop: &AtomicBool) -> io::Result<u16> {
    // L'écoute d'avant peut tenir la carte encore un instant.
    let mut tries = 0;
    let mut microphone = loop {
        match Microphone::open(path.clone()) {
            Err(e) if e.kind() == io::ErrorKind::ResourceBusy && tries < 20 => {
                tries += 1;
                thread::sleep(Duration::from_millis(50));
            }
            opened => break opened?,
        }
    };
    let mut peak = 0;
    let mut first = true;
    while !stop.load(Ordering::Relaxed) {
        let block = microphone.hear()?;
        // Le premier bloc contient le claquement de l'allumage.
        if std::mem::take(&mut first) {
            continue;
        }
        let loudest = block.iter().map(|s| s.unsigned_abs()).max();
        peak = peak.max(loudest.unwrap_or(0));
        let bytes: Vec<u8> = block.iter().flat_map(|s| s.to_le_bytes()).collect();
        // Un bloc est plus petit que PIPE_BUF : il est écrit entier, ou pas du tout.
        match pipe.write(&bytes) {
            Ok(_) => {}
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => {}
            // L'appli est partie.
            Err(_) => break,
        }
    }
    Ok(peak)
}

const _: () = assert!(PERIOD * 2 <= 4096);

#[cfg(test)]
mod tests {
    use super::*;

    const TOLD: &str = r#"<path name="builtin_Mic_Mic1" value="turnoff">
            <kctl name="Audio_ADC_1_Switch" value="Off" />
        </path>
        <path name="builtin_Mic_Mic1" value="turnon">
            <kctl name="Un" value="On" />
            <kctl name="Deux" value="IN_ADC1" />
        </path>"#;

    #[test]
    fn the_maker_is_believed_first() {
        let paths = paths(TOLD);
        assert_eq!(paths.len(), 6);
        let first = paths.first().map(|path| path.steps.clone());
        let expected = [
            ("Audio_MIC1_Mode_Select", "ACCMODE"),
            ("Un", "On"),
            ("Deux", "IN_ADC1"),
        ];
        assert_eq!(first, Some(expected.map(|(a, b)| step(a, b)).to_vec()));
        assert_eq!(super::paths("").len(), 4);
        let empty = "<path name=\"builtin_Mic_Mic1\" value=\"turnon\">\n</path>";
        assert_eq!(described(empty, "builtin_Mic_Mic1"), None);
    }

    #[test]
    fn the_filter_keeps_voices_and_drops_the_offset() {
        let mut filter = Filter::default();
        let constant: Vec<_> = (0..4800).map(|_| filter.pass(5000)).collect();
        assert_eq!(constant.last(), Some(&0));
        let mut filter = Filter::default();
        let wave = (0_u16..4800).map(|n| (f32::from(n) * 0.06).sin() * 8000.0);
        #[allow(clippy::cast_possible_truncation)]
        let loudest = wave.map(|s| filter.pass(s as i16)).max();
        assert!(loudest > Some(7500), "{loudest:?}");
    }
}
