//! Réveille la puce mobile du téléphone et lui parle.
//!
//! Sous Android, trois programmes du fabricant s'en chargent. Ici, un seul les remplace : il
//! démarre la puce, lui sert ses fichiers et répond à ses questions. Il ne modifie jamais les
//! partitions d'usine, et n'allume l'antenne que lorsque la carte SIM est prête.

mod at;
mod drives;
mod failure;
mod files;
mod link;
mod monitor;
mod operators;
mod pdu;
mod phonebook;
mod properties;
mod report;
mod service;
mod session;
mod store;
mod talk;
mod wire;

use std::{
    env,
    io::{self, Write},
    process::ExitCode,
    thread,
    time::{Duration, Instant},
};

use commun::modem::{Order, Phase, State};
use nix::unistd::Uid;

const USAGE: &str = "modem : réveille la puce mobile et montre son état
modem --non : endort la puce";
/// Un peu plus que le plus long des réveils.
const PATIENCE: Duration = Duration::from_secs(200);

fn main() -> ExitCode {
    if !Uid::effective().is_root() {
        return fail("il faut être root");
    }
    let arguments: Vec<String> = env::args().skip(1).collect();
    let arguments: Vec<&str> = arguments.iter().map(String::as_str).collect();
    let result = match arguments.as_slice() {
        ["--service"] => service::run(),
        // Sa sortie est lue par le service, et il a déjà tout raconté.
        ["--reveil"] => {
            return match wake() {
                Ok(()) => ExitCode::SUCCESS,
                Err(_) => ExitCode::FAILURE,
            };
        }
        [] => look(),
        ["--non"] => Order::TurnOff.send(),
        _ => return fail(&format!("commandes possibles :\n{USAGE}")),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => fail(&e.to_string()),
    }
}

/// Le réveil lancé par le service. Son échec est laissé dans l'état publié.
fn wake() -> io::Result<()> {
    session::run().inspect_err(|e| {
        // Nos propres messages se lisent ; ceux du noyau restent dans le récit.
        let problem = if e.raw_os_error().is_none() && e.kind() == io::ErrorKind::Other {
            e.to_string()
        } else {
            "Le réveil a échoué. Le compte rendu dit pourquoi.".to_owned()
        };
        let state = State {
            problem: Some(problem),
            ..State::default()
        };
        let _ = state.publish();
    })
}

/// Réveille la puce et attend qu'elle ait parlé de la carte.
fn look() -> io::Result<()> {
    Order::TurnOn.send()?;
    let end = Instant::now() + PATIENCE;
    loop {
        thread::sleep(Duration::from_millis(500));
        // Juste après un démarrage, le service n'a encore rien publié.
        let Some(state) = State::read() else {
            if Instant::now() > end {
                return Err(io::ErrorKind::TimedOut.into());
            }
            continue;
        };
        let waiting = state.phase == Phase::Starting
            || state.phase == Phase::On && state.card == commun::modem::Card::Unknown;
        if !waiting || Instant::now() > end {
            print(state.to_text().trim_end());
            return Ok(());
        }
    }
}

fn fail(message: &str) -> ExitCode {
    print(&format!("modem : {message}"));
    ExitCode::FAILURE
}

/// Écrit une ligne. `println!` paniquerait si la sortie était fermée.
fn print(line: &str) {
    let _ = writeln!(io::stdout(), "{line}");
}
