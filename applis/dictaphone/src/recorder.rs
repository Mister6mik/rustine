//! Ce que le micro entend, dans un fil à part : il s'écrit même écran éteint.

use std::{
    io,
    path::Path,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    thread,
    time::Instant,
};

use appli::audio::Input;
use nix::sys::statvfs::statvfs;

use crate::tape::{RATE, Writer};

/// Échantillons lus d'un coup, à 48 000 par seconde.
const BLOCK: usize = 1024;
/// Blocs résumés par un trait : 85 millisecondes.
const STROKE: usize = 4;
/// Secondes entre deux traits.
pub const PACE: f32 = 4096.0 / 48_000.0;
/// Traits gardés : ceux que l'écran peut montrer, et un de plus.
pub const STROKES: usize = 27;
/// Un enregistrement oublié s'arrête après trois heures.
const LONGEST: u64 = 3 * 3600 * RATE as u64;
/// Place laissée au reste du téléphone.
const SPARE: u64 = 200 << 20;

/// Pourquoi l'enregistrement s'est arrêté tout seul.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum End {
    Full,
    Long,
    Broken,
}

/// Où en est l'enregistrement.
#[derive(Clone, Debug)]
pub struct Live {
    /// Échantillons écrits.
    pub samples: u64,
    /// Échantillons entendus depuis le dernier branchement.
    pub heard: u64,
    /// Le plus fort depuis le dernier branchement.
    pub loudest: u16,
    /// Force des derniers instants, de 0 à 1.
    pub strokes: Vec<f32>,
    /// Quand le dernier trait est arrivé.
    pub at: Instant,
    pub paused: bool,
    pub end: Option<End>,
}

struct Take {
    writer: Writer,
    live: Live,
    /// Le plus fort du trait en cours, et ses blocs.
    peak: u16,
    blocks: usize,
    /// L'échantillon d'avant.
    last: i32,
}

/// Le magnétophone.
pub struct Recorder(Arc<Mutex<Option<Take>>>);

fn lock(shared: &Mutex<Option<Take>>) -> MutexGuard<'_, Option<Take>> {
    shared.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Recorder {
    pub fn start(mut input: Input) -> Self {
        let shared = Arc::new(Mutex::new(None::<Take>));
        let desk = Arc::clone(&shared);
        thread::spawn(move || {
            let mut block = [0; BLOCK];
            // Sans enregistrement en cours, rien n'arrive, ou c'est jeté.
            while input.hear(&mut block).is_ok() {
                if let Some(take) = &mut *lock(&desk) {
                    take.add(&block);
                }
            }
        });
        Self(shared)
    }

    /// Commence un enregistrement dans ce fichier.
    pub fn record(&self, path: &Path) -> io::Result<()> {
        if !has_room(path) {
            return Err(io::ErrorKind::StorageFull.into());
        }
        let live = Live {
            samples: 0,
            heard: 0,
            loudest: 0,
            strokes: Vec::new(),
            at: Instant::now(),
            paused: false,
            end: None,
        };
        *lock(&self.0) = Some(Take {
            writer: Writer::create(path)?,
            live,
            peak: 0,
            blocks: 0,
            last: 0,
        });
        Ok(())
    }

    pub fn pause(&self, paused: bool) {
        if let Some(take) = &mut *lock(&self.0) {
            take.live.paused = paused;
            if let Err(e) = take.writer.flush() {
                take.fail(&e);
            }
        }
    }

    /// Le micro a changé de branchement : ce qu'on en savait ne compte plus.
    pub fn rewired(&self) {
        if let Some(take) = &mut *lock(&self.0) {
            (take.live.heard, take.live.loudest) = (0, 0);
        }
    }

    /// Où en est l'enregistrement, s'il y en a un.
    pub fn live(&self) -> Option<Live> {
        lock(&self.0).as_ref().map(|take| take.live.clone())
    }

    /// Termine, et garde.
    pub fn finish(&self) -> io::Result<()> {
        let take = lock(&self.0).take();
        take.map_or(Ok(()), |take| take.writer.finish())
    }

    /// Termine, et jette.
    pub fn discard(&self) -> io::Result<()> {
        let take = lock(&self.0).take();
        take.map_or(Ok(()), |take| take.writer.discard())
    }
}

fn has_room(path: &Path) -> bool {
    let folder = path.parent().unwrap_or(path);
    // Un disque qui ne dit pas sa place n'empêche pas d'enregistrer.
    statvfs(folder).map_or(true, |disk| {
        let size = u128::from(disk.fragment_size());
        u128::from(disk.blocks_available()) * size > u128::from(SPARE)
    })
}

impl Take {
    fn fail(&mut self, error: &io::Error) {
        eprintln!("enregistrement : {error}");
        self.live.end = Some(End::Broken);
    }

    fn add(&mut self, block: &[i16; BLOCK]) {
        if self.live.paused || self.live.end.is_some() {
            return;
        }
        let (pairs, _) = block.as_chunks::<2>();
        let samples = pairs.iter().map(|[a, b]| {
            let (a, b) = (i32::from(*a), i32::from(*b));
            let before = std::mem::replace(&mut self.last, b);
            // Un échantillon sur deux, arrondi avec ses voisins : les sons trop aigus pour
            // 24 000 échantillons par seconde siffleraient.
            i16::try_from((before + 2 * a + b) / 4).unwrap_or_default()
        });
        let samples: Vec<_> = samples.collect();
        if let Err(e) = self.writer.write(&samples) {
            self.fail(&e);
            return;
        }
        let live = &mut self.live;
        live.samples = self.writer.samples;
        live.heard += u64::try_from(samples.len()).unwrap_or(0);
        let loudest = samples.iter().map(|s| s.unsigned_abs()).max();
        self.peak = self.peak.max(loudest.unwrap_or(0));
        self.blocks += 1;
        if self.blocks < STROKE {
            return;
        }
        live.loudest = live.loudest.max(self.peak);
        live.strokes.push(height(self.peak));
        if live.strokes.len() > STROKES {
            live.strokes.remove(0);
        }
        live.at = Instant::now();
        (self.peak, self.blocks) = (0, 0);
        // Environ toutes les cinq secondes.
        if live.samples.is_multiple_of(60 * 2048) {
            if live.samples >= LONGEST {
                live.end = Some(End::Long);
            } else if let Err(e) = self.writer.flush() {
                self.fail(&e);
            } else if !has_room(self.writer.path()) {
                self.live.end = Some(End::Full);
            }
        }
    }
}

/// Hauteur d'un trait, de 0 à 1. L'oreille entend des rapports, pas des différences.
fn height(peak: u16) -> f32 {
    let decibels = 20.0 * (f32::from(peak.max(1)) / 32_768.0).log10();
    ((decibels + 54.0) / 48.0).clamp(0.0, 1.0)
}
