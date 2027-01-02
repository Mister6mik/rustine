//! Joue les sons à part, pour que l'écran ne les attende jamais.

use std::{
    fs::File,
    io,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU8, Ordering},
        mpsc::{Receiver, RecvTimeoutError, Sender, channel},
    },
    thread,
    time::Duration,
};

use crate::{
    blend::{BLOCK, Flow},
    speaker::{Route, Speaker},
    tone::Sound,
};

/// Silence avant d'éteindre, en blocs de 21 millisecondes : une sonnerie qui se répète ne
/// rallume pas l'amplificateur à chaque fois.
const PATIENCE: usize = 48;
/// Attente avant de rouvrir une carte qui a refusé, si une appli joue encore.
const RETRY: Duration = Duration::from_secs(2);

#[derive(Debug)]
enum Request {
    Sound(Sound, u8),
    /// Jouer ce qu'une appli envoie, ou plus rien.
    Listen(Option<File>),
}

/// Ce que les deux fils partagent.
#[derive(Debug, Default)]
struct Shared {
    /// Volume des applis, de 0 à 10.
    volume: AtomicU8,
    /// Un son attend déjà son tour.
    queued: AtomicBool,
}

/// Le fil qui joue.
#[derive(Debug)]
pub struct Player {
    requests: Sender<Request>,
    shared: Arc<Shared>,
}

impl Player {
    /// Lance le fil. `report` reçoit les erreurs de la carte son.
    ///
    /// # Errors
    ///
    /// Si le fil ne démarre pas.
    pub fn start(report: impl Fn(&io::Error) + Send + 'static) -> io::Result<Self> {
        let (requests, waiting) = channel();
        let shared = Arc::new(Shared::default());
        let mut deck = Deck {
            waiting,
            shared: Arc::clone(&shared),
            sound: None,
            next: None,
            flow: None,
        };
        thread::Builder::new()
            .name("son".to_owned())
            .spawn(move || deck.run(report))?;
        Ok(Self { requests, shared })
    }

    /// Joue un son, après celui en cours. Sans effet à volume nul, ou si un autre attend déjà :
    /// des sons en retard n'auraient plus de sens.
    pub fn play(&self, sound: Sound, volume: u8) {
        if volume > 0 && !self.shared.queued.swap(true, Ordering::Relaxed) {
            let _ = self.requests.send(Request::Sound(sound, volume));
        }
    }

    /// Joue ce qu'une appli envoie dans ce tuyau, à la place de la précédente. Il doit être en
    /// lecture immédiate (`O_NONBLOCK`) : 48 000 trames par seconde, deux voies de 16 bits.
    pub fn listen(&self, pipe: Option<File>) {
        let _ = self.requests.send(Request::Listen(pipe));
    }

    /// Change le volume des applis, tout de suite.
    pub fn set_volume(&self, volume: u8) {
        self.shared.volume.store(volume, Ordering::Relaxed);
    }
}

/// Ce que le fil a sous la main.
struct Deck {
    waiting: Receiver<Request>,
    shared: Arc<Shared>,
    /// Son en cours, et sa place.
    sound: Option<(Vec<i16>, usize)>,
    next: Option<(Sound, u8)>,
    flow: Option<Flow>,
}

impl Deck {
    fn run(&mut self, report: impl Fn(&io::Error)) {
        let mut failing = false;
        loop {
            // Une appli attend que la carte veuille bien d'elle.
            let request = if self.flow.is_some() {
                self.waiting.recv_timeout(RETRY)
            } else {
                let request = self.waiting.recv();
                request.map_err(|_| RecvTimeoutError::Disconnected)
            };
            match request {
                Ok(request) => self.receive(request),
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return,
            }
            let done = self.serve();
            if let Err(e) = &done {
                // Une carte absente ne remplit pas le journal.
                if !failing {
                    report(e);
                }
                (self.sound, self.next) = (None, None);
                self.shared.queued.store(false, Ordering::Relaxed);
                self.flow = self.flow.take().filter(|flow| !flow.is_ending());
            }
            failing = done.is_err() && self.flow.is_some();
        }
    }

    fn receive(&mut self, request: Request) {
        match request {
            Request::Sound(sound, volume) => self.next = Some((sound, volume)),
            Request::Listen(Some(pipe)) => self.flow = Some(Flow::new(pipe)),
            Request::Listen(None) => {
                if let Some(flow) = &mut self.flow {
                    flow.end();
                }
            }
        }
    }

    /// Joue tant qu'il y a de quoi, puis éteint le haut-parleur.
    fn serve(&mut self) -> io::Result<()> {
        let Some(route) = Route::chosen() else {
            return Ok(());
        };
        if self.flow.is_none() && self.next.is_none() {
            return Ok(());
        }
        let speaker = Speaker::open(route)?;
        let mut quiet = 0;
        while quiet < PATIENCE {
            while let Ok(request) = self.waiting.try_recv() {
                self.receive(request);
            }
            speaker.play(&self.block())?;
            quiet = if self.flow.is_some() || self.sound.is_some() {
                0
            } else {
                quiet + 1
            };
        }
        Ok(())
    }

    fn block(&mut self) -> [i16; BLOCK] {
        let mut block = [0; BLOCK];
        if self.sound.is_none()
            && let Some((sound, volume)) = self.next.take()
        {
            self.shared.queued.store(false, Ordering::Relaxed);
            self.sound = Some((sound.samples(volume), 0));
        }
        let busy = self.sound.is_some();
        if let Some((samples, place)) = &mut self.sound {
            let rest = samples.get(*place..).unwrap_or_default();
            for (sample, source) in block.iter_mut().zip(rest) {
                *sample = *source;
            }
            *place += BLOCK;
            if *place >= samples.len() {
                self.sound = None;
            }
        }
        let volume = self.shared.volume.load(Ordering::Relaxed);
        if let Some(flow) = &mut self.flow
            && !flow.add(&mut block, volume, busy)
        {
            self.flow = None;
        }
        block
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sound_is_cut_in_blocks_and_ends() {
        let (requests, waiting) = channel();
        let mut deck = Deck {
            waiting,
            shared: Arc::default(),
            sound: None,
            next: Some((Sound::Notice, 10)),
            flow: None,
        };
        let whole = Sound::Notice.samples(10);
        let mut heard = Vec::new();
        loop {
            heard.extend(deck.block());
            if deck.sound.is_none() {
                break;
            }
        }
        assert_eq!(heard.get(..whole.len()), Some(whole.as_slice()));
        assert!(heard.len() - whole.len() < BLOCK);
        drop(requests);
    }
}
