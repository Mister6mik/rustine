//! Un réveil de la puce, du début à la fin, dans un programme à part.
//!
//! Le service peut ainsi l'arrêter même si le noyau le retient, et la puce s'endort dès que ce
//! programme finit.

use std::{
    collections::VecDeque,
    fs::{self, File, OpenOptions},
    io::{self, Read, Write},
    os::{fd::AsFd, unix::fs::OpenOptionsExt},
    path::Path,
    sync::{Arc, Mutex, PoisonError},
    thread,
    time::{Duration, Instant},
};

use commun::modem::{Phase, State};
use nix::{
    fcntl::OFlag,
    sys::{
        prctl,
        termios::{self, SetArg},
    },
};
use puces::partitions::{device, mount_partition, mount_vendor};

use crate::{
    at::Line,
    drives::{Drive, copy_once, private_folder},
    files::{self, Files},
    link::{Event, Lines},
    monitor::{Monitor, Stage},
    properties::Properties,
    report::{save_kernel_messages, say},
    service::hold_goodbyes,
    talk::Talk,
    wire::{Assembler, FRAME, Request},
};

/// Copies des réglages d'usine, et ce que la puce y a changé.
pub const COPIES: &str = "/data/modem";
/// Le noyau abandonne après trente secondes sans nouvelles de la puce.
const START: Duration = Duration::from_secs(75);

/// Des lecteurs, et leur dossier dans la partition.
type Letters = &'static [(char, &'static str)];

/// Partitions d'usine : leurs noms possibles, puis les lecteurs pris dedans.
const FACTORY: [(&[&str], Letters); 4] = [
    (&["nvdata"], &[('Z', "md"), ('V', "md_cmn")]),
    (&["protect1", "protect_f"], &[('X', "md")]),
    (&["protect2", "protect_s"], &[('Y', "md")]),
    (&["nvcfg"], &[('S', "")]),
];
/// Dossiers du fabricant, en lecture seule.
const MAKER: [(char, &str); 3] = [
    ('W', "/vendor/firmware"),
    ('T', "/vendor/etc/mdota"),
    ('R', "/vendor/etc/md"),
];
/// Dossiers vides au premier réveil, même sous Android.
const EMPTY: [char; 2] = ['U', 'Q'];

/// Les dernières demandes de la puce, à raconter si elle plante.
type Recent = Arc<Mutex<VecDeque<String>>>;

/// Réveille la puce, puis la surveille jusqu'à la fermeture de l'entrée.
pub fn run() -> io::Result<()> {
    // Le noyau n'obéit qu'à un programme de ce nom.
    prctl::set_name(c"ccci_mdinit")?;
    // Le téléphone s'éteint : le service ferme l'entrée, et la puce range ses réglages.
    hold_goodbyes()?;
    let recent = Recent::default();
    let mut state = State {
        phase: Phase::Starting,
        ..State::default()
    };
    let result = wake(&mut state, &recent);
    if let Err(e) = &result {
        say(&format!("échec : {e}"));
        let recent = recent.lock().unwrap_or_else(PoisonError::into_inner);
        for line in recent.iter() {
            say(&format!("avant cela : {line}"));
        }
        tell("/sys/kernel/ccci/boot");
        tell("/sys/kernel/md/mdee");
        save_kernel_messages();
    }
    result
}

fn wake(state: &mut State, recent: &Recent) -> io::Result<()> {
    if let Some(port) = simulated() {
        say("une puce simulée");
        return converse(port?, demands()?, state, || Ok(()));
    }
    let missing = |_| io::Error::other("Le noyau ne montre pas de puce mobile.");
    let monitor = device("ccci_monitor").map_err(missing)?;
    for file in ["boot", "version", "md1_postfix", "lk_md"] {
        tell(&format!("/sys/kernel/ccci/{file}"));
    }
    mount_vendor("/vendor")?;
    let files = Files::new(drives()?);
    let properties = Properties::load();
    serve_files(port("ccci_fs")?, files, Arc::clone(recent));
    serve_properties(port("ccci_rpc")?, properties, Arc::clone(recent));

    let mut demands = demands()?;
    let monitor = Monitor::open(&monitor)?;
    monitor.listen()?;
    say("démarrage de la puce");
    monitor.start()?;
    let end = Instant::now() + START;
    loop {
        match monitor.stage()? {
            Stage::Ready => break,
            Stage::Crashed => {
                // Le temps que le noyau recueille ce qu'elle en dit.
                thread::sleep(Duration::from_secs(3));
                return Err(io::Error::other("La puce a planté en démarrant."));
            }
            Stage::Off | Stage::Starting if Instant::now() > end => {
                return Err(io::Error::other("La puce n'a pas démarré."));
            }
            Stage::Off | Stage::Starting => {}
        }
        if asleep_asked(&mut demands, Duration::from_millis(200))? {
            return monitor.stop();
        }
    }
    say("la puce a démarré");
    // Ouvert plus tôt, ce port ferait attendre le noyau pour rien.
    let port = port("ttyC0")?;
    raw(&port);
    converse(port, demands, state, || {
        if monitor.stage()? == Stage::Ready {
            return Ok(());
        }
        thread::sleep(Duration::from_secs(3));
        Err(io::Error::other("La puce s'est arrêtée toute seule."))
    })?;
    monitor.stop()
}

/// Le port d'une puce jouée par l'ordinateur qui fait tourner l'essai. Un vrai téléphone n'en a
/// jamais : seul QEMU donne ce genre de port.
fn simulated() -> Option<io::Result<File>> {
    let name = fs::read_to_string("/sys/class/virtio-ports/vport0p1/name").ok()?;
    let open = |path: &str| OpenOptions::new().read(true).write(true).open(path);
    (name.trim() == "rustine.puce").then(|| open("/dev/vport0p1"))
}

/// Ce que demande le service.
fn demands() -> io::Result<Lines<File>> {
    let input = io::stdin().as_fd().try_clone_to_owned()?;
    Ok(Lines::new(File::from(input)))
}

/// Parle à une puce réveillée, jusqu'à ce que le service veuille l'endormir.
fn converse(
    port: File,
    demands: Lines<File>,
    state: &mut State,
    alive: impl FnMut() -> io::Result<()>,
) -> io::Result<()> {
    let news = File::from(io::stdout().as_fd().try_clone_to_owned()?);
    let mut talk = Talk::new(Line::new(port), demands, news, state);
    talk.greet()?;
    talk.state.phase = Phase::On;
    publish(talk.state);
    talk.watch(alive)?;
    talk.goodbye();
    Ok(())
}

/// Attend un peu. Vrai si le service a fermé l'entrée : il veut endormir la puce, ou il est mort.
fn asleep_asked(demands: &mut Lines<File>, wait: Duration) -> io::Result<bool> {
    Ok(demands.next(wait, None)? == Event::Closed)
}

/// Le noyau ne doit ni couper les réponses en lignes, ni les renvoyer à la puce.
fn raw(port: &File) {
    if let Ok(mut settings) = termios::tcgetattr(port) {
        termios::cfmakeraw(&mut settings);
        let _ = termios::tcsetattr(port, SetArg::TCSANOW, &settings);
    }
}

fn publish(state: &State) {
    if let Err(e) = state.publish() {
        say(&format!("état : {e}"));
    }
}

/// Recopie un petit fichier du noyau dans le récit.
fn tell(path: &str) {
    let text = fs::read(path).unwrap_or_default();
    let text = String::from_utf8_lossy(&text);
    for line in text.trim().lines().take(20) {
        let line: String = line.chars().take(200).collect();
        say(&format!("{path} : {line}"));
    }
}

fn port(name: &str) -> io::Result<File> {
    let named = |e: io::Error| io::Error::new(e.kind(), format!("{name} : {e}"));
    OpenOptions::new()
        .read(true)
        .write(true)
        .custom_flags(OFlag::O_NOCTTY.bits())
        .open(device(name)?)
        .map_err(named)
}

/// Prépare les lecteurs de la puce, avec une copie des réglages d'usine.
fn drives() -> io::Result<Vec<Drive>> {
    let copies = Path::new(COPIES);
    private_folder(copies)?;
    let mut drives = Vec::new();
    for (names, letters) in FACTORY {
        let first = names.first().copied().unwrap_or_default();
        let target = format!("/run/{first}");
        let mounted = names
            .iter()
            .map(|name| mount_partition(name, &target))
            .find(Result::is_ok);
        for (letter, folder) in letters {
            let (from, copy) = (
                Path::new(&target).join(folder),
                copies.join(letter.to_string()),
            );
            if mounted.is_some() && from.is_dir() {
                copy_once(&from, &copy)?;
            } else if !copy.exists() {
                say(&format!(
                    "pas de réglages d'usine pour {letter}: dans {first}"
                ));
                // Sans ses réglages radio, la puce n'aurait plus d'identité.
                if *letter == 'Z' {
                    return Err(io::Error::other("Les réglages d'usine sont introuvables."));
                }
                private_folder(&copy)?;
            }
            drives.push(Drive {
                letter: *letter,
                root: copy,
                writable: true,
            });
        }
    }
    for letter in EMPTY {
        let root = copies.join(letter.to_string());
        private_folder(&root)?;
        drives.push(Drive {
            letter,
            root,
            writable: true,
        });
    }
    drives.extend(MAKER.map(|(letter, root)| Drive {
        letter,
        root: root.into(),
        writable: false,
    }));
    say("copie des réglages d'usine prête");
    Ok(drives)
}

/// Sert les fichiers de la puce, jusqu'à la fin du programme.
fn serve_files<T: Read + Write + Send + 'static>(port: T, mut files: Files, recent: Recent) {
    thread::spawn(move || {
        let result = serve(port, |request| {
            let answer = files.answer(request);
            let result = answer.first().and_then(|a| crate::wire::word(a, 0));
            let result = result.unwrap_or_default().cast_signed();
            let name = files::name_of(request).unwrap_or_default();
            remember(
                &recent,
                format!("fichier {:#x} {name} : {result}", request.operation),
            );
            answer
        });
        say(&format!("fichiers de la puce : {result:?}"));
    });
}

/// Répond aux questions de la puce sur le téléphone, jusqu'à la fin du programme.
fn serve_properties<T: Read + Write + Send + 'static>(
    port: T,
    properties: Properties,
    recent: Recent,
) {
    thread::spawn(move || {
        let result = serve(port, |request| {
            let (answer, name) = properties.answer(request);
            remember(&recent, format!("question {name}"));
            answer
        });
        say(&format!("questions de la puce : {result:?}"));
    });
}

fn remember(recent: &Recent, line: String) {
    let mut recent = recent.lock().unwrap_or_else(PoisonError::into_inner);
    if recent.len() >= 40 {
        recent.pop_front();
    }
    recent.push_back(line);
}

/// Répond aux demandes d'un port, une par une.
fn serve<T: Read + Write>(
    mut port: T,
    mut answer: impl FnMut(&Request) -> Vec<Vec<u8>>,
) -> io::Result<()> {
    let mut assembler = Assembler::default();
    let mut frame = vec![0; FRAME + 64];
    loop {
        // Chaque lecture rend un morceau entier.
        let length = match port.read(&mut frame) {
            Ok(0) => return Ok(()),
            Ok(length) => length,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        };
        let Some(request) = assembler.push(frame.get(..length).unwrap_or_default()) else {
            continue;
        };
        for piece in request.answer(&answer(&request)) {
            port.write_all(&piece)?;
        }
    }
}

#[cfg(test)]
mod tests {
    use std::os::unix::net::UnixDatagram;

    use super::*;
    use crate::{
        files::tests::{Folder, utf16},
        wire::tests::{ask, read},
    };

    /// Un port qui garde les morceaux séparés, comme celui du noyau.
    struct Port(UnixDatagram);

    impl Read for Port {
        fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
            self.0.recv(buffer)
        }
    }

    impl Write for Port {
        fn write(&mut self, buffer: &[u8]) -> io::Result<usize> {
            self.0.send(buffer)
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn a_waking_chip_gets_its_files() -> io::Result<()> {
        let folder = Folder::new("reveil")?;
        let setting: Vec<u8> = (0..=255).cycle().take(8000).collect();
        fs::write(folder.0.join("REGLAGE"), &setting)?;
        let (ours, chip) = UnixDatagram::pair()?;
        chip.set_read_timeout(Some(Duration::from_secs(5)))?;
        let drive = Drive {
            letter: 'Z',
            root: folder.0.clone(),
            writable: true,
        };
        let recent = Recent::default();
        serve_files(Port(ours), Files::new(vec![drive]), Arc::clone(&recent));
        let question = |operation, elements: &[&[u8]], pieces: usize| -> io::Result<_> {
            for frame in ask(operation, elements) {
                chip.send(&frame)?;
            }
            let mut answer = Vec::new();
            for _ in 0..pieces {
                let mut frame = vec![0; FRAME];
                let length = chip.recv(&mut frame)?;
                frame.truncate(length);
                answer.push(frame);
            }
            Ok(read(&answer).unwrap_or_default().1)
        };
        let one = 1_u32.to_le_bytes();
        let opened = question(0x1001, &[&utf16(r"Z:\reglage"), &[0, 1, 0, 0]], 1)?;
        assert_eq!(opened, [one]);
        let data = question(0x1003, &[&one, &8000_u32.to_le_bytes()], 3)?;
        assert_eq!(data.get(2), Some(&setting));
        let recent = recent.lock().unwrap_or_else(PoisonError::into_inner);
        assert_eq!(
            recent.front().map(String::as_str),
            Some(r"fichier 0x1001 Z:\reglage : 1")
        );
        Ok(())
    }
}
