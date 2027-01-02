//! Les sons de Rustine : quelques notes calculées, rien à charger.

use std::f32::consts::TAU;

use crate::pcm::{CHANNELS, RATE};

/// Volume le plus fort.
pub const LOUDEST: u8 = 10;
/// Jamais l'amplitude entière : la somme des harmoniques saturerait.
const PEAK: f32 = 0.8;
/// Montée d'une note, en secondes. Plus court, on entendrait un clic.
const ATTACK: f32 = 0.004;

/// Un son de l'interface.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sound {
    /// Le minuteur est terminé. À répéter chaque seconde.
    Ring,
    /// Une alerte.
    Notice,
    /// Une note courte, pour juger du volume.
    Blip,
}

/// Une note : fréquence, début et durée, en hertz et en secondes.
struct Note(f32, f32, f32);

impl Sound {
    fn notes(self) -> &'static [Note] {
        match self {
            // Un accord qui monte : il se remarque sans agresser.
            Self::Ring => &[
                Note(880.0, 0.0, 0.22),
                Note(1108.73, 0.14, 0.22),
                Note(1318.51, 0.28, 0.34),
            ],
            Self::Notice => &[Note(1318.51, 0.0, 0.18), Note(987.77, 0.13, 0.3)],
            Self::Blip => &[Note(1108.73, 0.0, 0.11)],
        }
    }

    /// Les échantillons des deux voies, à ce volume (de 0 à [`LOUDEST`]).
    #[must_use]
    pub fn samples(self, volume: u8) -> Vec<i16> {
        // L'oreille juge les rapports : un carré donne des crans qui semblent réguliers.
        let level = f32::from(volume.min(LOUDEST)) / f32::from(LOUDEST);
        let gain = level * level * PEAK * f32::from(i16::MAX);
        let notes = self.notes();
        let end = notes.iter().map(|note| note.1 + note.2).fold(0.0, f32::max);
        // Quelques dixièmes de seconde : très loin des limites de ces types.
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let count = (end * f32::from(RATE)) as u16;
        let mut samples = Vec::with_capacity(usize::from(count) * CHANNELS);
        for number in 0..count {
            let time = f32::from(number) / f32::from(RATE);
            let sum: f32 = notes.iter().map(|note| note.at(time)).sum();
            #[allow(clippy::cast_possible_truncation)]
            let sample = (sum.clamp(-1.0, 1.0) * gain) as i16;
            samples.extend([sample; CHANNELS]);
        }
        samples
    }
}

impl Note {
    /// Hauteur de l'onde à cet instant : une attaque nette, puis un son qui s'éteint.
    fn at(&self, time: f32) -> f32 {
        let Self(pitch, start, length) = *self;
        let since = time - start;
        if !(0.0..length).contains(&since) {
            return 0.0;
        }
        let left = 1.0 - since / length;
        let envelope = (since / ATTACK).min(1.0) * left * left;
        let wave = |harmonic: f32| (TAU * pitch * harmonic * since).sin();
        // Un petit haut-parleur rend mal les graves : les harmoniques portent la note.
        envelope * (0.6 * wave(1.0) + 0.25 * wave(2.0) + 0.1 * wave(3.0))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sounds_start_and_end_in_silence() {
        for sound in [Sound::Ring, Sound::Notice, Sound::Blip] {
            let samples = sound.samples(LOUDEST);
            let peak = samples.iter().map(|s| s.unsigned_abs()).max();
            assert!(
                peak.is_some_and(|peak| (12_000..29_000).contains(&peak)),
                "{peak:?}"
            );
            for edge in [samples.first(), samples.last()] {
                assert!(edge.is_some_and(|sample| sample.unsigned_abs() < 40));
            }
            // Un saut entre deux échantillons s'entendrait comme un clic.
            let left: Vec<_> = samples.iter().step_by(CHANNELS).collect();
            let jumps = left.iter().zip(left.iter().skip(1));
            assert!(jumps.into_iter().all(|(a, b)| a.abs_diff(**b) < 9_000));
            assert!(sound.samples(0).iter().all(|sample| *sample == 0));
        }
        // La sonnerie revient chaque seconde.
        let second = usize::from(RATE) * CHANNELS;
        assert!(Sound::Ring.samples(5).len() < second);
    }
}
