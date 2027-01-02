//! Ce qui se réécoute, dans un fil à part.

use std::{
    io,
    path::{Path, PathBuf},
    sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError},
    thread,
};

use appli::audio::{Converter, Output};

use crate::tape::{RATE, Reader};

/// Échantillons joués d'un coup : 40 millisecondes.
const BLOCK: u64 = 960;
/// Une voix faible est montée jusque-là, et jamais plus de huit fois.
const WANTED: f32 = 16_000.0;
const FLOOR: f32 = 2000.0;

#[derive(Default)]
struct Desk {
    /// Ce qui joue.
    path: Option<PathBuf>,
    /// Change à chaque ordre : le fil rouvre alors le fichier.
    order: u64,
    place: u64,
    closed: bool,
}

#[derive(Default)]
struct Shared {
    desk: Mutex<Desk>,
    bell: Condvar,
}

impl Shared {
    fn desk(&self) -> MutexGuard<'_, Desk> {
        self.desk.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Le haut-parleur. Il s'arrête quand on l'oublie.
pub struct Playback(Arc<Shared>);

impl Playback {
    pub fn start(output: Output) -> Self {
        let shared = Arc::new(Shared::default());
        let desk = Arc::clone(&shared);
        thread::spawn(move || {
            if let Err(e) = run(&desk, output) {
                eprintln!("son : {e}");
            }
        });
        Self(shared)
    }

    /// Joue ce fichier à partir de cet échantillon.
    pub fn play(&self, path: &Path, place: u64) {
        let mut desk = self.0.desk();
        (desk.path, desk.place) = (Some(path.to_owned()), place);
        desk.order += 1;
        self.0.bell.notify_one();
    }

    pub fn stop(&self) {
        let mut desk = self.0.desk();
        desk.path = None;
        desk.order += 1;
    }

    /// L'échantillon qui joue. `None` si rien ne joue.
    pub fn place(&self) -> Option<u64> {
        let desk = self.0.desk();
        desk.path.as_ref().map(|_| desk.place)
    }
}

impl Drop for Playback {
    fn drop(&mut self) {
        self.0.desk().closed = true;
        self.0.bell.notify_one();
    }
}

fn run(shared: &Shared, mut output: Output) -> io::Result<()> {
    loop {
        let idle = |desk: &mut Desk| !desk.closed && desk.path.is_none();
        let desk = shared.bell.wait_while(shared.desk(), idle);
        let desk = desk.unwrap_or_else(PoisonError::into_inner);
        if desk.closed {
            return Ok(());
        }
        let (order, place) = (desk.order, desk.place);
        let Some(path) = desk.path.clone() else {
            continue;
        };
        drop(desk);
        let mut reader = Reader::open(&path, place);
        let (mut converter, mut out) = (Converter::default(), Vec::new());
        let mut loudness = FLOOR;
        loop {
            let samples = reader.as_mut().map(|reader| reader.read(BLOCK));
            // Un fichier illisible se termine aussitôt.
            let mut samples = samples.ok().and_then(Result::ok).unwrap_or_default();
            let mut desk = shared.desk();
            if desk.order != order || desk.closed {
                break;
            }
            if samples.is_empty() {
                desk.path = None;
                break;
            }
            desk.place += u64::try_from(samples.len()).unwrap_or(0);
            drop(desk);
            loudness = raise(&mut samples, loudness);
            out.clear();
            converter.convert(&samples, RATE, 1, &mut out);
            output.play(&out)?;
        }
    }
}

/// Monte une voix faible. Renvoie la force entendue, qui retombe lentement.
fn raise(samples: &mut [i16], before: f32) -> f32 {
    let peak = samples.iter().map(|s| s.unsigned_abs()).max();
    let now = f32::from(peak.unwrap_or(0)).max(before * 0.99).max(FLOOR);
    let gain = |loudness: f32| (WANTED / loudness).max(1.0);
    let (from, to) = (gain(before), gain(now));
    #[allow(clippy::cast_precision_loss, reason = "un bloc a 960 échantillons")]
    let step = (to - from) / samples.len().max(1) as f32;
    let mut factor = from;
    for sample in samples {
        // Monter reste doux. Baisser n'attend pas : le son saturerait.
        factor = if to < from { to } else { factor + step };
        let louder = f32::from(*sample) * factor;
        #[allow(clippy::cast_possible_truncation, reason = "`as` borne la valeur")]
        let louder = louder.round() as i16;
        *sample = louder;
    }
    now
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_weak_voice_is_raised_and_a_loud_one_kept() {
        let mut loudness = FLOOR;
        let mut weak = [1000, -1000].repeat(480);
        for _ in 0..3 {
            weak = [1000, -1000].repeat(480);
            loudness = raise(&mut weak, loudness);
        }
        assert_eq!(weak.last(), Some(&-8000));
        let mut loud = [30_000, -30_000].repeat(480);
        loudness = raise(&mut loud, loudness);
        assert_eq!(loud.first(), Some(&30_000));
        // Après un cri, le volume revient peu à peu.
        let mut weak = [1000, -1000].repeat(480);
        loudness = raise(&mut weak, loudness);
        assert_eq!(weak.last(), Some(&-1000));
        assert!(loudness > 29_000.0);
    }
}
