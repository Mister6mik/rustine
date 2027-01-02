//! Mélange ce que joue une appli et les sons de Rustine, bloc par bloc.

use std::{
    fs::File,
    io::{self, Read},
};

use crate::{
    pcm::{CHANNELS, PERIOD},
    tone::LOUDEST,
};

/// Échantillons d'un bloc, toutes voies comprises.
pub const BLOCK: usize = PERIOD * CHANNELS;
/// Ce qui reste d'une appli pendant une sonnerie ou une alerte.
const DUCKED: f32 = 0.15;

/// Le son qu'une appli envoie par un tuyau : 48 000 trames par seconde, deux voies de 16 bits.
#[derive(Debug)]
pub struct Flow {
    pipe: File,
    bytes: Vec<u8>,
    filled: usize,
    /// Volume du dernier échantillon joué : il change en douceur, sinon on entend un clic.
    gain: f32,
    /// On ne l'écoute plus : il reste à baisser.
    ending: bool,
}

impl Flow {
    /// `pipe` ne doit jamais faire attendre.
    pub fn new(pipe: File) -> Self {
        Self {
            pipe,
            bytes: vec![0; BLOCK * 2],
            filled: 0,
            gain: 0.0,
            ending: false,
        }
    }

    pub fn end(&mut self) {
        self.ending = true;
    }

    pub fn is_ending(&self) -> bool {
        self.ending
    }

    /// Remplit un bloc. Renvoie faux quand il n'y a plus rien à attendre de cette appli.
    pub fn add(&mut self, block: &mut [i16; BLOCK], volume: u8, ducked: bool) -> bool {
        while let Some(rest) = self.bytes.get_mut(self.filled..).filter(|r| !r.is_empty()) {
            match self.pipe.read(rest) {
                Ok(0) => self.ending = true,
                Ok(length) => {
                    self.filled += length;
                    continue;
                }
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => {}
                Err(_) => self.ending = true,
            }
            break;
        }
        if self.filled < self.bytes.len() {
            if !self.ending || self.filled < CHANNELS * 2 {
                // L'appli est en retard. Ce qui est déjà là attendra la suite.
                self.gain = 0.0;
                return !self.ending;
            }
            // Elle est partie au milieu d'un bloc : il baisse jusqu'à sa dernière trame.
            self.bytes.truncate(self.filled);
        }
        self.filled = 0;
        let level = f32::from(volume.min(LOUDEST)) / f32::from(LOUDEST);
        let target = match (self.ending, ducked) {
            (true, _) => 0.0,
            (false, true) => level * level * DUCKED,
            (false, false) => level * level,
        };
        let start = std::mem::replace(&mut self.gain, target);
        let (pairs, _) = self.bytes.as_chunks::<2>();
        let (frames, _) = block.as_chunks_mut::<CHANNELS>();
        let (sources, _) = pairs.as_chunks::<CHANNELS>();
        let length = sources.len();
        let steps = (1..=length).map(|step| {
            #[allow(clippy::cast_precision_loss, reason = "PERIOD vaut 1024")]
            let part = step as f32 / length as f32;
            start + (target - start) * part
        });
        for ((frame, source), gain) in frames.iter_mut().zip(sources).zip(steps) {
            for (place, bytes) in frame.iter_mut().zip(source) {
                // Un gain de 1 au plus : le résultat tient toujours.
                #[allow(clippy::cast_possible_truncation)]
                let sample = (f32::from(i16::from_le_bytes(*bytes)) * gain) as i16;
                *place = place.saturating_add(sample);
            }
        }
        !self.ending
    }
}

/// Vide le tuyau, pour que l'appli ne reste pas bloquée dessus, et que la prochaine écoute ne
/// commence pas par la fin de celle-ci.
impl Drop for Flow {
    fn drop(&mut self) {
        // Une appli plus rapide que nous ne doit pas nous retenir.
        for _ in 0..32 {
            if !matches!(self.pipe.read(&mut self.bytes), Ok(1..)) {
                break;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::{io::Write, os::fd::OwnedFd};

    use nix::fcntl::{FcntlArg, OFlag, fcntl};

    use super::*;

    /// Un tuyau dont la lecture n'attend jamais.
    fn pipe() -> io::Result<(Flow, File)> {
        let (reader, writer) = io::pipe()?;
        fcntl(&reader, FcntlArg::F_SETFL(OFlag::O_NONBLOCK))?;
        let file = |fd: OwnedFd| File::from(fd);
        Ok((Flow::new(file(reader.into())), file(writer.into())))
    }

    fn steady(blocks: usize) -> Vec<u8> {
        10_000_i16.to_le_bytes().repeat(BLOCK * blocks)
    }

    #[test]
    fn volume_changes_smoothly_and_sounds_come_first() -> io::Result<()> {
        let (mut flow, mut app) = pipe()?;
        app.write_all(&steady(4))?;
        let mut play = |volume, ducked| {
            let mut block = [0; BLOCK];
            assert!(flow.add(&mut block, volume, ducked));
            block
        };
        let first = play(10, false);
        assert!(first.first().is_some_and(|s| *s < 20));
        assert_eq!(first.last(), Some(&10_000));
        let steps = first.iter().step_by(2).zip(first.iter().step_by(2).skip(1));
        assert!(steps.into_iter().all(|(a, b)| a.abs_diff(*b) < 20));
        assert_eq!(play(5, false).last(), Some(&2500));
        assert_eq!(play(10, true).last(), Some(&1500));
        assert_eq!(play(0, false).last(), Some(&0));
        Ok(())
    }

    #[test]
    fn a_late_app_is_silent_and_a_gone_one_is_forgotten() -> io::Result<()> {
        let (mut flow, mut app) = pipe()?;
        let mut block = [0; BLOCK];
        assert!(flow.add(&mut block, 10, false), "rien encore");
        let sound = steady(1);
        let (start, end) = sound.split_at(1001);
        app.write_all(start)?;
        assert!(flow.add(&mut block, 10, false));
        assert_eq!(block, [0; BLOCK]);
        app.write_all(end)?;
        assert!(flow.add(&mut block, 10, false));
        assert_eq!(block.last(), Some(&10_000), "rien n'est perdu");
        drop(app);
        assert!(!flow.add(&mut block, 10, false));

        // Partie au milieu d'un bloc, sa fin baisse au lieu de claquer.
        let (mut flow, mut app) = pipe()?;
        app.write_all(&steady(1))?;
        assert!(flow.add(&mut block, 10, false));
        app.write_all(steady(1).get(..2000).unwrap_or_default())?;
        drop(app);
        let mut block = [0; BLOCK];
        assert!(!flow.add(&mut block, 10, false));
        assert!(block.iter().take(100).all(|s| *s > 8000));
        assert!(block.iter().skip(1000).all(|s| *s == 0));
        assert!(block.iter().skip(900).all(|s| *s < 1100));

        let (mut flow, mut app) = pipe()?;
        app.write_all(&steady(2))?;
        assert!(flow.add(&mut block, 10, false));
        flow.end();
        let mut block = [0; BLOCK];
        assert!(!flow.add(&mut block, 10, false));
        assert_eq!(block.last(), Some(&0), "il finit en silence");
        app.write_all(&steady(3))?;
        let mut left = flow.pipe.try_clone()?;
        drop(flow);
        let left = left.read(&mut [0]).map_err(|e| e.kind());
        assert_eq!(left, Err(io::ErrorKind::WouldBlock), "rien ne reste");
        Ok(())
    }
}
