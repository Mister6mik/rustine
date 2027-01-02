//! Ce qui joue, dans un fil à part : une suite de fichiers, l'un après l'autre.

use std::{
    io,
    path::PathBuf,
    sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError},
    thread,
};

use appli::audio::Output;

use crate::record::Tune;

/// Où en est le disque.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Status {
    /// Le titre en cours, dans la suite demandée.
    pub index: usize,
    /// Secondes écoulées.
    pub place: f64,
    /// Le son sort.
    pub playing: bool,
    /// La suite est arrivée au bout.
    pub finished: bool,
}

#[derive(Default)]
struct Desk {
    files: Arc<[PathBuf]>,
    /// Où aller. Vrai si la suite de fichiers a changé.
    jump: Option<(usize, f64, bool)>,
    status: Status,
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

/// Le tourne-disque. Il s'arrête quand on l'oublie.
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

    /// Prépare cette suite, à partir de ce titre et de cette seconde.
    pub fn load(&self, files: Vec<PathBuf>, index: usize, place: f64, playing: bool) {
        self.change(|desk| {
            desk.files = files.into();
            desk.jump = Some((index, place, true));
            desk.status = Status {
                index,
                place,
                playing,
                finished: false,
            };
        });
    }

    /// Va à cette seconde de ce titre.
    pub fn jump(&self, index: usize, place: f64) {
        self.change(|desk| {
            let changed = desk.jump.is_some_and(|(.., changed)| changed);
            desk.jump = Some((index, place, changed));
            (desk.status.index, desk.status.place) = (index, place);
            desk.status.finished = false;
        });
    }

    pub fn set_playing(&self, playing: bool) {
        self.change(|desk| desk.status.playing = playing);
    }

    pub fn status(&self) -> Status {
        self.0.desk().status
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        self.change(|desk| desk.closed = true);
    }
}

fn run(shared: &Shared, mut output: Output) -> io::Result<()> {
    // Le titre posé sur la platine, et sa place.
    let mut loaded: Option<(usize, Tune)> = None;
    loop {
        let idle = |desk: &mut Desk| !desk.closed && desk.jump.is_none() && !desk.status.playing;
        let desk = shared.bell.wait_while(shared.desk(), idle);
        let mut desk = desk.unwrap_or_else(PoisonError::into_inner);
        if desk.closed {
            return Ok(());
        }
        if let Some((index, place, changed)) = desk.jump.take() {
            let file = desk.files.get(index).cloned();
            drop(desk);
            if changed || loaded.as_ref().is_none_or(|(old, _)| *old != index) {
                let tune = file.and_then(|file| Tune::open(&file));
                loaded = tune.map(|tune| (index, tune));
            }
            if let Some((_, tune)) = &mut loaded
                && (place > 0.0 || tune.place > 0.0)
            {
                tune.seek(place);
            }
            continue;
        }
        drop(desk);
        let place = match &mut loaded {
            Some((_, tune)) => match tune.next() {
                Some(samples) => {
                    output.play(samples)?;
                    Some(tune.place)
                }
                None => None,
            },
            None => None,
        };
        if place.is_none() {
            loaded = None;
        }
        let mut desk = shared.desk();
        // Un ordre arrivé entre-temps dit déjà où aller.
        if desk.jump.is_some() {
            continue;
        }
        if let Some(place) = place {
            desk.status.place = place;
        } else if desk.status.index + 1 < desk.files.len() {
            // Fini, ou illisible : au suivant.
            desk.status.index += 1;
            desk.status.place = 0.0;
            desk.jump = Some((desk.status.index, 0.0, false));
        } else {
            // Le bras revient au début, et le disque attend.
            desk.status = Status {
                finished: true,
                ..Status::default()
            };
            desk.jump = Some((0, 0.0, false));
        }
    }
}

#[cfg(test)]
mod tests {
    use std::{
        fs::File,
        io::{self, Read},
        os::fd::OwnedFd,
        time::Duration,
    };

    use super::*;
    use crate::record::sample;

    #[test]
    fn it_plays_a_record_to_its_end() -> io::Result<()> {
        let (reader, writer) = io::pipe()?;
        let engine = Engine::start(Output::new(File::from(OwnedFd::from(writer))));
        let files = ["train.flac", "absent.mp3", "grues.mp3"].map(sample);
        engine.load(files.to_vec(), 0, 0.0, true);
        let heard = thread::spawn(move || {
            let mut bytes = Vec::new();
            let mut reader = reader;
            reader.read_to_end(&mut bytes).map(|_| bytes.len())
        });
        let wait = |ready: fn(Status) -> bool| {
            for _ in 0..3000 {
                if ready(engine.status()) {
                    return;
                }
                thread::sleep(Duration::from_millis(1));
            }
            assert!(ready(engine.status()), "{:?}", engine.status());
        };
        wait(|status| status.finished);
        let status = engine.status();
        assert!(!status.playing && status.index == 0);

        // En pause, rien n'avance ; puis on reprend au milieu d'un autre titre.
        engine.jump(2, 3.0);
        thread::sleep(Duration::from_millis(20));
        assert_eq!(engine.status().place, 3.0);
        engine.set_playing(true);
        wait(|status| status.finished);
        drop(engine);
        let bytes = heard.join().map_err(|_| io::Error::other("fil perdu"))??;
        let seconds = bytes / (48_000 * 4);
        // Deux et quatre secondes, puis la dernière.
        assert!((6..=7).contains(&seconds), "{seconds}");
        Ok(())
    }
}
