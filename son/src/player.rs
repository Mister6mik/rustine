//! Joue les sons à part, pour que l'écran ne les attende jamais.

use std::{
    io,
    sync::mpsc::{Receiver, SyncSender, TryRecvError, sync_channel},
    thread,
};

use crate::{
    speaker::{Route, Speaker},
    tone::Sound,
};

/// Silence avant d'éteindre, en blocs de 21 millisecondes : une sonnerie qui se répète ne
/// rallume pas l'amplificateur à chaque fois.
const PATIENCE: usize = 48;

type Request = (Sound, u8);

/// Le fil qui joue.
#[derive(Debug)]
pub struct Player {
    requests: SyncSender<Request>,
}

impl Player {
    /// Lance le fil. `report` reçoit les erreurs de la carte son.
    ///
    /// # Errors
    ///
    /// Si le fil ne démarre pas.
    pub fn start(report: impl Fn(&io::Error) + Send + 'static) -> io::Result<Self> {
        // Un son en attente au plus : des sons en retard n'auraient plus de sens.
        let (requests, waiting) = sync_channel(1);
        thread::Builder::new()
            .name("son".to_owned())
            .spawn(move || {
                while let Ok(request) = waiting.recv() {
                    if let Err(e) = serve(request, &waiting) {
                        report(&e);
                    }
                }
            })?;
        Ok(Self { requests })
    }

    /// Joue un son, après celui en cours. Sans effet à volume nul, ou si un autre attend déjà.
    pub fn play(&self, sound: Sound, volume: u8) {
        if volume > 0 {
            let _ = self.requests.try_send((sound, volume));
        }
    }
}

/// Joue ce son et ceux qui le suivent de près, puis éteint le haut-parleur.
fn serve(first: Request, waiting: &Receiver<Request>) -> io::Result<()> {
    let Some(route) = Route::chosen() else {
        return Ok(());
    };
    let speaker = Speaker::open(route)?;
    let mut next = Some(first);
    let mut quiet = 0;
    while quiet < PATIENCE {
        if let Some((sound, volume)) = next {
            speaker.play(&sound.samples(volume))?;
            quiet = 0;
        } else {
            speaker.silence(1)?;
            quiet += 1;
        }
        next = match waiting.try_recv() {
            Ok(request) => Some(request),
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => break,
        };
    }
    Ok(())
}
