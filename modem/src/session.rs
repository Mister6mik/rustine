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

use commun::modem::{Card, Phase, State};
use nix::{
    fcntl::OFlag,
    poll::{PollFd, PollFlags, PollTimeout, poll},
    sys::prctl,
};
use puces::partitions::{device, mount_partition, mount_vendor};

use crate::{
    at::{Line, Reply},
    drives::{Drive, copy_once, private_folder},
    files::{self, Files},
    monitor::{Monitor, Stage},
    properties::Properties,
    report::{save_kernel_messages, say},
    wire::{Assembler, FRAME, Request},
};

/// Copies des réglages d'usine, et ce que la puce y a changé.
pub const COPIES: &str = "/data/modem";
/// Le noyau abandonne après trente secondes sans nouvelles de la puce.
const START: Duration = Duration::from_secs(75);
const ANSWER: Duration = Duration::from_secs(5);
/// Allumer la carte SIM prend parfois du temps.
const POWER: Duration = Duration::from_secs(20);
/// Une carte qui hésite plus longtemps est dite illisible.
const CARD: Duration = Duration::from_secs(40);
/// Entre deux regards sur la puce réveillée.
const PAUSE: Duration = Duration::from_secs(5);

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
        if asleep_asked(Duration::from_millis(200))? {
            return monitor.stop();
        }
    }
    say("la puce a démarré");
    // Ouvert plus tôt, ce port ferait attendre le noyau pour rien.
    let mut line = Line(port("ttyC0")?);
    greet(&mut line, state)?;
    state.phase = Phase::On;
    publish(state);
    watch(&mut line, &monitor, state)
}

/// Premiers mots avec la puce : sa version, puis la carte SIM allumée mais l'antenne éteinte.
fn greet<T: Read + Write + AsFd>(line: &mut Line<T>, state: &mut State) -> io::Result<()> {
    let end = Instant::now() + Duration::from_secs(20);
    while let Err(e) = line.ask("AT", Duration::from_secs(2)) {
        if e.kind() != io::ErrorKind::TimedOut || Instant::now() > end {
            say(&format!("AT : {e}"));
            return Err(io::Error::other("La puce a démarré mais ne répond pas."));
        }
    }
    say("la puce répond");
    for command in ["ATE0", "AT+CMEE=1"] {
        say(&format!(
            "{command} : {}",
            verdict(&line.ask(command, ANSWER))
        ));
    }
    state.version = line.version(ANSWER)?;
    say(&format!(
        "version : {}",
        state.version.as_deref().unwrap_or("?")
    ));
    let power = line.ask("AT+CFUN=4", POWER);
    // Sans cela, la carte ne répondra pas, et la page le dira.
    say(&format!("AT+CFUN=4 : {}", verdict(&power)));
    Ok(())
}

/// Regarde la carte SIM de temps en temps, jusqu'à ce qu'on demande d'endormir la puce.
fn watch<T: Read + Write + AsFd>(
    line: &mut Line<T>,
    monitor: &Monitor,
    state: &mut State,
) -> io::Result<()> {
    let end = Instant::now() + CARD;
    loop {
        if monitor.stage()? != Stage::Ready {
            thread::sleep(Duration::from_secs(3));
            return Err(io::Error::other("La puce s'est arrêtée toute seule."));
        }
        // Une réponse en retard sera lue au tour suivant.
        let answer = line.card(ANSWER).or_else(|e| match e.kind() {
            io::ErrorKind::TimedOut => Ok(None),
            _ => Err(e),
        });
        let card = match answer? {
            Some(card) => card,
            None if Instant::now() > end => Card::Broken,
            None => Card::Unknown,
        };
        if card != state.card {
            say(&format!("carte SIM : {card:?}"));
            state.card = card;
            publish(state);
        }
        let pause = if card == Card::Unknown {
            Duration::from_secs(1)
        } else {
            PAUSE
        };
        if asleep_asked(pause)? {
            say("la puce s'endort");
            // Elle range ses réglages avant de s'arrêter.
            let _ = line.ask("AT+CFUN=0", ANSWER);
            return monitor.stop();
        }
    }
}

/// Le résultat d'une commande, sans ce qu'elle a répondu.
fn verdict(reply: &io::Result<Reply>) -> String {
    match reply {
        Ok(Reply::Done(_)) => "OK".to_owned(),
        Ok(Reply::Refused(Some(number))) => format!("erreur {number}"),
        Ok(Reply::Refused(None)) => "erreur".to_owned(),
        Err(e) => e.to_string(),
    }
}

/// Attend un peu. Vrai si le service a fermé l'entrée : il veut endormir la puce, ou il est mort.
fn asleep_asked(wait: Duration) -> io::Result<bool> {
    let input = io::stdin();
    let mut watched = [PollFd::new(input.as_fd(), PollFlags::POLLIN)];
    let wait = PollTimeout::try_from(wait).unwrap_or(PollTimeout::from(1000_u16));
    Ok(poll(&mut watched, wait)? > 0)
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
        at::tests::chip,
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

    #[test]
    fn a_chip_without_card_still_introduces_itself() -> io::Result<()> {
        let mut line = chip(&[
            ("AT", "AT\r\r\nOK\r\n"),
            ("ATE0", "ATE0\r\r\nOK\r\n"),
            ("AT+CMEE=1", "\r\nOK\r\n"),
            ("AT+CGMR", "\r\n+CGMR: MOLY.LR12A\r\n\r\nOK\r\n"),
            ("AT+CFUN=4", "\r\nOK\r\n"),
            ("AT+CPIN?", "\r\n+CME ERROR: 10\r\n"),
        ])?;
        let mut state = State::default();
        greet(&mut line, &mut state)?;
        assert_eq!(state.version.as_deref(), Some("MOLY.LR12A"));
        assert_eq!(line.card(ANSWER)?, Some(Card::Absent));
        Ok(())
    }
}
