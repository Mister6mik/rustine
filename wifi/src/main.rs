//! Le Wi-Fi de Rustine.
//!
//! `wifi --service` tourne en permanence, lancé par l'init. Les autres commandes lui donnent un
//! ordre et montrent son état, comme l'écran Wi-Fi des réglages.

mod chip;
mod known;
mod netlink;
mod packets;
mod partitions;
mod radio;
mod report;
mod scan;
mod service;
mod wpa;

use std::{
    env,
    io::{self, IsTerminal, Write},
    process::ExitCode,
    thread,
    time::{Duration, Instant},
};

use commun::wifi::{Name, Order, Phase, Secret, State};
use nix::{
    sys::termios::{LocalFlags, SetArg, tcgetattr, tcsetattr},
    unistd::Uid,
};

const USAGE: &str = "\
wifi                 allume le Wi-Fi et montre les réseaux
wifi NOM             se connecte ; le mot de passe est demandé si besoin
wifi --oublier NOM   oublie un réseau
wifi --non           éteint le Wi-Fi";

/// Temps laissé à une connexion ou à un allumage.
const PATIENCE: Duration = Duration::from_secs(60);

fn main() -> ExitCode {
    if !Uid::effective().is_root() {
        return fail("il faut être root");
    }
    let arguments: Vec<String> = env::args().skip(1).collect();
    let arguments: Vec<&str> = arguments.iter().map(String::as_str).collect();
    let result = match arguments.as_slice() {
        ["--service"] => service::run(),
        ["--adresse"] => Order::Address(None).send(),
        ["--adresse", address] => Order::Address(Some((*address).to_owned())).send(),
        [] => look(),
        ["--non"] => Order::TurnOff.send(),
        ["--oublier", name] => Order::Forget(named(name)).send(),
        [name] if !name.starts_with("--") => connect(&named(name)),
        _ => {
            return fail(&format!("commandes possibles :\n{USAGE}"));
        }
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => fail(&e.to_string()),
    }
}

fn named(name: &str) -> Name {
    Name(name.as_bytes().to_vec())
}

fn fail(message: &str) -> ExitCode {
    print(&format!("wifi : {message}"));
    ExitCode::FAILURE
}

/// Écrit une ligne. `println!` paniquerait si la sortie était fermée.
fn print(line: &str) {
    let _ = writeln!(io::stdout(), "{line}");
}

/// Attend un état où `done` est vrai.
fn until(done: impl Fn(&State) -> bool) -> io::Result<State> {
    let end = Instant::now() + PATIENCE;
    loop {
        // Le temps que l'ordre soit pris en compte.
        thread::sleep(Duration::from_millis(300));
        if let Some(state) = State::read().filter(&done) {
            return Ok(state);
        }
        if Instant::now() > end {
            return Err(io::Error::other("pas de réponse, voir /data/wifi.txt"));
        }
    }
}

fn turn_on() -> io::Result<State> {
    Order::TurnOn.send()?;
    let state = until(|state| match state.phase {
        // Éteint sans problème : l'ordre n'est pas encore lu.
        Phase::Off => state.problem.is_some(),
        Phase::Starting => false,
        _ => !state.searching,
    })?;
    if state.phase == Phase::Off {
        let problem = state.problem.unwrap_or_default();
        return Err(io::Error::other(format!("{problem} Voir /data/wifi.txt")));
    }
    Ok(state)
}

fn look() -> io::Result<()> {
    print("Recherche des réseaux…");
    turn_on()?;
    Order::Search.send()?;
    let state = until(|state| !state.searching && state.phase != Phase::Connecting)?;
    for network in &state.networks {
        print(&format!(
            "{:4} dBm  {:10}  {}{}",
            network.signal,
            network.security.label(),
            network.name,
            if network.known { "  (connu)" } else { "" }
        ));
    }
    print(&format!("{} réseau(x)", state.networks.len()));
    show(&state);
    Ok(())
}

fn show(state: &State) {
    if let (Some(name), Some(address)) = (&state.current, &state.address) {
        print(&format!("Connecté à {name}, adresse {address}"));
    }
}

fn connect(name: &Name) -> io::Result<()> {
    let state = turn_on()?;
    let network = state.networks.iter().find(|network| network.name == *name);
    let network = network.ok_or_else(|| io::Error::other("réseau introuvable"))?;
    let open = network.security == commun::wifi::Security::Open;
    let secret = if open || network.known {
        None
    } else {
        Some(ask_password()?)
    };
    print("Connexion…");
    Order::Connect(name.clone(), secret).send()?;
    let state = until(|state| {
        let here = state.phase == Phase::Connected && state.current.as_ref() == Some(name);
        here || state.problem.is_some()
    })?;
    if let Some(problem) = state.problem {
        return Err(io::Error::other(problem));
    }
    show(&state);
    Ok(())
}

/// Demande le mot de passe sans l'afficher.
fn ask_password() -> io::Result<Secret> {
    let input = io::stdin();
    let before = if input.is_terminal() {
        let before = tcgetattr(&input)?;
        let mut quiet = before.clone();
        quiet.local_flags.remove(LocalFlags::ECHO);
        tcsetattr(&input, SetArg::TCSAFLUSH, &quiet)?;
        Some(before)
    } else {
        None
    };
    let _ = write!(io::stdout(), "Mot de passe (invisible) : ").and_then(|()| io::stdout().flush());
    let mut password = String::new();
    let read = input.read_line(&mut password);
    if let Some(before) = before {
        tcsetattr(&input, SetArg::TCSANOW, &before)?;
        print("");
    }
    read?;
    Ok(Secret(password.trim_end_matches(['\r', '\n']).to_owned()))
}
