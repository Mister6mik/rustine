//! Ce qu'une appli fait entendre : 48 000 trames par seconde, deux voies de 16 bits. Et ce
//! qu'elle entend par le micro, sur une seule voie.
//!
//! L'appli dit qu'elle joue avec [`System::set_media`](crate::program::System::set_media), puis
//! écrit dans [`Output`] depuis un autre fil que celui de l'écran. C'est l'écriture qui donne le
//! rythme : elle attend que la carte son ait de la place. L'interface s'occupe du volume, et
//! baisse le son pendant une sonnerie ou une alerte.

use std::{
    env,
    fs::File,
    io::{self, Read, Write},
    os::fd::{FromRawFd, OwnedFd, RawFd},
    sync::atomic::{AtomicBool, Ordering},
    time::Duration,
};

use nix::fcntl::{FcntlArg, fcntl};

use crate::protocol::{SOUND, VOICE};

/// Trames par seconde.
pub const RATE: u32 = 48_000;
/// Voies : gauche, puis droite.
pub const CHANNELS: usize = 2;

/// Trames que l'interface garde d'avance dans la carte son.
const CARD: u32 = 4096;

/// Le tuyau vers le haut-parleur.
#[derive(Debug)]
pub struct Output {
    pipe: File,
    bytes: Vec<u8>,
}

impl Output {
    /// Prend la sortie son. `None` si ce Rustine est trop ancien pour en donner une, ou si elle
    /// est déjà prise.
    #[must_use]
    pub fn take() -> Option<Self> {
        static TAKEN: AtomicBool = AtomicBool::new(false);
        let number: RawFd = env::var(SOUND).ok()?.parse().ok()?;
        // 0, 1 et 2 sont la prise, l'image et le journal.
        if number < 3 || TAKEN.swap(true, Ordering::Relaxed) {
            return None;
        }
        // SAFETY: l'interface a ouvert ce descripteur pour nous, et personne d'autre ne connaît
        // son numéro. `TAKEN` garantit qu'il n'a qu'un propriétaire.
        let pipe = unsafe { OwnedFd::from_raw_fd(number) };
        Some(Self::new(pipe.into()))
    }

    /// Écrit dans ce fichier, pour un essai sans téléphone.
    #[must_use]
    pub fn new(pipe: File) -> Self {
        let bytes = Vec::new();
        Self { pipe, bytes }
    }

    /// Garde le moins de son possible en attente, pour qu'il suive le doigt. Il faut alors
    /// écrire sans relâche, par petits morceaux : tout retard s'entend. Renvoie le temps entre
    /// l'écriture d'une trame et le moment où elle s'entend.
    ///
    /// # Errors
    ///
    /// Si la sortie n'est pas un tuyau.
    pub fn hurry(&self) -> io::Result<Duration> {
        let wanted = FcntlArg::F_SETPIPE_SZ(8192);
        let waiting = u32::try_from(fcntl(&self.pipe, wanted)?).map_err(io::Error::other)? / 4;
        Ok(Duration::from_secs(1) * (waiting + CARD) / RATE)
    }

    /// Joue ces trames. Attend qu'il y ait de la place.
    ///
    /// # Errors
    ///
    /// Si l'interface s'est arrêtée.
    pub fn play(&mut self, samples: &[i16]) -> io::Result<()> {
        self.bytes.clear();
        let bytes = samples.iter().flat_map(|sample| sample.to_le_bytes());
        self.bytes.extend(bytes);
        self.pipe.write_all(&self.bytes)
    }
}

/// Ce qu'entend le micro : [`RATE`] échantillons par seconde, sur une voie. Rien n'arrive tant que
/// l'appli n'a pas appelé [`System::listen`](crate::program::System::listen).
#[derive(Debug)]
pub struct Input {
    pipe: File,
    bytes: Vec<u8>,
}

impl Input {
    /// Prend le micro. `None` sans l'accord de l'utilisateur, ou s'il est déjà pris.
    #[must_use]
    pub fn take() -> Option<Self> {
        static TAKEN: AtomicBool = AtomicBool::new(false);
        let number: RawFd = env::var(VOICE).ok()?.parse().ok()?;
        if number < 3 || TAKEN.swap(true, Ordering::Relaxed) {
            return None;
        }
        // SAFETY: comme pour `Output::take` : ce descripteur est à nous seuls, et `TAKEN`
        // garantit qu'il n'a qu'un propriétaire.
        let pipe = unsafe { OwnedFd::from_raw_fd(number) };
        Some(Self::new(pipe.into()))
    }

    /// Lit dans ce fichier, pour un essai sans téléphone.
    #[must_use]
    pub fn new(pipe: File) -> Self {
        let bytes = Vec::new();
        Self { pipe, bytes }
    }

    /// Remplit `samples`. Attend qu'il y ait de quoi : à appeler depuis un autre fil que celui de
    /// l'écran. Ce qui n'est pas lu à temps est perdu.
    ///
    /// # Errors
    ///
    /// Si l'interface s'est arrêtée.
    pub fn hear(&mut self, samples: &mut [i16]) -> io::Result<()> {
        self.bytes.resize(samples.len() * 2, 0);
        self.pipe.read_exact(&mut self.bytes)?;
        let (pairs, _) = self.bytes.as_chunks::<2>();
        for (place, bytes) in samples.iter_mut().zip(pairs) {
            *place = i16::from_le_bytes(*bytes);
        }
        Ok(())
    }
}

/// Une trame, en nombres à virgule.
type Frame = [f32; CHANNELS];

/// Un tour complet du compteur de [`Converter`] : une trame reçue.
const WHOLE: u64 = 1 << 32;

/// Amène un son à [`RATE`] trames par seconde et deux voies.
#[derive(Debug, Default)]
pub struct Converter {
    /// Les quatre dernières trames reçues.
    last: [Frame; 4],
    /// Place de la prochaine trame à écrire, entre la deuxième et la troisième.
    place: u64,
}

impl Converter {
    /// Ajoute à `out` ces échantillons, reçus à `rate` trames par seconde et sur une ou deux
    /// voies. Un autre format est ignoré.
    pub fn convert(&mut self, samples: &[i16], rate: u32, channels: usize, out: &mut Vec<i16>) {
        if rate == 0 || !(1..=CHANNELS).contains(&channels) {
            return;
        }
        let step = (u64::from(rate) << 32) / u64::from(RATE);
        for frame in samples.chunks_exact(channels) {
            let (Some(left), Some(right)) = (frame.first(), frame.last()) else {
                continue;
            };
            let [_, a, b, c] = self.last;
            self.last = [a, b, c, [f32::from(*left), f32::from(*right)]];
            while self.place < WHOLE {
                // Seize bits suffisent pour une place entre deux trames.
                let part = u16::try_from(self.place >> 16).unwrap_or(u16::MAX);
                out.extend(between(&self.last, f32::from(part) / 65536.0));
                self.place += step;
            }
            self.place -= WHOLE;
        }
    }
}

/// Une courbe douce qui passe par les deux trames du milieu (Catmull-Rom).
#[allow(
    clippy::cast_possible_truncation,
    reason = "`as` borne la valeur au lieu de déborder"
)]
fn between(frames: &[Frame; 4], t: f32) -> [i16; CHANNELS] {
    let curve = |[before, from, to, after]: [f32; 4]| {
        let slope = to - before;
        let square = 2.0 * before - 5.0 * from + 4.0 * to - after;
        let cube = 3.0 * (from - to) + after - before;
        from + 0.5 * t * (slope + t * (square + t * cube))
    };
    let left = frames.map(|[left, _]| left);
    let right = frames.map(|[_, right]| right);
    [left, right].map(|side| curve(side).round() as i16)
}

#[cfg(test)]
mod tests {
    use std::f32::consts::TAU;

    use super::*;

    #[test]
    fn same_rate_changes_nothing() {
        let sound: Vec<i16> = (0..200).map(|n| n * 100).collect();
        let (mut converter, mut out) = (Converter::default(), Vec::new());
        converter.convert(&sound, RATE, 2, &mut out);
        // Deux trames de retard, le temps de connaître la suite.
        assert_eq!(out.len(), sound.len());
        assert_eq!(out.get(4..), sound.get(..196));
    }

    #[test]
    fn another_rate_keeps_the_pitch() {
        let wave = |n: u16, rate: f32| 20_000.0 * (TAU * 1000.0 * f32::from(n) / rate).sin();
        #[allow(clippy::cast_possible_truncation)]
        let sound: Vec<i16> = (0..44_100).map(|n| wave(n, 44_100.0) as i16).collect();
        let (mut converter, mut out) = (Converter::default(), Vec::new());
        // Par morceaux, comme un flux.
        for part in sound.chunks(1152) {
            converter.convert(part, 44_100, 1, &mut out);
        }
        assert!(out.len().abs_diff(96_000) <= 2, "{}", out.len());
        let left: Vec<f32> = out.iter().step_by(2).map(|s| f32::from(*s)).collect();
        let turns = left.iter().zip(left.iter().skip(1));
        let turns = turns.filter(|(a, b)| **a < 0.0 && **b >= 0.0).count();
        assert!((999..=1001).contains(&turns), "{turns}");
        // Deux trames de retard, à 44 100 par seconde.
        let late = 2.0 / 44_100.0;
        for (n, found) in (0_u16..).zip(&left).skip(10).take(5000) {
            let time = f32::from(n) / 48_000.0 - late;
            let expected = 20_000.0 * (TAU * 1000.0 * time).sin();
            assert!((found - expected).abs() < 60.0, "{n} : {found} {expected}");
        }
    }

    #[test]
    fn a_strange_sound_is_ignored() {
        let (mut converter, mut out) = (Converter::default(), Vec::new());
        converter.convert(&[1, 2, 3], 0, 2, &mut out);
        converter.convert(&[1, 2, 3], RATE, 3, &mut out);
        assert_eq!(out.len(), 0);
        // Le plus fort reste dans les bornes, même si la courbe dépasse.
        let loud = [[i16::MIN; 2], [i16::MAX; 2], [i16::MAX; 2], [i16::MIN; 2]].concat();
        converter.convert(&loud, 8000, 2, &mut out);
        assert_eq!(out.iter().max(), Some(&i16::MAX));
    }
}
