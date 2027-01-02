//! Les quatre sons, calculés au démarrage. Un petit haut-parleur n'a pas de graves : la caisse
//! monte donc plus haut qu'une vraie.

use std::f32::consts::TAU;

/// Sons.
pub const VOICES: usize = 4;
/// Trames par seconde, comme `appli::audio::RATE`.
const RATE: f32 = 48_000.0;

/// Un souffle, toujours le même.
struct Noise(u32);

impl Noise {
    fn next(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        let [high, low, ..] = self.0.to_be_bytes();
        f32::from(i16::from_be_bytes([high, low])) / 32_768.0
    }
}

/// Calcule un son de tant de trames. `shape` reçoit l'instant, en secondes, et un souffle.
fn sound(frames: u16, loudness: f32, mut shape: impl FnMut(f32, f32) -> f32) -> Vec<f32> {
    let mut noise = Noise(0x2545_f491);
    let mut samples: Vec<f32> = (0..frames)
        .map(|frame| {
            let end = (f32::from(frames - frame) / 240.0).min(1.0);
            shape(f32::from(frame) / RATE, noise.next()) * end
        })
        .collect();
    let peak = samples.iter().fold(0.001, |peak: f32, s| peak.max(s.abs()));
    for sample in &mut samples {
        *sample *= loudness / peak;
    }
    samples
}

/// Caisse, claire, charley et clap. À eux quatre, ils ne saturent pas.
pub fn voices() -> [Vec<f32>; VOICES] {
    let mut turn = 0.0_f32;
    let kick = sound(16_000, 0.42, |t, _| {
        turn = (turn + (62.0 + 260.0 * (-t * 32.0).exp()) / RATE).fract();
        (2.5 * (TAU * turn).sin()).tanh() * (-t * 10.0).exp()
    });
    let mut before = 0.0;
    let snare = sound(12_000, 0.26, |t, noise| {
        let hiss = noise - 0.6 * before;
        before = noise;
        0.8 * hiss * (-t * 20.0).exp() + 0.6 * (TAU * 190.0 * t).sin() * (-t * 28.0).exp()
    });
    let mut last = [0.0; 2];
    let hat = sound(4_000, 0.12, |t, noise| {
        let [first, second] = last;
        last = [noise, first];
        (noise - 2.0 * first + second) * (-t * 75.0).exp()
    });
    let (mut low, mut slow) = (0.0, 0.0);
    let clap = sound(13_000, 0.19, |t, noise| {
        low += 0.25 * (noise - low);
        slow += 0.06 * (low - slow);
        // Trois mains, puis la salle.
        let hands = [0.0, 0.011, 0.022].map(|start| match t - start {
            late if late >= 0.0 => (-late * 190.0).exp(),
            _ => 0.0,
        });
        let room = if t > 0.022 {
            0.7 * (-(t - 0.022) * 22.0).exp()
        } else {
            0.0
        };
        (low - slow) * (hands.iter().sum::<f32>() + room)
    });
    [kick, snare, hat, clap]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sounds_fit_together_and_end_quietly() {
        let voices = voices();
        let peaks = voices.each_ref().map(|voice| {
            assert!(voice.iter().all(|sample| sample.is_finite()));
            assert!(voice.last().is_some_and(|last| last.abs() < 0.01));
            voice.iter().fold(0.0_f32, |peak, s| peak.max(s.abs()))
        });
        assert!(peaks.iter().sum::<f32>() <= 1.0, "{peaks:?}");
    }
}
