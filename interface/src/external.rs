//! Une appli `.rustine` : un programme à part, sans droits particuliers.
//!
//! Elle dessine dans un fichier en mémoire et reçoit les touchers par une prise. Si elle
//! plante ou se bloque, l'interface continue.

use std::{
    fs::{File, OpenOptions},
    io,
    ops::Range,
    os::{
        fd::{AsFd, AsRawFd, BorrowedFd, OwnedFd},
        unix::{fs::FileExt, process::CommandExt},
    },
    process::{Child, Command, ExitStatus, Stdio},
    time::{Duration, Instant},
};

use appli::{
    canvas::{Canvas, WIDTH},
    icons::Icon,
    protocol::{
        About, Access, Activity, FILES, FromApp, Header, INTERNET, MICROPHONE, Media, Needs,
        Outcome, SIZE, SOUND, ToApp, VOICE, post, receive,
    },
    theme::{self, Look, Rgb},
    widgets::Touch,
};
use nix::{
    fcntl::{FcntlArg, OFlag, fcntl},
    sys::{
        memfd::{MFdFlags, memfd_create},
        signal::{Signal, killpg},
        socket::{AddressFamily, SockFlag, SockType, socketpair},
    },
    unistd::Pid,
};

use crate::{
    access::{Right, Rights},
    app::{App, Order, Request, TOP},
    log::log,
    packages::{Package, data_folder},
    phone::Phone,
    process::{confine, hand_over},
};

/// Au-delà, une appli qui ne répond pas à la flèche ou à la fermeture est arrêtée.
const PATIENCE: Duration = Duration::from_secs(3);
/// Messages lus d'affilée : une appli bavarde ne doit pas bloquer l'interface.
const BATCH: usize = 64;

/// Le programme lancé, et nos deux liens avec lui.
struct Link {
    child: Child,
    socket: OwnedFd,
    /// Son image, qu'il écrit et que nous lisons.
    screen: File,
    /// Ce qu'il joue. La lecture n'attend jamais.
    sound: File,
    /// Où écrire ce qu'entend le micro, avec l'accord de l'utilisateur. L'écriture n'attend
    /// jamais.
    voice: Option<File>,
}

/// Une appli installée.
pub struct External {
    package: Package,
    link: Option<Link>,
    header: Header,
    activity: Option<Activity>,
    needs: Needs,
    /// Ce qu'elle a enregistré, en une phrase.
    kept: String,
    visible: bool,
    /// L'utilisateur la ferme : sa fin est attendue.
    closing: bool,
    requests: Vec<Request>,
    /// Une réponse est attendue avant ce moment.
    answer_before: Option<Instant>,
    look: Look,
    rights: Rights,
    media: Media,
    /// Elle veut écouter le micro.
    listens: bool,
    /// Dernier volume qu'elle connaît.
    volume: Option<u8>,
    /// Copie de la dernière image, et taille d'une ligne.
    image: Vec<Rgb>,
    width: usize,
    /// Lignes de la copie à montrer.
    changed: Range<usize>,
}

impl External {
    /// Appli pas encore lancée, pour un écran de cette taille en pixels.
    pub fn new(package: Package, (width, height): (usize, usize), look: Look) -> Self {
        // `TOP` est petit, et la largeur est celle d'un écran.
        #[allow(
            clippy::cast_possible_truncation,
            clippy::cast_precision_loss,
            clippy::cast_sign_loss
        )]
        let top = (TOP * width as f32 / WIDTH).round() as usize;
        Self {
            header: Header::new(&package.name),
            package,
            link: None,
            activity: None,
            needs: Needs::default(),
            kept: String::new(),
            visible: false,
            closing: false,
            requests: Vec::new(),
            answer_before: None,
            look,
            rights: Rights::default(),
            media: Media::Off,
            listens: false,
            volume: None,
            image: vec![theme::BACKGROUND.rgb(look.day); width * height.saturating_sub(top)],
            width,
            changed: 0..0,
        }
    }

    fn start(&mut self) -> io::Result<Link> {
        let (ours, theirs) = socketpair(
            AddressFamily::Unix,
            SockType::SeqPacket,
            None,
            SockFlag::SOCK_CLOEXEC,
        )?;
        let screen = File::from(memfd_create(c"ecran", MFdFlags::MFD_CLOEXEC)?);
        screen.set_len(u64::try_from(self.image.len() * 3).map_err(io::Error::other)?)?;
        let (folder, user) = data_folder(&self.package.id)?;
        // Un message de plantage part dans le journal du noyau.
        let errors = OpenOptions::new().write(true).open("/dev/kmsg")?;
        let height = self.image.len() / self.width.max(1);
        let (sound, played) = io::pipe()?;
        fcntl(&sound, FcntlArg::F_SETFL(OFlag::O_NONBLOCK))?;

        let mut command = Command::new(&self.package.program);
        command
            .env_clear()
            .env("HOME", &folder)
            .env(SIZE, format!("{}x{height}", self.width))
            .env(SOUND, played.as_raw_fd().to_string())
            .current_dir(&folder)
            .process_group(0)
            .stdin(Stdio::from(theirs))
            .stdout(Stdio::from(screen.try_clone()?))
            .stderr(errors);
        for (name, access) in [(INTERNET, self.rights.internet), (FILES, self.rights.files)] {
            match access {
                Access::Unknown => {}
                Access::Refused => drop(command.env(name, "non")),
                Access::Allowed => drop(command.env(name, "oui")),
            }
        }
        let microphone = match self.rights.microphone {
            Access::Unknown => "demander",
            Access::Refused => "non",
            Access::Allowed => "oui",
        };
        command.env(MICROPHONE, microphone);
        confine(&mut command, user, self.rights);
        let voice = if self.rights.given().microphone {
            let (heard, voice) = io::pipe()?;
            fcntl(&voice, FcntlArg::F_SETFL(OFlag::O_NONBLOCK))?;
            command.env(VOICE, heard.as_raw_fd().to_string());
            hand_over(&mut command, heard.into());
            Some(File::from(OwnedFd::from(voice)))
        } else {
            None
        };
        hand_over(&mut command, played.into());
        let child = command.spawn()?;
        // Notre bout d'écriture part avec `command` : sinon la fin de l'appli passerait inaperçue.
        drop(command);
        Ok(Link {
            child,
            socket: ours,
            screen,
            sound: OwnedFd::from(sound).into(),
            voice,
        })
    }

    fn launch(&mut self) {
        match self.start() {
            Ok(link) => {
                self.link = Some(link);
                self.post(ToApp::Look(self.look));
            }
            Err(e) => {
                log(&format!("{} : {e}", self.package.id));
                self.requests.push(Request::Crashed(false));
            }
        }
    }

    fn post(&mut self, message: ToApp) {
        // Un toucher perdu parce que l'appli est débordée n'est pas grave. Si elle est
        // morte, `read` le verra.
        if let Some(link) = &self.link {
            let _ = post(link.socket.as_fd(), &message);
        }
    }

    /// Oublie le programme, parce qu'il s'est arrêté ou qu'on l'arrête.
    fn stop(&mut self, reason: &str) {
        let Some(mut link) = self.link.take() else {
            return;
        };
        // L'appli est chef de son groupe : les programmes qu'elle a lancés partent avec elle.
        // Son numéro lui reste réservé tant que `wait` n'a pas été appelé.
        if let Ok(pid) = i32::try_from(link.child.id()) {
            let _ = killpg(Pid::from_raw(pid), Signal::SIGKILL);
        }
        let status = link.child.wait();
        let ended = status.as_ref().is_ok_and(ExitStatus::success);
        let status = status.map_or_else(|e| e.to_string(), |status| status.to_string());
        let reason = if self.closing { "fermee" } else { reason };
        log(&format!("{} {reason} ({status})", self.package.id));
        let busy = self.activity.take().is_some();
        self.needs = Needs::default();
        self.media = Media::Off;
        self.listens = false;
        self.volume = None;
        self.answer_before = None;
        self.header = Header::new(&self.package.name);
        if std::mem::take(&mut self.closing) || ended {
            self.requests.push(Request::Home);
        } else {
            self.requests.push(Request::Crashed(busy));
        }
    }

    /// Copie les lignes annoncées par l'appli.
    fn receive_image(&mut self, rows: &Range<u32>) -> io::Result<()> {
        let Some(link) = &self.link else {
            return Ok(());
        };
        let row = |n: u32| usize::try_from(n).map_err(io::Error::other);
        let rows = row(rows.start)?..row(rows.end)?;
        let pixels = rows.start.saturating_mul(self.width)..rows.end.saturating_mul(self.width);
        let target = self.image.get_mut(pixels.clone());
        let target = target.ok_or_else(|| io::Error::other("image hors de l'écran"))?;
        let offset = u64::try_from(pixels.start * 3).map_err(io::Error::other)?;
        link.screen
            .read_exact_at(target.as_flattened_mut(), offset)?;
        post(link.socket.as_fd(), &ToApp::Shown)?;
        self.changed = if self.changed.is_empty() {
            rows
        } else {
            self.changed.start.min(rows.start)..self.changed.end.max(rows.end)
        };
        Ok(())
    }

    fn handle(&mut self, message: FromApp) -> io::Result<()> {
        self.answer_before = None;
        match message {
            FromApp::Header(header) => self.header = header,
            FromApp::Frame(rows) => self.receive_image(&rows)?,
            FromApp::Hidden => {}
            FromApp::Activity(activity) => self.activity = activity,
            FromApp::Needs(needs) => self.needs = needs,
            FromApp::Kept(sentence) => self.kept = sentence,
            FromApp::Ring => self.requests.push(Request::Ring),
            FromApp::Vibrate(time) => self.requests.push(Request::Vibrate(time)),
            FromApp::Forward => self.requests.push(Request::Forward),
            FromApp::Home => self.requests.push(Request::Home),
            FromApp::AskNetwork(reason) => {
                self.requests.push(Request::Access(Right::Internet, reason));
            }
            FromApp::AskFiles(reason) => {
                self.requests.push(Request::Access(Right::Files, reason));
            }
            FromApp::AskMicrophone(reason) => {
                self.requests
                    .push(Request::Access(Right::Microphone, reason));
            }
            FromApp::Listen(on) => self.listens = on,
            FromApp::Rewire => self.requests.push(Request::Rewire),
            FromApp::Ask(wanted) => self.requests.push(Request::Store(Order::Ask(wanted))),
            FromApp::Install(from) => self.requests.push(Request::Store(Order::Install(from))),
            FromApp::Remove(id) => self.requests.push(Request::Store(Order::Remove(id))),
            FromApp::Open(id) => self.requests.push(Request::Store(Order::Open(id))),
            FromApp::About(id) => self.requests.push(Request::Store(Order::About(id))),
            FromApp::Alarms(alarms) => self.requests.push(Request::Alarms(alarms)),
            FromApp::Unsnooze => self.requests.push(Request::Unsnooze),
            FromApp::Media(media) => self.media = media,
            FromApp::Volume(volume, kept) => self.requests.push(Request::Volume(volume, kept)),
            FromApp::Wifi => self.requests.push(Request::Store(Order::Wifi)),
        }
        Ok(())
    }
}

impl App for External {
    fn name(&self) -> &str {
        &self.package.name
    }

    fn icon(&self) -> Icon {
        self.package.icon.clone()
    }

    fn package(&self) -> Option<&Package> {
        Some(&self.package)
    }

    fn header(&self) -> Header {
        self.header.clone()
    }

    fn activity(&self) -> Option<Activity> {
        self.activity.clone()
    }

    fn needs(&self) -> Needs {
        self.needs
    }

    fn kept(&self) -> String {
        self.kept.clone()
    }

    fn quit(&mut self) {
        if self.link.is_some() {
            self.closing = true;
            self.activity = None;
            self.post(ToApp::Close);
            self.answer_before = Some(Instant::now() + PATIENCE);
        }
    }

    fn relaunch(&mut self) {
        if self.link.is_none() {
            self.launch();
        }
    }

    fn set_look(&mut self, look: Look, _height: f32) {
        self.look = look;
        self.post(ToApp::Look(look));
    }

    fn set_access(&mut self, rights: Rights) {
        if self.rights == rights {
            return;
        }
        let old = std::mem::replace(&mut self.rights, rights);
        if old.given() == rights.given() {
            if old.internet != rights.internet {
                self.refuse(Right::Internet);
            }
            if old.files != rights.files {
                self.refuse(Right::Files);
            }
            if old.microphone != rights.microphone {
                self.refuse(Right::Microphone);
            }
            return;
        }
        // Les droits d'un programme se décident à son lancement.
        let needed = self.link.is_some() && (self.visible || self.activity.is_some());
        self.closing = true;
        self.stop("relancee");
        self.closing = false;
        self.requests.clear();
        if needed {
            self.launch();
            if self.visible {
                self.post(ToApp::Show);
            }
        }
    }

    fn refuse(&mut self, right: Right) {
        self.post(match right {
            Right::Internet => ToApp::Network(false),
            Right::Files => ToApp::Files(false),
            Right::Microphone => ToApp::Microphone(false),
        });
    }

    fn packages_changed(&mut self, outcome: Outcome) {
        self.post(ToApp::Packages(outcome));
    }

    fn describe(&mut self, about: About) {
        self.post(ToApp::About(about));
    }

    fn snoozed(&mut self, at: Option<i64>) {
        self.post(ToApp::Snoozed(at));
    }

    fn media(&self) -> Media {
        self.media
    }

    fn sound(&self) -> Option<File> {
        let link = self.link.as_ref()?;
        link.sound
            .try_clone()
            .inspect_err(|e| log(&format!("{} : son : {e}", self.package.id)))
            .ok()
    }

    fn listens(&self) -> bool {
        self.listens && self.link.as_ref().is_some_and(|link| link.voice.is_some())
    }

    fn voice(&self) -> Option<File> {
        let voice = self.link.as_ref()?.voice.as_ref()?;
        voice
            .try_clone()
            .inspect_err(|e| log(&format!("{} : micro : {e}", self.package.id)))
            .ok()
    }

    fn deafen(&mut self) {
        self.listens = false;
        self.post(ToApp::Deaf);
    }

    fn set_playing(&mut self, play: bool) {
        self.post(ToApp::Play(play));
        // Elle le confirmera, mais une autre attend peut-être sa place.
        if !play && self.media == Media::Playing {
            self.media = Media::Paused;
        }
    }

    fn set_volume(&mut self, volume: u8) {
        if self.link.is_some() && self.volume != Some(volume) {
            self.volume = Some(volume);
            self.post(ToApp::Volume(volume));
        }
    }

    fn open(&mut self) {
        self.visible = true;
        if self.closing {
            // Elle n'a pas fini de se fermer, et on la veut de nouveau.
            self.stop("fermee");
            self.requests.clear();
        }
        if self.link.is_none() {
            self.image.fill(theme::BACKGROUND.rgb(self.look.day));
            self.launch();
        }
        self.post(ToApp::Show);
    }

    fn close(&mut self) {
        self.visible = false;
        self.sleep();
    }

    fn sleep(&mut self) {
        if self.link.is_some() {
            self.post(ToApp::Hide);
            self.answer_before = Some(Instant::now() + PATIENCE);
        }
    }

    fn wake(&mut self) {
        self.post(ToApp::Show);
    }

    fn back(&mut self) -> bool {
        let inside = self.header.back && self.link.is_some();
        if inside {
            self.post(ToApp::Back);
            self.answer_before = Some(Instant::now() + PATIENCE);
        }
        inside
    }

    fn action(&mut self) {
        self.post(ToApp::Action);
    }

    fn touch(&mut self, mut touch: Touch, _phone: &mut Phone) {
        // L'appli compte ses positions depuis le bas de l'en-tête.
        touch.at.y -= TOP;
        self.post(ToApp::Touch(touch));
    }

    fn draw(&mut self, canvas: &mut Canvas, _phone: &Phone, full: bool) {
        let changed = std::mem::take(&mut self.changed);
        let rows = if full {
            0..self.image.len() / self.width.max(1)
        } else {
            changed
        };
        canvas.paste(TOP, &self.image, rows);
    }

    fn deadline(&self) -> Option<Instant> {
        self.answer_before
    }

    fn tick(&mut self) {
        if self
            .answer_before
            .is_some_and(|when| when <= Instant::now())
        {
            self.stop("ne repond plus");
        }
    }

    fn descriptor(&self) -> Option<BorrowedFd<'_>> {
        self.link.as_ref().map(|link| link.socket.as_fd())
    }

    fn read(&mut self) {
        for _ in 0..BATCH {
            let Some(link) = &self.link else { return };
            let message = receive(link.socket.as_fd());
            let handled = match message {
                Ok(Some(message)) => self.handle(message),
                Ok(None) => return,
                Err(e) => Err(e),
            };
            if let Err(e) = handled {
                self.stop(&format!("terminee : {e}"));
            }
        }
    }

    fn take_requests(&mut self) -> Vec<Request> {
        std::mem::take(&mut self.requests)
    }
}

impl Drop for External {
    fn drop(&mut self) {
        self.stop("fermee");
    }
}
