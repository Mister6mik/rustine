//! Le service du réseau mobile : reçoit les ordres, et lance ou arrête un réveil de la puce.

use std::{
    fs::{self, Permissions},
    io,
    os::{
        fd::AsFd,
        unix::{fs::PermissionsExt, net::UnixDatagram},
    },
    path::{Path, PathBuf},
    process::{Child, Command, ExitStatus, Stdio},
    thread,
    time::{Duration, Instant},
};

use commun::modem::{self, Order, Phase, State};
use nix::{
    errno::Errno,
    poll::{PollFd, PollFlags, PollTimeout, poll},
};

use crate::{
    drives::private_folder,
    report::{self, say},
    session::COPIES,
};

/// Un réveil qui dure plus longtemps est bloqué.
const PATIENCE: Duration = Duration::from_secs(180);
/// Le temps de ranger ses réglages.
const GOODBYE: Duration = Duration::from_secs(12);
/// Le téléphone qui tient si longtemps ne redémarrera pas à cause de la puce.
const TRIAL: Duration = Duration::from_secs(60);

/// Un réveil en cours.
#[derive(Debug)]
struct Session {
    child: Child,
    started: Instant,
    trial: bool,
}

/// Une marque posée pendant un réveil : la retrouver au démarrage dit qu'il a mal fini.
fn mark() -> PathBuf {
    Path::new(COPIES).join("essai")
}

/// Fait le travail du service, sans fin.
pub fn run() -> io::Result<()> {
    fs::create_dir_all(modem::FOLDER)?;
    fs::set_permissions(modem::FOLDER, Permissions::from_mode(0o700))?;
    let path = modem::orders_path();
    let _ = fs::remove_file(&path);
    let orders = UnixDatagram::bind(path)?;
    orders.set_nonblocking(true)?;
    let mut state = State::default();
    if wait_data() && mark().exists() {
        say("le dernier réveil a été interrompu");
        state.problem = Some("Le téléphone a redémarré pendant le réveil.".to_owned());
        let _ = fs::remove_file(mark());
    }
    state.publish()?;
    let mut session: Option<Session> = None;
    loop {
        wait(&orders, session.is_some())?;
        let mut text = [0; 64];
        while let Ok(length) = orders.recv(&mut text) {
            let order = str::from_utf8(text.get(..length).unwrap_or_default()).ok();
            match (order.and_then(Order::parse), session.take()) {
                (Some(Order::TurnOn), None) => session = start(),
                (Some(Order::TurnOff), Some(running)) => finish(running),
                (_, running) => session = running,
            }
        }
        session = session.and_then(follow);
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

fn wait(orders: &UnixDatagram, busy: bool) -> io::Result<()> {
    let time = if busy {
        PollTimeout::from(500_u16)
    } else {
        PollTimeout::NONE
    };
    let mut watched = [PollFd::new(orders.as_fd(), PollFlags::POLLIN)];
    match poll(&mut watched, time) {
        Ok(_) | Err(Errno::EINTR) => Ok(()),
        Err(e) => Err(e.into()),
    }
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
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
        });
    match child {
        Ok(child) => Some(Session {
            child,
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
