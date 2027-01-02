//! Le service : il allume la radio, se connecte au réseau connu le plus proche et y reste.

use std::{
    fs::{self, DirBuilder},
    io,
    os::{
        fd::AsFd,
        unix::{fs::DirBuilderExt, net::UnixDatagram, process::CommandExt},
    },
    path::Path,
    process::{Child, Command, Stdio},
    thread,
    time::{Duration, Instant},
};

use commun::wifi::{self, Name, Order, Phase, Security, State, Step as Stage};
use nix::{
    errno::Errno,
    poll::{PollFd, PollFlags, PollTimeout, poll},
    sys::{
        prctl::set_pdeathsig,
        signal::{SigSet, Signal},
        signalfd::{SfdFlags, SignalFd},
    },
};
use puces::partitions;

use crate::{
    chip::{self, Chip},
    known::{Access, Mark, Memory},
    packets::Packets,
    radio::{self, Event, INTERFACE, Radio},
    report::{self, say},
    scan::Borne,
    wpa::{self, Handshake, Step},
};

const MEMORY: &str = "/data/wifi";
/// Réglages d'usine de la radio, propres à chaque téléphone.
const FACTORY: &str = "/run/nvdata";
const CALIBRATION: &str = "/run/nvdata/APCFG/APRDEB/WIFI";
/// Appelé par `udhcpc` à chaque adresse obtenue ou perdue.
const ADDRESS_SCRIPT: &str = "/etc/adresse.sh";

/// Temps laissé à la borne pour accepter et échanger les clés.
const JOIN_TIME: Duration = Duration::from_secs(12);
/// Temps laissé à la borne pour donner une adresse, avant de tout reprendre.
const ADDRESS_TIME: Duration = Duration::from_secs(40);
/// Passé ce temps sans plantage, la radio est jugée saine.
const TRIAL: Duration = Duration::from_secs(60);
/// Attentes entre deux essais de connexion.
const SHORTEST: Duration = Duration::from_secs(3);
const LONGEST: Duration = Duration::from_secs(120);
const IDLE: Duration = Duration::from_secs(30);

const REFUSED: &str = "Mot de passe refusé.";

/// Connexion à une borne.
struct Session {
    borne: Borne,
    /// Clé à retenir si la connexion réussit.
    access: Access,
    packets: Packets,
    /// Absent pour un réseau ouvert.
    handshake: Option<Handshake>,
    /// La borne nous a acceptés.
    joined: bool,
    /// Le trafic est permis.
    open: bool,
    /// Demandée à l'instant par l'utilisateur, et non reprise toute seule.
    asked: bool,
    /// Programme qui demande une adresse.
    address: Option<Child>,
    deadline: Option<Instant>,
}

impl Drop for Session {
    fn drop(&mut self) {
        if let Some(mut program) = self.address.take() {
            let _ = program.kill();
            let _ = program.wait();
        }
    }
}

/// Le service et tout ce qu'il tient ouvert.
struct Service {
    orders: UnixDatagram,
    signals: SignalFd,
    memory: Memory,
    chip: Option<Chip>,
    radio: Option<Radio>,
    session: Option<Session>,
    /// Bornes de la dernière recherche.
    bornes: Vec<Borne>,
    state: State,
    /// État déjà publié.
    published: Option<String>,
    /// Prochain essai de connexion, et attente qui le suivra.
    retry_at: Option<Instant>,
    delay: Duration,
    /// Moment où la radio sera jugée saine.
    trial_until: Option<Instant>,
    /// Réseau dont la connexion vient d'être abandonnée : ne pas y revenir tout seul.
    avoided: Option<Name>,
}

/// Lance le service. Ne revient qu'à l'arrêt du téléphone.
pub fn run() -> io::Result<()> {
    let _ = fs::remove_dir_all(wifi::FOLDER);
    DirBuilder::new().mode(0o700).create(wifi::FOLDER)?;
    let orders = UnixDatagram::bind(wifi::orders_path())?;
    orders.set_nonblocking(true)?;
    let mut mask = SigSet::empty();
    mask.add(Signal::SIGTERM);
    mask.thread_block()?;
    let signals = SignalFd::with_flags(&mask, SfdFlags::SFD_CLOEXEC | SfdFlags::SFD_NONBLOCK)?;
    let mut service = Service {
        orders,
        signals,
        memory: Memory::open(Path::new(MEMORY)),
        chip: None,
        radio: None,
        session: None,
        bornes: Vec::new(),
        state: State::default(),
        published: None,
        retry_at: None,
        delay: SHORTEST,
        trial_until: None,
        avoided: None,
    };
    service.resume();
    service.serve()
}

/// Vrai si la mémoire du téléphone est montée.
fn has_data() -> bool {
    fs::read_to_string("/proc/mounts")
        .is_ok_and(|mounts| mounts.lines().any(|l| l.split(' ').nth(1) == Some("/data")))
}

/// Signale un réglage qui n'a pas pu être enregistré.
fn keep(result: io::Result<()>) {
    if let Err(e) = result {
        say(&format!("{MEMORY} : {e}"));
    }
}

fn sooner(a: Option<Instant>, b: Option<Instant>) -> Option<Instant> {
    a.into_iter().chain(b).min()
}

impl Service {
    /// Rallume le Wi-Fi s'il l'était, sauf si le dernier allumage a mal fini.
    fn resume(&mut self) {
        // `/data` est montée un peu après le lancement des programmes.
        for _ in 0..20 {
            if has_data() {
                break;
            }
            thread::sleep(Duration::from_millis(500));
        }
        self.memory = Memory::open(Path::new(MEMORY));
        if !self.memory.has(Mark::On) {
            return;
        }
        if self.memory.has(Mark::Trying) {
            say("le dernier allumage a mal fini : le Wi-Fi reste éteint");
            self.state.problem =
                Some("Le téléphone a redémarré juste après l'allumage.".to_owned());
            keep(self.memory.set(Mark::Trying, false));
            return;
        }
        self.turn_on();
    }

    fn serve(&mut self) -> io::Result<()> {
        loop {
            self.publish();
            self.wait()?;
            if let Ok(Some(_)) = self.signals.read_signal() {
                self.leave();
                keep(self.memory.set(Mark::Trying, false));
                return Ok(());
            }
            // Un ordre tient largement dans ce tampon.
            let mut text = [0; 1024];
            while let Ok(length) = self.orders.recv(&mut text) {
                let order = str::from_utf8(text.get(..length).unwrap_or_default()).ok();
                if let Some(order) = order.and_then(Order::parse) {
                    self.obey(order);
                }
            }
            if let Err(e) = self.follow() {
                say(&format!("connexion : {e}"));
                self.lose(None);
            }
            self.keep_time();
        }
    }

    /// Attend un ordre, une annonce de la radio, une trame ou une échéance.
    fn wait(&self) -> io::Result<()> {
        let session = self.session.as_ref();
        let deadline = [
            self.retry_at,
            self.trial_until,
            session.and_then(|session| session.deadline),
        ]
        .into_iter()
        .fold(None, sooner);
        let time = deadline.map_or(IDLE, |when| {
            when.saturating_duration_since(Instant::now()).min(IDLE)
        });
        let mut watched = vec![self.orders.as_fd(), self.signals.as_fd()];
        watched.extend(self.radio.as_ref().map(AsFd::as_fd));
        watched.extend(session.map(|session| session.packets.as_fd()));
        let mut watched: Vec<_> = watched
            .into_iter()
            .map(|fd| PollFd::new(fd, PollFlags::POLLIN))
            .collect();
        // Arrondi au-dessus, sinon la dernière milliseconde tournerait à vide.
        let time = PollTimeout::try_from(time + Duration::from_millis(1))
            .unwrap_or(PollTimeout::from(1000_u16));
        match poll(&mut watched, time) {
            Ok(_) | Err(Errno::EINTR) => Ok(()),
            Err(e) => Err(e.into()),
        }
    }

    /// Publie l'état s'il a changé.
    fn publish(&mut self) {
        for network in &mut self.state.networks {
            network.known = self.memory.find(&network.name).is_some();
        }
        let text = self.state.to_text();
        if self.published.as_ref() == Some(&text) {
            return;
        }
        let path = wifi::state_path();
        let temporary = path.with_extension("nouveau");
        let written = fs::write(&temporary, &text).and_then(|()| fs::rename(&temporary, path));
        match written {
            Ok(()) => self.published = Some(text),
            Err(e) => say(&format!("état : {e}")),
        }
    }

    fn obey(&mut self, order: Order) {
        match order {
            Order::TurnOn => {
                self.avoided = None;
                keep(self.memory.set(Mark::On, true));
                self.forget_problem();
                self.turn_on();
            }
            Order::TurnOff => {
                keep(self.memory.set(Mark::On, false));
                self.turn_off();
            }
            Order::Search => {
                if self.search().is_some() && self.session.is_none() {
                    self.join_known();
                }
            }
            Order::Connect(name, secret) => {
                let known = self.memory.find(&name);
                let access = match &secret {
                    Some(secret) => wpa::master(&secret.0, &name.0).map(Access::Key),
                    None => known,
                };
                if secret.is_some() && access.is_none() {
                    let problem = "Un mot de passe a de 8 à 63 lettres sans accent.";
                    self.state.problem = Some(problem.to_owned());
                    return;
                }
                self.avoided = None;
                self.join(&name, access, true);
            }
            Order::Cancel => {
                // Trop tard si la connexion vient d'aboutir : elle est gardée.
                if self.state.phase == Phase::Connecting {
                    self.avoided = self.state.current.clone();
                    self.leave();
                    self.forget_problem();
                } else if self.state.phase == Phase::On && self.retry_at.is_some() {
                    // L'essai a échoué, et le suivant est déjà prévu.
                    self.avoided = self.state.current.clone();
                }
                self.retry_at = None;
            }
            Order::Forget(name) => {
                keep(self.memory.forget(&name));
                if self.state.current.as_ref() == Some(&name) {
                    self.leave();
                    self.retry_at = None;
                }
            }
            Order::Address(address) => self.address_changed(address),
        }
    }

    fn turn_on(&mut self) {
        if self.radio.is_some() {
            return;
        }
        report::restart();
        self.state = State {
            phase: Phase::Starting,
            networks: std::mem::take(&mut self.state.networks),
            ..State::default()
        };
        self.publish();
        keep(self.memory.set(Mark::Trying, true));
        self.trial_until = Some(Instant::now() + TRIAL);
        match self.start_radio() {
            Ok(mut radio) => {
                say("radio allumée");
                // Après un plantage du service, l'ancienne connexion peut encore être là.
                if radio.disconnect().is_ok() {
                    forget_address();
                }
                self.radio = Some(radio);
                self.state.phase = Phase::On;
                self.delay = SHORTEST;
                if self.search().is_some() {
                    self.join_known();
                }
            }
            Err(e) => {
                say(&format!("ÉCHEC : {e}"));
                report::save_kernel_messages();
                self.state.phase = Phase::Off;
                self.state.problem = Some("La radio ne s'allume pas.".to_owned());
            }
        }
    }

    /// Un message avant chaque étape : si le téléphone redémarre, on saura laquelle est en
    /// cause.
    fn start_radio(&mut self) -> io::Result<Radio> {
        if !radio::exists() {
            let chip = match self.chip.take() {
                Some(chip) => chip,
                None => start_chip()?,
            };
            say("chargement du pilote Wi-Fi");
            let enabled = chip.enable();
            self.chip = Some(chip);
            enabled?;
            for _ in 0..100 {
                if radio::exists() {
                    break;
                }
                thread::sleep(Duration::from_millis(100));
            }
        }
        Radio::open()
    }

    fn turn_off(&mut self) {
        self.leave();
        self.retry_at = None;
        self.trial_until = None;
        if let Some(radio) = self.radio.take() {
            let closed = radio.close();
            let disabled = self.chip.as_ref().map_or(Ok(()), |_| chip::disable());
            for result in [closed, disabled] {
                if let Err(e) = result {
                    say(&format!("extinction : {e}"));
                }
            }
            say("radio éteinte");
        }
        keep(self.memory.set(Mark::Trying, false));
        self.bornes.clear();
        self.state = State::default();
    }

    /// Cherche les réseaux. `None` si la radio est éteinte ou ne répond pas.
    fn search(&mut self) -> Option<()> {
        self.radio.as_ref()?;
        self.state.searching = true;
        self.publish();
        let found = self.radio.as_mut()?.scan();
        self.state.searching = false;
        match found {
            Ok(bornes) => {
                say(&format!("{} réseau(x) à portée", bornes.len()));
                self.state.networks = bornes.iter().map(|b| b.network.clone()).collect();
                self.bornes = bornes;
                Some(())
            }
            Err(e) => {
                say(&format!("recherche : {e}"));
                None
            }
        }
    }

    /// Rejoint le réseau connu le plus proche, ou réessaiera plus tard.
    fn join_known(&mut self) {
        self.retry_at = None;
        if self.memory.is_empty() {
            return;
        }
        let names = self.bornes.iter().map(|borne| borne.network.name.clone());
        let mut names = names.filter(|name| self.avoided.as_ref() != Some(name));
        let known = names.find_map(|name| Some((self.memory.find(&name)?, name)));
        if let Some((access, name)) = known {
            self.join(&name, Some(access), false);
        } else {
            self.try_later();
        }
    }

    fn forget_problem(&mut self) {
        self.state.problem = None;
        self.state.refused = false;
    }

    fn try_later(&mut self) {
        self.retry_at = Some(Instant::now() + self.delay);
        self.delay = (self.delay * 2).min(LONGEST);
    }

    /// Demande à rejoindre un réseau déjà trouvé.
    fn join(&mut self, name: &Name, access: Option<Access>, asked: bool) {
        self.leave();
        self.forget_problem();
        let borne = self.bornes.iter().find(|b| b.network.name == *name);
        let Some(borne) = borne.cloned() else {
            self.state.problem = Some("Ce réseau n'est plus à portée.".to_owned());
            return;
        };
        let access = match (borne.network.security, access) {
            (Security::Open, _) => Access::Free,
            (Security::Wpa2, Some(Access::Key(key))) => Access::Key(key),
            (Security::Wpa2, _) => {
                self.state.problem = Some("Il faut un mot de passe.".to_owned());
                return;
            }
            _ => {
                self.state.problem = Some("Cette protection n'est pas gérée.".to_owned());
                return;
            }
        };
        let Some(radio) = &mut self.radio else {
            return;
        };
        say(&format!("connexion à {} dBm", borne.network.signal));
        // La prise est ouverte avant la demande : la première trame arrive très vite.
        let started = Packets::open(radio.index()).and_then(|packets| {
            // Une ancienne réponse ne doit pas passer pour la nouvelle.
            radio.read_events()?;
            radio.connect(&borne)?;
            Ok(packets)
        });
        match started {
            Ok(packets) => {
                let handshake = match (access, borne.terms.clone()) {
                    (Access::Key(key), Some(terms)) => {
                        Some(Handshake::new(key, borne.address, radio.address, terms))
                    }
                    _ => None,
                };
                self.state.phase = Phase::Connecting;
                self.state.step = Stage::Answer;
                self.state.current = Some(name.clone());
                self.session = Some(Session {
                    borne,
                    access,
                    packets,
                    handshake,
                    joined: false,
                    open: false,
                    asked,
                    address: None,
                    deadline: Some(Instant::now() + JOIN_TIME),
                });
            }
            Err(e) => {
                say(&format!("connexion impossible : {e}"));
                self.state.problem = Some("Connexion impossible.".to_owned());
                self.try_later();
            }
        }
    }

    /// Traite ce qui est arrivé par la radio.
    fn follow(&mut self) -> io::Result<()> {
        let Some(radio) = &self.radio else {
            return Ok(());
        };
        for event in radio.read_events()? {
            self.radio_said(event);
        }
        // Les trames attendent que la borne nous ait acceptés.
        while let (Some(radio), Some(session)) = (&mut self.radio, &mut self.session) {
            if !session.joined {
                break;
            }
            let Some((from, data)) = session.packets.read()? else {
                break;
            };
            let Some(handshake) = &mut session.handshake else {
                continue;
            };
            if from != session.borne.address {
                continue;
            }
            let steps = handshake.receive(&data)?;
            let done = handshake.is_done();
            for step in steps {
                perform(radio, session, step)?;
            }
            if done && !session.open {
                if let Err(e) = radio.authorize(session.borne.address) {
                    // Certains pilotes ouvrent le trafic seuls, dès que la clé est là.
                    say(&format!("autorisation : {e}"));
                }
                self.opened();
            }
        }
        Ok(())
    }

    fn radio_said(&mut self, event: Event) {
        let Some(session) = &mut self.session else {
            return;
        };
        match event {
            Event::Joined => {
                say("la borne accepte");
                session.joined = true;
                self.state.step = Stage::Password;
                if session.handshake.is_none() {
                    self.opened();
                }
            }
            Event::Refused(code) => {
                say(&format!("la borne refuse, code {code}"));
                self.lose(None);
            }
            Event::Left(code) => {
                say(&format!("connexion rompue, code {code}"));
                // La borne part sans donner ses clés : elle n'a pas aimé les nôtres.
                let wrong = session.joined && !session.open;
                self.lose(wrong.then_some(REFUSED));
            }
            Event::Roamed => {
                say("la puce a changé de borne");
                self.lose(None);
            }
        }
    }

    /// Le trafic passe : il reste à obtenir une adresse.
    fn opened(&mut self) {
        let Some(session) = &mut self.session else {
            return;
        };
        say("clés échangées, demande d'une adresse");
        session.open = true;
        self.state.step = Stage::Address;
        session.deadline = Some(Instant::now() + ADDRESS_TIME);
        match ask_address() {
            Ok(program) => session.address = Some(program),
            Err(e) => say(&format!("demande d'adresse : {e}")),
        }
        let (name, access) = (session.borne.network.name.clone(), session.access);
        let result = self.memory.remember(&name, access);
        keep(result);
    }

    fn address_changed(&mut self, address: Option<String>) {
        let Some(session) = self.session.as_mut().filter(|session| session.open) else {
            return;
        };
        if address.is_some() {
            say("adresse obtenue");
            session.deadline = None;
            self.delay = SHORTEST;
            self.state.phase = Phase::Connected;
            self.forget_problem();
        } else if self.state.address.is_some() {
            say("adresse perdue");
            session.deadline = Some(Instant::now() + ADDRESS_TIME);
            self.state.phase = Phase::Connecting;
            self.state.step = Stage::Address;
        }
        self.state.address = address;
    }

    /// La connexion est perdue ou refusée : la reprendre plus tard, sauf un mauvais mot de
    /// passe qui vient d'être tapé.
    fn lose(&mut self, problem: Option<&str>) {
        let Some(session) = &self.session else {
            return;
        };
        let give_up = session.asked && !session.open;
        self.leave();
        if give_up {
            let problem = problem.unwrap_or("La connexion n'a pas abouti.");
            self.state.problem = Some(problem.to_owned());
            self.state.refused = problem == REFUSED;
        }
        self.try_later();
    }

    /// Quitte le réseau en cours.
    fn leave(&mut self) {
        if self.session.take().is_some()
            && let Some(radio) = &mut self.radio
        {
            // Déjà rompue par la borne, la connexion n'est plus à quitter.
            let _ = radio.disconnect();
            forget_address();
        }
        self.state.address = None;
        self.state.current = None;
        if self.radio.is_some() {
            self.state.phase = Phase::On;
        }
    }

    /// Fait ce dont l'heure est venue.
    fn keep_time(&mut self) {
        let due = |when: Option<Instant>| when.is_some_and(|when| when <= Instant::now());
        if due(self.trial_until) {
            self.trial_until = None;
            keep(self.memory.set(Mark::Trying, false));
        }
        if due(self.session.as_ref().and_then(|session| session.deadline)) {
            let joined = self.session.as_ref().is_some_and(|s| s.joined && !s.open);
            say("la borne ne répond plus");
            self.lose(joined.then_some(REFUSED));
        }
        if due(self.retry_at) {
            self.retry_at = None;
            if self.session.is_none() {
                if self.search().is_some() {
                    self.join_known();
                } else {
                    self.try_later();
                }
            }
        }
    }
}

fn start_chip() -> io::Result<Chip> {
    say("lecture de la partition vendor");
    partitions::mount_vendor("/vendor")?;
    say("allumage de la puce radio");
    let calibration = partitions::mount_partition("nvdata", FACTORY)
        .and_then(|()| fs::read(CALIBRATION))
        .inspect_err(|e| say(&format!("pas de réglages d'usine : {e}")));
    chip::start(calibration.ok())
}

fn perform(radio: &mut Radio, session: &Session, step: Step) -> io::Result<()> {
    let borne = session.borne.address;
    match step {
        Step::Send(frame) => session.packets.send(borne, &frame),
        Step::Traffic(key) => radio.set_traffic_key(borne, &key),
        Step::Group {
            index,
            key,
            sequence,
        } => {
            let group = session.borne.terms.as_ref().map_or(wpa::CCMP, |t| t.group);
            radio.set_group_key(group, index, &key, sequence)
        }
    }
}

/// Lance `udhcpc`, qui demande une adresse puis la renouvelle.
fn ask_address() -> io::Result<Child> {
    let mut command = Command::new("/bin/busybox");
    command
        .args(["udhcpc", "-f", "-i", INTERFACE, "-s", ADDRESS_SCRIPT])
        .args(["-x", "hostname:rustine"])
        .env_clear()
        .env("PATH", "/bin:/sbin")
        .current_dir("/")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    // SAFETY: entre fork et exec, seules des fonctions async-signal-safe sont permises.
    // La closure ne fait que sigprocmask(2) et prctl(2), ne capture rien, et convertir un
    // errno en io::Error n'alloue pas.
    unsafe {
        command.pre_exec(|| {
            // Le service bloque SIGTERM et un enfant hérite de ce masque.
            SigSet::empty().thread_set_mask()?;
            // Si le service plante, sa demande d'adresse s'arrête avec lui.
            set_pdeathsig(Signal::SIGKILL)?;
            Ok(())
        });
    }
    command.spawn()
}

/// Retire l'adresse et les serveurs de noms, qui ne valent que pour le réseau quitté.
fn forget_address() {
    let done = Command::new(ADDRESS_SCRIPT)
        .arg("deconfig")
        .env_clear()
        .env("PATH", "/bin:/sbin")
        .env("interface", INTERFACE)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
    if let Err(e) = done {
        say(&format!("{ADDRESS_SCRIPT} : {e}"));
    }
}
