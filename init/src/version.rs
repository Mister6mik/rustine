//! Choisit la version de Rustine à démarrer, et passe la main à celle de `/data`.
//!
//! L'init lancé par le noyau est celui de la partition de démarrage. Il déballe la version
//! choisie en mémoire, l'essaie, puis devient son init. Avant ce dernier pas, la moindre
//! erreur laisse la place à une version plus ancienne, et pour finir à la sienne.

use std::{
    convert::Infallible,
    env,
    ffi::CString,
    fs::{self, DirBuilder, OpenOptions},
    io::{self, Write},
    os::unix::fs::{DirBuilderExt, MetadataExt},
    path::Path,
    process::{Command, Stdio},
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};

use nix::{
    mount::{MntFlags, MsFlags, mount, umount2},
    unistd::{chdir, chroot, execve},
};
use versions::{FOLDER, Kept, NUMBER_FILE, State};

use crate::{
    archive, devices,
    log::{log, take_pending},
    power::{self, Action},
    storage,
};

/// Option qui demande seulement à l'init s'il peut se lancer.
pub const TRY: &str = "--essai";
/// Dit à l'init d'une version choisie qu'il n'a plus à choisir.
const CHOSEN: &str = "RUSTINE_CHOISIE";
const NEW_ROOT: &str = "/nouvelle";
/// La mémoire du téléphone peut se montrer un peu après l'init.
const PARTITION_TIMEOUT: Duration = Duration::from_secs(5);
/// Une mémoire en panne ne doit pas empêcher la base de démarrer.
const CHOICE_TIMEOUT: Duration = Duration::from_secs(40);
/// Une version nouvelle qui n'a rien confirmé après ce délai est abandonnée.
const TRIAL_TIMEOUT: Duration = Duration::from_secs(120);

/// Passe la main à la version choisie. Revient si c'est celle-ci.
pub fn choose() {
    if is_chosen() {
        log(&format!("version {}, rangee dans /data", own_number()));
        watch_trial();
        return;
    }
    log(&format!(
        "version {}, de la partition de demarrage",
        own_number()
    ));
    let (answer, prepared) = mpsc::channel();
    let spawned = thread::Builder::new()
        .name("version".into())
        .spawn(move || answer.send(prepare()));
    if let Err(e) = spawned {
        log(&format!("choix de la version impossible : {e}"));
        return;
    }
    match prepared.recv_timeout(CHOICE_TIMEOUT) {
        Ok(Some(number)) => {
            log(&format!("passage a la version {number}"));
            let e = switch();
            // Le noyau va paniquer, puis redémarrer : ce démarrage est déjà compté.
            log(&format!("passage impossible : {e}"));
        }
        Ok(None) => {}
        Err(_) => log("la memoire ne repond pas, version de la partition de demarrage"),
    }
}

fn is_chosen() -> bool {
    env::var_os(CHOSEN).is_some()
}

fn own_number() -> u32 {
    versions::number(Path::new(NUMBER_FILE)).unwrap_or_default()
}

/// Prépare la version à démarrer et renvoie son numéro, ou `None` s'il faut garder celle-ci.
fn prepare() -> Option<u32> {
    let start = Instant::now();
    while let Err(e) = storage::open() {
        if start.elapsed() > PARTITION_TIMEOUT {
            log(&format!("version : {e}"));
            return None;
        }
        thread::sleep(Duration::from_millis(100));
        devices::populate();
    }
    let prepared = prepare_from(Path::new(FOLDER), own_number());
    if prepared.is_some() {
        // L'init suivant tient son propre journal.
        let journal = OpenOptions::new().append(true).open(storage::JOURNAL);
        if let Ok(mut journal) = journal {
            let _ = journal.write_all(format!("\n{}", take_pending()).as_bytes());
        }
    }
    storage::unmount();
    prepared
}

fn prepare_from(folder: &Path, base: u32) -> Option<u32> {
    let before = State::read(folder);
    let mut state = before.clone();
    loop {
        let chosen = state.choose(base);
        // Ce démarrage doit être compté avant d'avoir lieu.
        if state != before
            && let Err(e) = state.write(folder)
        {
            log(&format!("etat des versions : {e}"));
            return None;
        }
        let kept = chosen?;
        match install(&kept, folder) {
            Ok(()) => return Some(kept.number),
            Err(e) => {
                log(&format!("version {} ecartee : {e}", kept.number));
                let _ = umount2(NEW_ROOT, MntFlags::MNT_DETACH);
                state.give_up();
            }
        }
    }
}

/// Déballe une version en mémoire et vérifie qu'elle peut se lancer.
fn install(kept: &Kept, folder: &Path) -> io::Result<()> {
    let image = kept.load(folder)?;
    DirBuilder::new()
        .recursive(true)
        .mode(0o755)
        .create(NEW_ROOT)?;
    let flags = MsFlags::empty();
    mount(
        Some("tmpfs"),
        NEW_ROOT,
        Some("tmpfs"),
        flags,
        Some("mode=0755"),
    )?;
    let root = Path::new(NEW_ROOT);
    archive::unpack(&image, root)?;
    if versions::number(&root.join(NUMBER_FILE.trim_start_matches('/'))) != Some(kept.number) {
        return Err(io::Error::other("numero inattendu"));
    }
    let status = Command::new(root.join("init"))
        .arg(TRY)
        .env_clear()
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()?;
    if !status.success() {
        return Err(io::Error::other("son init ne se lance pas"));
    }
    Ok(())
}

/// Remplace la racine par la nouvelle, et ce programme par son init.
///
/// Ne revient qu'en cas d'erreur.
fn switch() -> io::Error {
    let moved = || -> io::Result<Infallible> {
        // La version suivante les monte elle-même.
        for dir in ["/dev/pts", "/dev", "/run", "/tmp", "/sys", "/proc"] {
            let _ = umount2(dir, MntFlags::MNT_DETACH);
        }
        chdir(NEW_ROOT)?;
        empty_root()?;
        mount(Some("."), "/", None::<&str>, MsFlags::MS_MOVE, None::<&str>)?;
        chroot(".")?;
        chdir("/")?;
        let init = CString::new("/init")?;
        let chosen = CString::new(format!("{CHOSEN}=1"))?;
        execve(&init, &[&init], &[&chosen]).map_err(io::Error::from)
    };
    let Err(e) = moved();
    e
}

/// Rend la mémoire prise par l'ancienne racine, sans toucher à ce qui est monté dessus.
fn empty_root() -> io::Result<()> {
    let device = fs::metadata("/")?.dev();
    for entry in fs::read_dir("/")?.flatten() {
        let Ok(about) = entry.metadata() else {
            continue;
        };
        // `dev` tient compte d'un montage, et un lien n'est pas suivi.
        if fs::symlink_metadata(entry.path()).is_ok_and(|info| info.dev() != device) {
            continue;
        }
        let _ = if about.is_dir() {
            fs::remove_dir_all(entry.path())
        } else {
            fs::remove_file(entry.path())
        };
    }
    Ok(())
}

/// Redémarre si une version nouvelle ne fait pas ses preuves : la précédente revient alors.
fn watch_trial() {
    let spawned = thread::Builder::new()
        .name("essai-version".into())
        .spawn(|| {
            thread::sleep(TRIAL_TIMEOUT);
            let state = State::read(Path::new(FOLDER));
            if !storage::is_ready() || state.trial {
                log("version jamais confirmee, retour a la precedente");
                power::request(Action::Reboot);
            }
        });
    if let Err(e) = spawned {
        log(&format!("surveillance de la version impossible : {e}"));
    }
}

/// Un noyau qui panique doit redémarrer, sinon le téléphone resterait figé.
pub fn restart_on_panic() {
    const SETTING: &str = "/proc/sys/kernel/panic";
    if fs::read_to_string(SETTING).is_ok_and(|text| text.trim() == "0")
        && let Err(e) = fs::write(SETTING, "5")
    {
        log(&format!("redemarrage apres une panique : {e}"));
    }
}
