//! Interface de Rustine : écran d'accueil et applis intégrées.
//!
//! - Volume + et − règlent le volume.
//! - Power éteint et rallume l'écran. Un appui long propose d'éteindre le téléphone.
//!
//! L'init lance ce programme et le relance s'il s'arrête.

mod access;
mod alarms;
mod alerts;
mod app;
mod arrange;
mod banner;
mod bars;
mod code;
mod code_panel;
mod desk;
mod display;
mod drawing;
mod external;
mod family;
mod files;
mod gesture;
mod grid;
mod home;
mod input;
mod keypad;
mod launcher;
mod lock;
mod log;
mod mail;
mod mobile;
mod motion;
mod packages;
mod page;
mod phone;
mod poster;
mod preferences;
mod process;
mod ringing;
mod search;
mod settings;
mod shade;
mod sim_panel;
mod store;
mod switcher;
mod terminal;
mod ui;
mod updates;
mod version_page;
mod watch;
mod welcome;
mod wifi;

use std::{
    env, fs,
    process::ExitCode,
    thread,
    time::{Duration, Instant},
};

use app::App;
use drawing::Drawing;
use input::Inputs;
use launcher::Launcher;
use log::log;
use nix::{
    errno::Errno,
    poll::{PollFd, PollFlags, PollTimeout, poll},
    unistd::getppid,
};
use phone::Phone;
use settings::Settings;
use terminal::Terminal;
use ui::Ui;

/// Premier port qu'une appli peut ouvrir : Dépôt écoute sur 80, pour une adresse plus courte.
const PORTS: (&str, &str) = ("/proc/sys/net/ipv4/ip_unprivileged_port_start", "80");
/// Attente maximale entre deux relevés de l'état du téléphone.
const IDLE: Duration = Duration::from_secs(1);
/// Une version qui tient aussi longtemps avec un écran a fait ses preuves.
const PROOF: Duration = Duration::from_secs(20);

fn main() -> ExitCode {
    // « Éteindre » envoie un signal au PID 1 : sur un ordinateur, ce serait fâcheux.
    if getppid().as_raw() != 1 {
        eprintln!("interface: ce programme doit être lancé par l'init de Rustine");
        return ExitCode::FAILURE;
    }
    if let Err(e) = fs::write(PORTS.0, PORTS.1) {
        log(&format!("ports : {e}"));
    }
    match Ui::new(apps(), Phone::new()) {
        Ok(mut ui) => {
            ui.add_system_apps();
            run(ui)
        }
        Err(e) => {
            log(&format!("police illisible : {e}"));
            ExitCode::FAILURE
        }
    }
}

/// Les applis intégrées.
fn apps() -> Vec<Box<dyn App>> {
    vec![
        Box::new(Drawing::default()),
        Box::new(Terminal::shell()),
        Box::new(Settings::default()),
        Box::new(Terminal::journal()),
        Box::new(Launcher::default()),
    ]
}

fn run(mut ui: Ui) -> ! {
    let mut inputs = Inputs::default();
    // L'init ne le demande qu'au démarrage, pas après un plantage.
    if env::args().any(|argument| argument == "--logo") {
        ui.splash();
    }
    let started = Instant::now();
    loop {
        if started.elapsed() > PROOF {
            ui.confirm_version();
        }
        inputs.rescan();
        let timeout = ui.timeout(IDLE);
        wait(&inputs, ui.apps(), timeout);
        for event in inputs.read() {
            ui.handle(event);
        }
        ui.read_apps();
        ui.tick();
        ui.draw();
    }
}

/// Attend un toucher, la sortie d'un programme ou la fin du délai.
fn wait(inputs: &Inputs, apps: &[Box<dyn App>], timeout: Duration) {
    let programs = apps.iter().filter_map(|app| app.descriptor());
    let mut watched: Vec<_> = inputs
        .descriptors()
        .chain(programs)
        .map(|fd| PollFd::new(fd, PollFlags::POLLIN))
        .collect();
    // Arrondi au-dessus, sinon la dernière milliseconde tournerait à vide.
    let timeout = PollTimeout::try_from(timeout + Duration::from_millis(1))
        .unwrap_or(PollTimeout::from(1000_u16));
    match poll(&mut watched, timeout) {
        Ok(_) | Err(Errno::EINTR) => {}
        Err(e) => {
            log(&format!("attente : {e}"));
            thread::sleep(IDLE);
        }
    }
}
