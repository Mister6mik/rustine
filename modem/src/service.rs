//! Le service du réseau mobile : reçoit les ordres, et lance ou arrête un réveil de la puce.

use std::{
    fs::{self, Permissions},
    io::{self, Write},
    os::{
        fd::AsFd,
        unix::{fs::PermissionsExt, net::UnixDatagram},
    },
    path::{Path, PathBuf},
    process::{self, Child, ChildStdout, Command, ExitStatus, Stdio},
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use commun::{
    messages,
    modem::{self, Order, Phase, State},
};
use nix::{
    errno::Errno,
    poll::{PollFd, PollFlags, PollTimeout, poll},
    sys::signal::{SigSet, Signal},
};

use crate::{
    drives::private_folder,
    link::{Demand, Event, Lines, News},
    report::{self, say},
    session::COPIES,
    store::{Store, replace, shared_folder},
};

/// Un réveil qui dure plus longtemps est bloqué.
const PATIENCE: Duration = Duration::from_secs(180);
/// Le temps de ranger ses réglages.
const GOODBYE: Duration = Duration::from_secs(12);
/// Le téléphone qui tient si longtemps ne redémarrera pas à cause de la puce.
const TRIAL: Duration = Duration::from_secs(60);

/// Entre deux essais quand rien ne peut s'écrire.
const FULL: Duration = Duration::from_secs(30);

/// Un réveil en cours.
#[derive(Debug)]
struct Session {
    child: Child,
    news: Lines<ChildStdout>,
    started: Instant,
    trial: bool,
}

/// Une marque posée pendant un réveil : la retrouver au démarrage dit qu'il a mal fini.
fn mark() -> PathBuf {
    Path::new(COPIES).join("essai")
}

/// Une autre, tant que le réseau mobile est allumé : il se rallume avec le téléphone.
fn wanted() -> PathBuf {
    Path::new(COPIES).join("allume")
}

/// Ce que tient le service.
#[derive(Debug, Default)]
struct Service {
    session: Option<Session>,
    /// Absent tant que la mémoire du téléphone n'est pas prête.
    store: Option<Store>,
    /// Après un échec d'écriture, pas d'envoi avant cet instant.
    later: Option<Instant>,
    /// L'état déjà recopié pour l'appli Messages.
    shown: String,
}

/// Ce que l'init envoie à tous quand le téléphone s'éteint.
///
/// # Errors
///
/// Si le noyau refuse de les retenir.
pub fn hold_goodbyes() -> io::Result<SigSet> {
    let signals: SigSet = [Signal::SIGTERM, Signal::SIGHUP].into_iter().collect();
    signals.thread_block()?;
    Ok(signals)
}

/// Un téléphone qu'on éteint n'est pas un téléphone qui plante : la marque n'a plus lieu d'être.
/// Le service finit alors, et le programme qui parle à la puce a le temps de l'endormir.
fn mind_goodbyes() -> io::Result<()> {
    let signals = hold_goodbyes()?;
    thread::spawn(move || {
        while signals.wait() == Err(Errno::EINTR) {}
        let _ = fs::remove_file(mark());
        process::exit(0);
    });
    Ok(())
}

/// Fait le travail du service, sans fin.
pub fn run() -> io::Result<()> {
    // Avant tout autre fil : ils héritent de ce qu'on retient.
    mind_goodbyes()?;
    fs::create_dir_all(modem::FOLDER)?;
    fs::set_permissions(modem::FOLDER, Permissions::from_mode(0o700))?;
    shared_folder(Path::new(messages::LIVE))?;
    let orders = socket(&modem::orders_path())?;
    let app = socket(&messages::orders_path())?;
    // L'appli Messages écrit dans cette prise, et elle seule.
    fs::set_permissions(messages::orders_path(), Permissions::from_mode(0o660))?;
    let mut state = State::default();
    let mut service = Service::default();
    let mut again = false;
    if wait_data() {
        service.store = store()
            .inspect_err(|e| say(&format!("messages : {e}")))
            .ok();
        if mark().exists() {
            say("le dernier réveil a été interrompu");
            state.problem = Some("Le téléphone a redémarré pendant le réveil.".to_owned());
            // Sans cela, un réveil qui plante le ferait redémarrer sans fin.
            let _ = fs::remove_file(mark());
            let _ = fs::remove_file(wanted());
        }
        again = wanted().exists();
    }
    state.publish()?;
    if again {
        service.session = start();
    }
    loop {
        service.show();
        service.wait(&orders, &app)?;
        for text in heard(&orders) {
            if let Some(order) = Order::parse(&text) {
                service.obey(&order);
            }
        }
        for text in heard(&app) {
            if let Some(order) = messages::Order::parse(&text) {
                service.ask(order);
            }
        }
        service.listen();
        service.session = service.session.take().and_then(follow);
        if service.session.is_none() {
            service.keep(Store::give_up);
        }
        service.send_next();
    }
}

fn store() -> io::Result<Store> {
    shared_folder(Path::new(messages::FOLDER))?;
    Store::open(messages::path())
}

fn socket(path: &Path) -> io::Result<UnixDatagram> {
    let _ = fs::remove_file(path);
    let socket = UnixDatagram::bind(path)?;
    socket.set_nonblocking(true)?;
    Ok(socket)
}

/// Ce qui est arrivé dans une prise.
fn heard(socket: &UnixDatagram) -> Vec<String> {
    let mut texts = Vec::new();
    let mut text = vec![0; 8 << 10];
    while texts.len() < 50
        && let Ok(length) = socket.recv(&mut text)
    {
        let text = text.get(..length).unwrap_or_default();
        texts.push(String::from_utf8_lossy(text).into_owned());
    }
    texts
}

fn now() -> i64 {
    let now = SystemTime::now().duration_since(UNIX_EPOCH);
    now.ok()
        .and_then(|t| t.as_secs().try_into().ok())
        .unwrap_or(0)
}

impl Service {
    fn obey(&mut self, order: &Order) {
        match (order, self.session.as_mut()) {
            (Order::TurnOn, None) => {
                self.session = start();
                if self.session.is_some() {
                    let _ = fs::write(wanted(), "");
                }
            }
            (Order::TurnOff, _) => {
                let _ = fs::remove_file(wanted());
                if let Some(session) = self.session.take() {
                    finish(session);
                }
            }
            (Order::Pin(_) | Order::Puk(..), Some(session)) => {
                session.tell(&Demand::Code(order.clone()));
            }
            _ => {}
        }
    }

    /// Fait ce que demande l'appli Messages.
    fn ask(&mut self, order: messages::Order) {
        match (order, self.session.as_mut()) {
            (messages::Order::Copy(id), Some(session)) => session.tell(&Demand::Copy(id)),
            (messages::Order::Copy(id), None) => copied(id, None),
            (order, _) => drop(self.keep(|store| store.obey(order, now()))),
        }
    }

    /// Change les messages gardés, et dit vrai si c'est écrit.
    fn keep(&mut self, change: impl FnOnce(&mut Store) -> io::Result<()>) -> bool {
        let Some(store) = &mut self.store else {
            return false;
        };
        let result = change(store);
        if let Err(e) = &result {
            say(&format!("messages : {e}"));
        }
        result.is_ok()
    }

    /// Écoute ce que raconte le programme qui parle à la puce.
    fn listen(&mut self) {
        loop {
            let Some(session) = &mut self.session else {
                return;
            };
            let Ok(Event::Line(line)) = session.news.next(Duration::ZERO, None) else {
                return;
            };
            match News::parse(&line) {
                Some(News::Received { at, number, text }) => {
                    let kept = self.keep(|store| store.receive(at, number, text));
                    if let Some(session) = self.session.as_mut().filter(|_| kept) {
                        session.tell(&Demand::Kept);
                    }
                }
                Some(News::Sent(id)) => {
                    self.keep(|store| store.sent(id, true));
                }
                Some(News::Failed(id)) => {
                    self.keep(|store| store.sent(id, false));
                }
                Some(News::Copied(id, contacts)) => copied(id, contacts.as_deref()),
                None => say("une nouvelle mal formée"),
            }
        }
    }

    /// Envoie le prochain message qui attend, si le téléphone a du réseau.
    fn send_next(&mut self) {
        let (Some(session), Some(store)) = (&mut self.session, &mut self.store) else {
            return;
        };
        if self.later.is_some_and(|later| Instant::now() < later) {
            return;
        }
        if State::read().is_none_or(|state| state.network.is_none()) {
            return;
        }
        match store.next(now()) {
            Ok(Some(message)) => session.tell(&Demand::Send {
                id: message.id,
                number: message.number,
                text: message.text,
            }),
            Ok(None) => {}
            Err(e) => {
                say(&format!("messages : {e}"));
                self.later = Some(Instant::now() + FULL);
            }
        }
    }

    /// Recopie l'état pour l'appli Messages, quand il change.
    fn show(&mut self) {
        let text = State::read().unwrap_or_default().to_text();
        if text != self.shown && replace(&messages::state_path(), &text).is_ok() {
            self.shown = text;
        }
    }

    fn wait(&self, orders: &UnixDatagram, app: &UnixDatagram) -> io::Result<()> {
        let time = if self.session.is_some() {
            PollTimeout::from(500_u16)
        } else {
            PollTimeout::NONE
        };
        let mut watched = vec![
            PollFd::new(orders.as_fd(), PollFlags::POLLIN),
            PollFd::new(app.as_fd(), PollFlags::POLLIN),
        ];
        let news = self.session.as_ref().map(|session| session.news.fd());
        watched.extend(news.map(|news| PollFd::new(news, PollFlags::POLLIN)));
        match poll(&mut watched, time) {
            Ok(_) | Err(Errno::EINTR) => Ok(()),
            Err(e) => Err(e.into()),
        }
    }
}

/// Donne à l'appli les contacts de la carte SIM.
fn copied(id: u32, contacts: Option<&str>) {
    let text = messages::copy_text(id, contacts);
    if let Err(e) = replace(&messages::copy_path(), &text) {
        say(&format!("contacts : {e}"));
    }
}

impl Session {
    fn tell(&mut self, demand: &Demand) {
        if let Some(pipe) = &mut self.child.stdin
            && let Err(e) = pipe.write_all(demand.to_line().as_bytes())
        {
            say(&format!("demande : {e}"));
        }
    }
}

fn has_data() -> bool {
    fs::read_to_string("/proc/mounts")
        .is_ok_and(|mounts| mounts.lines().any(|l| l.split(' ').nth(1) == Some("/data")))
}

/// `/data` est montée un peu après le lancement des programmes.
fn wait_data() -> bool {
    (0..20).any(|_| {
        has_data() || {
            thread::sleep(Duration::from_millis(500));
            false
        }
    })
}

fn stopped(problem: Option<&str>) {
    let state = State {
        problem: problem.map(str::to_owned),
        ..State::default()
    };
    if let Err(e) = state.publish() {
        say(&format!("état : {e}"));
    }
}

fn start() -> Option<Session> {
    if !has_data() {
        stopped(Some("Il faut d'abord préparer la mémoire du téléphone."));
        return None;
    }
    report::restart();
    let state = State {
        phase: Phase::Starting,
        ..State::default()
    };
    let child = state
        .publish()
        .and_then(|()| private_folder(Path::new(COPIES)))
        .and_then(|()| fs::write(mark(), ""))
        .and_then(|()| {
            // La marque doit survivre à un redémarrage brutal.
            nix::unistd::sync();
            Command::new("/proc/self/exe")
                .arg("--reveil")
                .env_clear()
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .spawn()
        })
        .and_then(|mut child| {
            let news = child.stdout.take().ok_or(io::ErrorKind::BrokenPipe)?;
            Ok((child, Lines::new(news)))
        });
    match child {
        Ok((child, news)) => Some(Session {
            child,
            news,
            started: Instant::now(),
            trial: true,
        }),
        Err(e) => {
            say(&format!("lancement : {e}"));
            let _ = fs::remove_file(mark());
            stopped(Some("Le réveil n'a pas pu commencer."));
            None
        }
    }
}

/// Regarde où en est le réveil. `None` s'il est fini.
fn follow(mut session: Session) -> Option<Session> {
    match session.child.try_wait() {
        Ok(Some(status)) => {
            over(status);
            return None;
        }
        Ok(None) => {}
        Err(e) => say(&format!("attente : {e}")),
    }
    if session.trial && session.started.elapsed() > TRIAL {
        session.trial = false;
        let _ = fs::remove_file(mark());
    }
    let starting = State::read().is_none_or(|state| state.phase == Phase::Starting);
    if starting && session.started.elapsed() > PATIENCE {
        say("le réveil est bloqué");
        finish(session);
        stopped(Some("La puce n'a pas répondu à temps."));
        return None;
    }
    Some(session)
}

/// Endort la puce. Fermer l'entrée du programme le lui demande.
fn finish(mut session: Session) {
    drop(session.child.stdin.take());
    let end = Instant::now() + GOODBYE;
    while Instant::now() < end {
        if let Ok(Some(_)) = session.child.try_wait() {
            break;
        }
        thread::sleep(Duration::from_millis(100));
    }
    // Sans effet si le programme est déjà fini.
    let _ = session.child.kill();
    let _ = session.child.wait();
    let _ = fs::remove_file(mark());
    stopped(None);
}

/// Le programme a fini tout seul : il a laissé son explication dans l'état.
fn over(status: ExitStatus) {
    let _ = fs::remove_file(mark());
    if status.success() {
        stopped(None);
        return;
    }
    let problem = State::read().and_then(|state| state.problem);
    say(&format!("réveil fini : {status}"));
    stopped(Some(
        problem
            .as_deref()
            .unwrap_or("Le réveil s'est arrêté tout seul."),
    ));
}
