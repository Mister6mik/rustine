//! Ce qui fait entendre le motif et les frappes, dans un fil à part.

use std::{
    collections::VecDeque,
    io,
    sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError},
    thread,
    time::{Duration, Instant},
};

use appli::audio::{Output, RATE};

use crate::{
    beat::{Pattern, STEPS},
    sound::{self, VOICES},
};

/// Trames écrites à la fois : plus court, une frappe partirait plus vite, mais le téléphone se
/// réveillerait plus souvent.
const BLOCK: usize = 256;
/// Sons mêlés au plus.
const CROWD: usize = 16;

/// Une case, et le moment où elle s'entend.
type Beat = (Instant, usize);

#[derive(Default)]
struct Desk {
    pattern: Pattern,
    /// Le motif tourne.
    playing: bool,
    /// La sortie reste nourrie, même en silence : une frappe s'entend au plus vite.
    live: bool,
    /// Frappes à faire entendre, un bit par son.
    hits: u8,
    beats: VecDeque<Beat>,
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

/// La boîte à rythme. Elle s'arrête quand on l'oublie.
pub struct Engine(Arc<Shared>);

impl Engine {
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

    fn change(&self, change: impl FnOnce(&mut Desk)) {
        change(&mut self.0.desk());
        self.0.bell.notify_one();
    }

    pub fn set_pattern(&self, pattern: Pattern) {
        self.change(|desk| desk.pattern = pattern);
    }

    pub fn set_playing(&self, playing: bool) {
        self.change(|desk| {
            desk.playing = playing;
            desk.live |= playing;
            desk.beats.clear();
        });
    }

    /// Fait entendre un son, tout de suite.
    pub fn hit(&self, voice: usize) {
        self.change(|desk| {
            desk.hits |= 1 << voice;
            desk.live = true;
        });
    }

    /// Se tait, et rend la sortie.
    pub fn sleep(&self) {
        self.change(|desk| {
            (desk.playing, desk.live, desk.hits) = (false, false, 0);
            desk.beats.clear();
        });
    }

    /// La case qu'on entend à ce moment.
    pub fn step(&self, now: Instant) -> Option<usize> {
        let desk = self.0.desk();
        let heard = desk.beats.iter().rfind(|(at, _)| *at <= now);
        heard.map(|(_, step)| *step)
    }

    /// Quand la suivante s'entendra.
    pub fn next(&self, now: Instant) -> Option<Instant> {
        let desk = self.0.desk();
        let next = desk.beats.iter().find(|(at, _)| *at > now);
        next.map(|(at, _)| *at)
    }

    /// La case la plus proche de ce moment : celle où ranger une frappe.
    pub fn nearest(&self, now: Instant) -> Option<usize> {
        let desk = self.0.desk();
        let (last, step) = desk.beats.back()?;
        let length = Duration::from_secs(1) * desk.pattern.frames() / RATE;
        let ahead = (*last + length, (step + 1) % STEPS);
        let away = |at: Instant| now.max(at) - now.min(at);
        let all = desk.beats.iter().chain([&ahead]);
        all.min_by_key(|(at, _)| away(*at)).map(|(_, step)| *step)
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        self.change(|desk| desk.closed = true);
    }
}

/// Mêle les sons qui durent encore.
struct Mixer {
    voices: [Vec<f32>; VOICES],
    /// Ce qui s'entend : le son, et où il en est.
    sounding: Vec<(usize, usize)>,
    /// Case en cours, et trames avant la suivante. Zéro : elle commence tout de suite.
    step: usize,
    left: u32,
}

impl Mixer {
    fn new() -> Self {
        Self {
            voices: sound::voices(),
            sounding: Vec::new(),
            step: STEPS - 1,
            left: 0,
        }
    }

    /// Reprend au début du motif.
    fn rewind(&mut self) {
        (self.step, self.left) = (STEPS - 1, 0);
    }

    fn start(&mut self, voices: u8) {
        for voice in (0..VOICES).filter(|voice| voices >> voice & 1 == 1) {
            if self.sounding.len() == CROWD {
                self.sounding.remove(0);
            }
            self.sounding.push((voice, 0));
        }
    }

    /// Remplit un bloc. Renvoie la case qui y commence, et après combien de trames.
    fn fill(&mut self, pattern: Option<Pattern>, block: &mut [i16]) -> Option<(u32, usize)> {
        let mut begun = None;
        for (index, frame) in (0_u32..).zip(block.as_chunks_mut::<2>().0) {
            if let Some(pattern) = pattern {
                if self.left == 0 {
                    self.step = (self.step + 1) % STEPS;
                    self.left = pattern.frames();
                    self.start(pattern.steps.get(self.step).copied().unwrap_or(0));
                    begun = Some((index, self.step));
                }
                self.left -= 1;
            }
            let mut sum = 0.0;
            for (voice, place) in &mut self.sounding {
                let samples = self.voices.get(*voice);
                sum += samples.and_then(|s| s.get(*place)).unwrap_or(&0.0);
                *place += 1;
            }
            #[allow(clippy::cast_possible_truncation, reason = "`as` borne la valeur")]
            let sample = (sum * 32_767.0) as i16;
            frame.fill(sample);
        }
        let voices = &self.voices;
        self.sounding
            .retain(|(voice, place)| voices.get(*voice).is_some_and(|v| *place < v.len()));
        begun
    }
}

fn run(shared: &Shared, mut output: Output) -> io::Result<()> {
    let delay = output.hurry()?;
    let mut mixer = Mixer::new();
    let mut block = [0; BLOCK * 2];
    let mut was_playing = false;
    loop {
        let idle = |desk: &mut Desk| !desk.closed && !desk.live;
        let mut desk = shared.desk();
        if !desk.live {
            mixer.sounding.clear();
            was_playing = false;
            let woken = shared.bell.wait_while(desk, idle);
            desk = woken.unwrap_or_else(PoisonError::into_inner);
        }
        if desk.closed {
            return Ok(());
        }
        let pattern = desk.playing.then_some(desk.pattern);
        mixer.start(std::mem::take(&mut desk.hits));
        drop(desk);
        if pattern.is_some() && !was_playing {
            mixer.rewind();
        }
        was_playing = pattern.is_some();
        let begun = mixer.fill(pattern, &mut block);
        output.play(&block)?;
        if let Some((frames, step)) = begun {
            let at = Instant::now() + delay + Duration::from_secs(1) * frames / RATE;
            let mut desk = shared.desk();
            // « Arrêter » a pu passer entre-temps.
            if desk.playing {
                if desk.beats.len() == 4 {
                    desk.beats.pop_front();
                }
                desk.beats.push_back((at, step));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::{fs::File, io::Read, os::fd::OwnedFd};

    use super::*;

    #[test]
    fn steps_fall_on_the_exact_frame() {
        let mut pattern = Pattern {
            speed: 180,
            ..Pattern::default()
        };
        pattern.set(0, 0, true);
        pattern.set(2, 3, true);
        let mut mixer = Mixer::new();
        let (mut sound, mut steps) = (Vec::new(), Vec::new());
        // Un tour de huit cases de 8000 trames.
        for index in 0_u32..250 {
            let mut block = [0; BLOCK * 2];
            if let Some((frame, step)) = mixer.fill(Some(pattern), &mut block) {
                steps.push((index * 256 + frame, step));
            }
            sound.extend(block);
        }
        let expected: Vec<_> = (0_u32..).map(|step| step * 8000).zip(0..8).collect();
        assert_eq!(steps, expected);
        let loud = |frames: std::ops::Range<usize>| {
            let part = sound.get(frames.start * 2..frames.end * 2);
            part.is_some_and(|part| part.iter().any(|sample| sample.abs() > 500))
        };
        // La caisse, puis rien, puis le charley.
        assert!(loud(0..1000) && !loud(17_000..23_990) && loud(23_990..25_000));
    }

    #[test]
    fn a_loud_moment_stays_in_range() {
        let mut mixer = Mixer::new();
        let mut block = [0; BLOCK * 2];
        for _ in 0..10 {
            mixer.start(0b1111);
            mixer.fill(None, &mut block);
        }
        assert!(mixer.sounding.len() <= CROWD);
        // Deux voies identiques.
        assert!(block.chunks(2).all(|frame| frame.first() == frame.last()));
    }

    #[test]
    fn hits_are_heard_and_put_on_the_nearest_step() -> io::Result<()> {
        let (mut reader, writer) = io::pipe()?;
        let engine = Engine::start(Output::new(File::from(OwnedFd::from(writer))));
        let now = Instant::now();
        assert_eq!((engine.step(now), engine.nearest(now)), (None, None));
        engine.hit(1);
        let mut bytes = [0; 4096];
        reader.read_exact(&mut bytes)?;
        assert!(bytes.iter().any(|byte| *byte != 0));

        engine.change(|desk| {
            desk.playing = true;
            let beat = Duration::from_millis(250);
            desk.pattern.speed = 120;
            desk.beats = [(now, 6), (now + beat, 7)].into();
        });
        let after = |time| now + Duration::from_millis(time);
        assert_eq!(engine.step(after(200)), Some(6));
        assert_eq!(engine.next(after(200)), Some(after(250)));
        let near = [100, 130, 360, 380].map(|time| engine.nearest(after(time)));
        assert_eq!(near, [Some(6), Some(7), Some(7), Some(0)]);
        engine.sleep();
        assert_eq!(engine.step(after(200)), None);
        Ok(())
    }
}
