//! Ce qui joue la radio, dans deux fils : l'un reçoit, l'autre décode et fait entendre.

use std::{
    io::{self, Read},
    sync::{
        Arc, Mutex, PoisonError,
        mpsc::{self, Receiver, RecvTimeoutError, Sender, SyncSender, TryRecvError},
    },
    thread,
    time::{Duration, Instant},
};

use appli::audio::{Converter, Output};
use nanomp3_core::{Decoder, MAX_SAMPLES_PER_FRAME};
use reseau::{Live, Trouble};

use crate::tape::{Piece, Tape};

/// Octets reçus d'avance avant de commencer : deux secondes d'une radio ordinaire.
const AHEAD: usize = 32 << 10;
/// Le décodeur a besoin de voir plusieurs trames d'avance pour ne pas s'y perdre.
const LEAST: usize = 12 << 10;
/// Taille d'une lecture, et morceaux qui peuvent attendre d'être joués.
const READ: usize = 4 << 10;
const WAITING: usize = 64;
/// Sans un son après autant d'octets, ce n'est pas du MP3.
const DOUBT: usize = 200 << 10;
/// Temps entre deux regards sur les ordres, quand le son manque.
const GLANCE: Duration = Duration::from_millis(100);
/// Un silence plus long se dit à l'écran.
const NOTICED: Duration = Duration::from_secs(1);
/// Attente avant de se rebrancher : la première, puis le double à chaque échec.
const FIRST_RETRY: Duration = Duration::from_secs(1);
const LAST_RETRY: Duration = Duration::from_secs(15);

/// Ce qu'on entend.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Signal {
    #[default]
    Silent,
    /// Pas encore de son, ou plus.
    Seeking,
    Heard,
    /// Ce poste n'envoie pas de MP3.
    Unreadable,
}

/// Ce que l'écran montre.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Status {
    pub signal: Signal,
    /// Ce que la radio dit jouer, parfois vide.
    pub title: String,
}

type Listen = fn(&str) -> Result<Live, Trouble>;

enum Order {
    Tune(String),
    Stop,
}

/// Le poste de radio. Il s'arrête quand on l'oublie.
pub struct Engine {
    orders: Sender<Order>,
    status: Arc<Mutex<Status>>,
}

impl Engine {
    pub fn start(output: Output, listen: Listen) -> Self {
        let (orders, received) = mpsc::channel();
        let status = Arc::new(Mutex::new(Status::default()));
        let mut player = Player {
            orders: received,
            status: Arc::clone(&status),
            output,
            listen,
        };
        thread::spawn(move || {
            if let Err(e) = player.run() {
                eprintln!("son : {e}");
            }
        });
        Self { orders, status }
    }

    /// Écoute cette adresse, à la place de la précédente.
    pub fn tune(&self, address: &str) {
        self.show(Signal::Seeking);
        // L'autre fil ne s'arrête que si l'interface a disparu, et l'appli avec elle.
        let _ = self.orders.send(Order::Tune(address.to_owned()));
    }

    pub fn stop(&self) {
        self.show(Signal::Silent);
        let _ = self.orders.send(Order::Stop);
    }

    /// Sans attendre que l'autre fil ait lu l'ordre.
    fn show(&self, signal: Signal) {
        *self.status.lock().unwrap_or_else(PoisonError::into_inner) = Status {
            signal,
            title: String::new(),
        };
    }

    pub fn status(&self) -> Status {
        let status = self.status.lock();
        status.unwrap_or_else(PoisonError::into_inner).clone()
    }
}

/// Pourquoi un poste ne joue plus.
enum End {
    Ordered(Order),
    /// Coupé. Vrai si on l'a entendu.
    Cut(bool),
    Unreadable,
    /// L'écran n'est plus là.
    Alone,
}

struct Player {
    orders: Receiver<Order>,
    status: Arc<Mutex<Status>>,
    output: Output,
    listen: Listen,
}

impl Player {
    fn run(&mut self) -> io::Result<()> {
        let mut wanted = None;
        let mut pause = FIRST_RETRY;
        loop {
            let Some(address) = wanted.take() else {
                match self.orders.recv() {
                    Ok(Order::Tune(address)) => wanted = Some(address),
                    Ok(Order::Stop) => self.set(|status| *status = Status::default()),
                    Err(_) => return Ok(()),
                }
                pause = FIRST_RETRY;
                continue;
            };
            let order = match self.play(&address)? {
                End::Ordered(order) => order,
                End::Alone => return Ok(()),
                End::Unreadable => {
                    self.set(|status| status.signal = Signal::Unreadable);
                    continue;
                }
                End::Cut(heard) => {
                    self.set(|status| status.signal = Signal::Seeking);
                    if heard {
                        pause = FIRST_RETRY;
                    }
                    match self.orders.recv_timeout(pause) {
                        Ok(order) => order,
                        Err(RecvTimeoutError::Disconnected) => return Ok(()),
                        Err(RecvTimeoutError::Timeout) => {
                            pause = (pause * 2).min(LAST_RETRY);
                            Order::Tune(address)
                        }
                    }
                }
            };
            match order {
                Order::Tune(address) => wanted = Some(address),
                Order::Stop => self.set(|status| *status = Status::default()),
            }
        }
    }

    /// Change ce que l'écran montre.
    fn set(&self, change: impl FnOnce(&mut Status)) {
        change(&mut self.status.lock().unwrap_or_else(PoisonError::into_inner));
    }

    /// Joue un poste jusqu'à ce qu'il se coupe, ou qu'un ordre arrive.
    fn play(&mut self, address: &str) -> io::Result<End> {
        self.set(|status| {
            *status = Status {
                signal: Signal::Seeking,
                title: String::new(),
            }
        });
        let (sender, pieces) = mpsc::sync_channel(WAITING);
        let (listen, address) = (self.listen, address.to_owned());
        // Il s'arrête de lui-même quand `pieces` disparaît.
        thread::spawn(move || receive(listen, &address, &sender));

        let mut sound = Sound::default();
        let (mut flowing, mut heard, mut received) = (false, false, 0_usize);
        let mut quiet_since = Instant::now();
        loop {
            match self.orders.try_recv() {
                Ok(order) => return Ok(End::Ordered(order)),
                Err(TryRecvError::Disconnected) => return Ok(End::Alone),
                Err(TryRecvError::Empty) => {}
            }
            let enough = if flowing { LEAST } else { AHEAD };
            if sound.bytes.len() < enough {
                match pieces.recv_timeout(GLANCE) {
                    Ok(Piece::Sound(bytes)) => {
                        received += bytes.len();
                        sound.bytes.extend(bytes);
                    }
                    Ok(Piece::Title(title)) => self.set(|status| status.title = title),
                    Err(RecvTimeoutError::Disconnected) => return Ok(End::Cut(heard)),
                    Err(RecvTimeoutError::Timeout) => {
                        // Ce qui est déjà dans la carte son joue encore un peu.
                        flowing = false;
                        if quiet_since.elapsed() > NOTICED {
                            self.set(|status| status.signal = Signal::Seeking);
                        }
                    }
                }
                continue;
            }
            flowing = true;
            let samples = sound.decode();
            if samples.is_empty() {
                if !heard && received > DOUBT {
                    return Ok(End::Unreadable);
                }
                continue;
            }
            if !heard || quiet_since.elapsed() > NOTICED {
                self.set(|status| status.signal = Signal::Heard);
            }
            heard = true;
            self.output.play(samples)?;
            quiet_since = Instant::now();
        }
    }
}

/// Le MP3 reçu, et de quoi en faire du son.
struct Sound {
    bytes: Vec<u8>,
    decoder: Decoder,
    converter: Converter,
    frame: Vec<i16>,
    samples: Vec<i16>,
}

impl Default for Sound {
    fn default() -> Self {
        Self {
            bytes: Vec::new(),
            decoder: Decoder::new(),
            converter: Converter::default(),
            frame: vec![0; MAX_SAMPLES_PER_FRAME],
            samples: Vec::new(),
        }
    }
}

impl Sound {
    /// Décode la trame suivante. Le résultat est vide si elle était illisible.
    fn decode(&mut self) -> &[i16] {
        self.samples.clear();
        let (used, found) = self.decoder.decode(&self.bytes, &mut self.frame);
        // Un décodeur qui n'avance pas tournerait sans fin.
        self.bytes.drain(..used.max(1).min(self.bytes.len()));
        if let Ok(info) = found {
            let channels = usize::from(info.channels.num());
            let frame = self.frame.get(..info.samples_produced * channels);
            let frame = frame.unwrap_or_default();
            self.converter
                .convert(frame, info.sample_rate, channels, &mut self.samples);
        }
        &self.samples
    }
}

/// Reçoit un poste, et fait attendre le serveur quand assez de son est en avance.
fn receive(listen: Listen, address: &str, pieces: &SyncSender<Piece>) {
    let mut live = match listen(address) {
        Ok(live) => live,
        Err(e) => {
            eprintln!("poste : {e}");
            return;
        }
    };
    let mut tape = Tape::new(live.every);
    let mut bytes = vec![0; READ];
    loop {
        let length = match live.sound.read(&mut bytes) {
            Ok(0) => return,
            Ok(length) => length,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => {
                eprintln!("poste coupe : {e}");
                return;
            }
        };
        let read = bytes.get(..length).unwrap_or_default();
        if !tape.cut(read, |piece| pieces.send(piece).is_ok()) {
            return;
        }
    }
}
