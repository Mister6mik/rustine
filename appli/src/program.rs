//! Fait tourner une appli : reçoit les touchers, dessine et envoie l'image.

use std::{
    env,
    fs::File,
    io,
    os::{
        fd::{AsFd, BorrowedFd},
        unix::fs::FileExt,
    },
    process::ExitCode,
    time::{Duration, Instant},
};

use nix::{
    errno::Errno,
    poll::{PollFd, PollFlags, PollTimeout, poll},
};

pub use crate::protocol::{
    About, Access, Action, Activity, Header, Media, Needs, Outcome, Sign, Wanted,
};
use crate::{
    alarm::Alarm,
    canvas::Canvas,
    protocol::{DEPOT, FILES, FromApp, INTERNET, MICROPHONE, SIZE, ToApp, post, receive},
    theme,
    widgets::Touch,
};

/// Ce qui arrive à une appli, en dehors des touchers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Event {
    /// Elle est affichée.
    Show,
    /// Elle est cachée, ou l'écran s'éteint : enregistrer, et mettre en pause.
    Hide,
    /// Flèche retour, seulement si l'en-tête la demande.
    Back,
    /// Action de l'en-tête.
    Action,
    /// L'utilisateur ferme l'appli, et sait ce qu'il perd. Elle s'arrête juste après.
    Close,
    /// L'accès à internet est refusé. Accordé, l'appli est relancée, et
    /// [`System::access`] le dit.
    Refused,
    /// Les fichiers reçus sont refusés. Accordés, l'appli est relancée, et [`System::files`] le
    /// dit.
    FilesRefused,
    /// Le micro est refusé. Accordé, l'appli est relancée, et [`System::microphone`] le dit.
    MicrophoneRefused,
    /// Le micro s'est tu : la carte a refusé, ou une autre appli l'écoute déjà.
    Deaf,
    /// Une installation ou un retrait demandé par le magasin avance, ou est fini.
    Packages(Outcome),
    /// Réponse à [`System::about`].
    About(About),
    /// Réponse à [`System::set_alarms`] et à [`System::forget_snooze`] : moment où un réveil
    /// repoussé sonnera de nouveau.
    Snoozed(Option<i64>),
    /// Jouer, ou se mettre en pause : le bouton de l'écran verrouillé, ou une autre appli qui
    /// joue.
    Play(bool),
    /// Volume du téléphone, de 0 à 10. Il est déjà appliqué au son de l'appli.
    Volume(u8),
}

/// Une appli. Les positions commencent sous l'en-tête.
pub trait Program {
    /// En-tête voulu. Il est relu après chaque événement.
    fn header(&self) -> Header;

    /// Dessine ce qui a changé, ou tout si `full`. La toile est alors déjà effacée.
    fn draw(&mut self, canvas: &mut Canvas, full: bool);

    /// Un doigt se pose, bouge ou se lève.
    fn touch(&mut self, touch: Touch, system: &mut System) {
        let _ = (touch, system);
    }

    /// Un événement du téléphone.
    fn event(&mut self, event: Event, system: &mut System) {
        let _ = (event, system);
    }

    /// Moment où `tick` doit être appelé, même si l'appli est cachée.
    fn deadline(&self) -> Option<Instant> {
        None
    }

    /// Appelé après chaque attente, parfois avant `deadline`.
    fn tick(&mut self, system: &mut System) {
        let _ = system;
    }

    /// Ce que l'appli fait même cachée : sa tuile porte alors une pastille, et l'écran
    /// verrouillé le dit.
    fn activity(&self) -> Option<Activity> {
        None
    }

    /// Ce que l'appli demande à l'écran tant qu'elle est affichée.
    fn needs(&self) -> Needs {
        Needs::default()
    }
}

/// Ce qu'une appli peut demander au téléphone.
#[derive(Debug, Default)]
pub struct System {
    requests: Vec<FromApp>,
    access: Access,
    files: Access,
    /// `None` si ce Rustine ne sait pas confier son micro.
    microphone: Option<Access>,
}

impl System {
    /// Un téléphone qui a déjà répondu, pour essayer une appli sans lui.
    #[must_use]
    pub fn with_access(access: Access) -> Self {
        Self {
            access,
            files: access,
            microphone: Some(access),
            ..Self::default()
        }
    }

    /// Fait vibrer le téléphone, une seconde au plus.
    pub fn vibrate(&mut self, milliseconds: u16) {
        self.requests.push(FromApp::Vibrate(milliseconds));
    }

    /// Joue la sonnerie de Rustine, une fois : elle dure moins d'une seconde. À réserver à ce
    /// que l'utilisateur a programmé lui-même.
    pub fn ring(&mut self) {
        self.requests.push(FromApp::Ring);
    }

    /// Passe au premier plan, et rallume l'écran.
    pub fn come_forward(&mut self) {
        self.requests.push(FromApp::Forward);
    }

    /// Dit ce qui est enregistré, en une phrase courte, pour rassurer après un plantage.
    pub fn kept(&mut self, sentence: &str) {
        self.requests.push(FromApp::Kept(sentence.to_owned()));
    }

    /// Ce que l'utilisateur a répondu sur l'accès à internet.
    #[must_use]
    pub fn access(&self) -> Access {
        self.access
    }

    /// Demande l'accès à internet, avec sa raison en une phrase : « Pour recevoir la météo. »
    /// À faire quand l'appli en a besoin, et qu'elle est affichée. La question n'est posée
    /// qu'une fois : après un refus, la réponse est [`Event::Refused`], tout de suite.
    pub fn ask_network(&mut self, reason: &str) {
        self.requests.push(FromApp::AskNetwork(reason.to_owned()));
    }

    /// Ce que l'utilisateur a répondu sur les fichiers reçus : le dossier
    /// [`RECEIVED`](crate::protocol::RECEIVED).
    #[must_use]
    pub fn files(&self) -> Access {
        self.files
    }

    /// Demande à lire les fichiers reçus, comme [`System::ask_network`]. Après un refus, la
    /// réponse est [`Event::FilesRefused`].
    pub fn ask_files(&mut self, reason: &str) {
        self.requests.push(FromApp::AskFiles(reason.to_owned()));
    }

    /// Ce que l'utilisateur a répondu pour le micro. `None` avant Rustine 25, qui ne sait pas
    /// le confier à une appli.
    #[must_use]
    pub fn microphone(&self) -> Option<Access> {
        self.microphone
    }

    /// Demande à écouter le micro, avec sa raison en une phrase. `appli.toml` doit contenir
    /// `micro = "oui"`.
    pub fn ask_microphone(&mut self, reason: &str) {
        self.requests
            .push(FromApp::AskMicrophone(reason.to_owned()));
    }

    /// Écoute le micro, ou arrête. Le son arrive par [`audio::Input`](crate::audio::Input), et
    /// le téléphone montre partout qu'il écoute.
    pub fn listen(&mut self, on: bool) {
        self.requests.push(FromApp::Listen(on));
    }

    /// Le micro n'entend rien du tout : passe au branchement suivant, pour la prochaine écoute.
    pub fn rewire(&mut self) {
        self.requests.push(FromApp::Rewire);
    }

    /// Ouvre Dépôt, pour recevoir des fichiers.
    pub fn open_depot(&mut self) {
        self.open(DEPOT);
    }

    /// Demande à l'utilisateur s'il veut cette appli de la liste, avant de la télécharger. La
    /// réponse est [`Event::Packages`]. Cette fonction et les suivantes sont réservées au
    /// magasin livré avec Rustine.
    pub fn ask_install(&mut self, wanted: Wanted) {
        self.requests.push(FromApp::Ask(wanted));
    }

    /// Demande d'installer le paquet [`DOWNLOADED`](crate::protocol::DOWNLOADED) de son dossier,
    /// qui vient de là. La réponse est [`Event::Packages`].
    pub fn install(&mut self, origin: &str) {
        self.requests.push(FromApp::Install(origin.to_owned()));
    }

    /// Demande de retirer une appli. La réponse est [`Event::Packages`].
    pub fn remove(&mut self, id: &str) {
        self.requests.push(FromApp::Remove(id.to_owned()));
    }

    /// Ouvre une autre appli.
    pub fn open(&mut self, id: &str) {
        self.requests.push(FromApp::Open(id.to_owned()));
    }

    /// Ouvre les réglages du Wi-Fi.
    pub fn open_wifi(&mut self) {
        self.requests.push(FromApp::Wifi);
    }

    /// Demande ce que le téléphone sait d'une appli. La réponse est [`Event::About`].
    pub fn about(&mut self, id: &str) {
        self.requests.push(FromApp::About(id.to_owned()));
    }

    /// Confie au téléphone les réveils qui doivent sonner, à la place des précédents : il s'en
    /// charge même si l'appli est fermée. La réponse est [`Event::Snoozed`]. Cette fonction et
    /// la suivante sont réservées au Réveil livré avec Rustine.
    pub fn set_alarms(&mut self, alarms: Vec<Alarm>) {
        self.requests.push(FromApp::Alarms(alarms));
    }

    /// Oublie le réveil repoussé.
    pub fn forget_snooze(&mut self) {
        self.requests.push(FromApp::Unsnooze);
    }

    /// Dit ce que l'appli fait entendre. Le son lui-même passe par [`audio`](crate::audio), et
    /// l'écran verrouillé montre [`Program::activity`] avec un bouton. La réponse, quand on
    /// l'utilise, est [`Event::Play`].
    pub fn set_media(&mut self, media: Media) {
        self.requests.push(FromApp::Media(media));
    }

    /// Change le volume du téléphone, de 0 à 10. `kept` est vrai quand le doigt se lève.
    pub fn set_volume(&mut self, volume: u8, kept: bool) {
        self.requests.push(FromApp::Volume(volume, kept));
    }

    /// Ramène à l'accueil.
    pub fn go_home(&mut self) {
        self.requests.push(FromApp::Home);
    }
}

/// Fait tourner l'appli jusqu'à ce que l'interface la ferme.
pub fn run(program: impl Program) -> ExitCode {
    let size = env::var(SIZE).ok();
    let size = size.as_deref().and_then(|size| {
        let (width, height) = size.split_once('x')?;
        Some((width.parse().ok()?, height.parse().ok()?))
    });
    let Some(size) = size else {
        eprintln!("Cette appli se lance depuis l'accueil de Rustine.");
        return ExitCode::FAILURE;
    };
    match serve(program, size) {
        // L'interface a fermé la prise : c'est la fin normale.
        Err(e) if e.kind() != io::ErrorKind::UnexpectedEof => {
            eprintln!("{e}");
            ExitCode::FAILURE
        }
        _ => ExitCode::SUCCESS,
    }
}

fn serve(mut program: impl Program, (width, height): (usize, usize)) -> io::Result<()> {
    let input = io::stdin();
    let socket = input.as_fd();
    let image = File::from(io::stdout().as_fd().try_clone_to_owned()?);
    let mut canvas = Canvas::new(width, height).map_err(io::Error::other)?;
    let answer = |name| match env::var(name).as_deref() {
        Ok("oui") => Access::Allowed,
        Ok(_) => Access::Refused,
        Err(_) => Access::Unknown,
    };
    let mut system = System {
        access: answer(INTERNET),
        files: answer(FILES),
        microphone: match env::var(MICROPHONE).as_deref() {
            Ok("oui") => Some(Access::Allowed),
            Ok("non") => Some(Access::Refused),
            Ok(_) => Some(Access::Unknown),
            Err(_) => None,
        },
        ..System::default()
    };
    let (mut visible, mut full, mut waiting) = (false, false, false);
    // Cachée, l'appli se redessine quand les couleurs changent : son image réduite sert encore.
    let (mut seen, mut stale) = (false, false);
    let mut header = None;
    let mut activity = None;
    let mut needs = Needs::default();
    loop {
        wait(socket, program.deadline())?;
        while let Some(message) = receive(socket)? {
            match message {
                ToApp::Look(look) => {
                    full |= look != canvas.look();
                    stale |= seen && full;
                    canvas.set_look(look);
                }
                ToApp::Show => {
                    (visible, full, seen) = (true, true, true);
                    program.event(Event::Show, &mut system);
                }
                ToApp::Hide => {
                    visible = false;
                    program.event(Event::Hide, &mut system);
                    system.requests.push(FromApp::Hidden);
                }
                ToApp::Shown => waiting = false,
                ToApp::Close => {
                    program.event(Event::Close, &mut system);
                    return Ok(());
                }
                ToApp::Touch(touch) => {
                    // Une appli apprend la place de ses boutons en se dessinant : un appui
                    // arrivé avant serait perdu.
                    if visible && std::mem::take(&mut full) {
                        canvas.clear(theme::BACKGROUND);
                        program.draw(&mut canvas, true);
                    }
                    program.touch(touch, &mut system);
                }
                message => pass_on(message, &mut program, &mut system),
            }
        }
        program.tick(&mut system);

        let wanted = program.header();
        if header.as_ref() != Some(&wanted) {
            post(socket, &FromApp::Header(wanted.clone()))?;
            header = Some(wanted);
        }
        let wanted = program.activity();
        if activity != wanted {
            activity.clone_from(&wanted);
            post(socket, &FromApp::Activity(wanted))?;
        }
        if needs != program.needs() {
            needs = program.needs();
            post(socket, &FromApp::Needs(needs))?;
        }
        for request in system.requests.drain(..) {
            post(socket, &request)?;
        }
        if (visible || stale) && !waiting {
            stale = false;
            if std::mem::take(&mut full) {
                canvas.clear(theme::BACKGROUND);
                program.draw(&mut canvas, true);
            } else {
                program.draw(&mut canvas, false);
            }
            waiting = send_image(&mut canvas, &image, socket, width)?;
        }
    }
}

/// Transmet un message qui ne change que l'appli.
fn pass_on(message: ToApp, program: &mut impl Program, system: &mut System) {
    let answer = |allowed| {
        if allowed {
            Access::Allowed
        } else {
            Access::Refused
        }
    };
    let event = match message {
        ToApp::Back => Event::Back,
        ToApp::Action => Event::Action,
        ToApp::Packages(outcome) => Event::Packages(outcome),
        ToApp::About(about) => Event::About(about),
        ToApp::Snoozed(at) => Event::Snoozed(at),
        ToApp::Play(play) => Event::Play(play),
        ToApp::Volume(volume) => Event::Volume(volume),
        ToApp::Network(allowed) => {
            system.access = answer(allowed);
            if allowed {
                return;
            }
            Event::Refused
        }
        ToApp::Files(allowed) => {
            system.files = answer(allowed);
            if allowed {
                return;
            }
            Event::FilesRefused
        }
        ToApp::Microphone(allowed) => {
            system.microphone = Some(answer(allowed));
            if allowed {
                return;
            }
            Event::MicrophoneRefused
        }
        ToApp::Deaf => Event::Deaf,
        // Ceux-là changent aussi la boucle, qui les a déjà traités.
        ToApp::Look(_)
        | ToApp::Show
        | ToApp::Hide
        | ToApp::Shown
        | ToApp::Close
        | ToApp::Touch(_) => return,
    };
    program.event(event, system);
}

/// Écrit les lignes changées. Renvoie `false` s'il n'y en avait pas.
fn send_image(
    canvas: &mut Canvas,
    image: &File,
    socket: BorrowedFd<'_>,
    width: usize,
) -> io::Result<bool> {
    let (rows, pixels) = canvas.take_pixels();
    if rows.is_empty() {
        return Ok(false);
    }
    let number = |n: usize| u32::try_from(n).map_err(io::Error::other);
    let offset = u64::try_from(rows.start * width * 3).map_err(io::Error::other)?;
    image.write_all_at(pixels.as_flattened(), offset)?;
    post(
        socket,
        &FromApp::Frame(number(rows.start)?..number(rows.end)?),
    )?;
    Ok(true)
}

/// Attend un message, ou le moment prévu.
fn wait(socket: BorrowedFd<'_>, deadline: Option<Instant>) -> io::Result<()> {
    let timeout = deadline.map_or(PollTimeout::NONE, |deadline| {
        // Arrondi au-dessus, sinon la dernière milliseconde tournerait à vide.
        let left = deadline.saturating_duration_since(Instant::now()) + Duration::from_millis(1);
        PollTimeout::try_from(left).unwrap_or(PollTimeout::MAX)
    });
    match poll(&mut [PollFd::new(socket, PollFlags::POLLIN)], timeout) {
        Ok(_) | Err(Errno::EINTR) => Ok(()),
        Err(e) => Err(e.into()),
    }
}
