//! Fichiers gardés entre deux démarrages, dans `/data`.
//!
//! On ne monte qu'une partition ext4 nommée `RUSTINE`, quel que soit son emplacement.
//! Celles d'Android ne portent pas ce nom : elles sont lues pour le vérifier, jamais montées.

use std::{
    fs::{self, File, OpenOptions},
    io::{self, Write},
    os::unix::fs::FileExt,
    path::Path,
    sync::{
        OnceLock,
        atomic::{AtomicBool, Ordering},
    },
    thread::{self, Thread},
    time::{Duration, Instant},
};

use nix::{
    mount::{MntFlags, MsFlags, mount, umount2},
    unistd::sync,
};

use crate::log::{log, take_pending};

const LABEL: &[u8] = b"RUSTINE";
const DATA: &str = "/data";
const JOURNAL: &str = "/data/journal.txt";
const OLD_JOURNAL: &str = "/data/journal-ancien.txt";
/// Au-delà, le journal est mis de côté au démarrage suivant.
const JOURNAL_MAX: u64 = 1 << 20;
const PERIOD: Duration = Duration::from_secs(1);
/// Une mémoire en panne ne doit pas empêcher l'arrêt.
const CLOSE_TIMEOUT: Duration = Duration::from_secs(3);

static WORKER: OnceLock<Thread> = OnceLock::new();
/// L'arrêt est en cours : `/data` doit être libéré.
static CLOSING: AtomicBool = AtomicBool::new(false);
static CLOSED: AtomicBool = AtomicBool::new(false);
static READY: AtomicBool = AtomicBool::new(false);

/// Vrai si `/data` est monté et n'est pas en cours de fermeture.
pub fn is_ready() -> bool {
    READY.load(Ordering::SeqCst) && !CLOSING.load(Ordering::SeqCst)
}

/// Ouvre `/data` et y tient le journal, dans un thread à part.
pub fn start() {
    match thread::Builder::new().name("stockage".into()).spawn(run) {
        Ok(handle) => {
            let _ = WORKER.set(handle.thread().clone());
        }
        Err(e) => log(&format!("stockage impossible : {e}")),
    }
}

/// Écrit les derniers messages et démonte `/data`, avant un arrêt.
pub fn close() {
    let Some(worker) = WORKER.get() else { return };
    CLOSED.store(false, Ordering::SeqCst);
    CLOSING.store(true, Ordering::SeqCst);
    worker.unpark();
    let start = Instant::now();
    while !CLOSED.load(Ordering::SeqCst) {
        if start.elapsed() > CLOSE_TIMEOUT {
            log("le stockage ne repond pas, arret sans lui");
            return;
        }
        thread::sleep(Duration::from_millis(20));
    }
}

/// Rouvre `/data`, si l'arrêt a été refusé.
pub fn reopen() {
    CLOSING.store(false, Ordering::SeqCst);
}

fn run() {
    loop {
        let mut journal = open().inspect_err(|e| log(&format!("stockage : {e}"))).ok();
        while !CLOSING.load(Ordering::SeqCst) {
            if let Some(file) = &mut journal
                && let Err(e) = flush(file)
            {
                log(&format!("journal : {e}"));
                journal = None;
            }
            thread::park_timeout(PERIOD);
        }
        if let Some(mut file) = journal {
            let _ = flush(&mut file);
        }
        READY.store(false, Ordering::SeqCst);
        unmount();
        CLOSED.store(true, Ordering::SeqCst);
        while CLOSING.load(Ordering::SeqCst) {
            thread::park_timeout(PERIOD);
        }
    }
}

fn open() -> io::Result<File> {
    let device = find(Path::new("/sys/class/block"), Path::new("/dev"))
        .ok_or_else(|| io::Error::other("aucune partition RUSTINE, rien ne sera garde"))?;
    fs::create_dir_all(DATA)?;
    let flags = MsFlags::MS_NOSUID | MsFlags::MS_NODEV | MsFlags::MS_NOATIME;
    let path = format!("/dev/{device}");
    mount(Some(path.as_str()), DATA, Some("ext4"), flags, None::<&str>)?;
    log(&format!("stockage : {device} dans {DATA}"));
    READY.store(true, Ordering::SeqCst);
    open_journal()
}

/// Cherche la partition ou le disque qui porte notre nom.
fn find(blocks: &Path, dev: &Path) -> Option<String> {
    fs::read_dir(blocks).ok()?.flatten().find_map(|entry| {
        let name = entry.file_name().into_string().ok()?;
        let device = File::open(dev.join(&name)).ok()?;
        // Les champs utiles du superbloc ext4, qui commence à l'octet 1024.
        let (mut magic, mut label) = ([0; 2], [0; 16]);
        device.read_exact_at(&mut magic, 1024 + 0x38).ok()?;
        device.read_exact_at(&mut label, 1024 + 0x78).ok()?;
        let label = label.split(|byte| *byte == 0).next();
        (magic == [0x53, 0xef] && label == Some(LABEL)).then_some(name)
    })
}

fn open_journal() -> io::Result<File> {
    if fs::metadata(JOURNAL).is_ok_and(|info| info.len() > JOURNAL_MAX) {
        fs::rename(JOURNAL, OLD_JOURNAL)?;
    }
    let mut journal = OpenOptions::new().create(true).append(true).open(JOURNAL)?;
    journal.write_all(b"\n--- demarrage ---\n")?;
    Ok(journal)
}

/// Écrit les messages en attente et s'assure qu'ils sont enregistrés.
fn flush(journal: &mut File) -> io::Result<()> {
    let pending = take_pending();
    if pending.is_empty() {
        return Ok(());
    }
    journal.write_all(pending.as_bytes())?;
    journal.sync_data()
}

/// Démonte `/data`, même si un programme l'utilise encore.
fn unmount() {
    if umount2(DATA, MntFlags::empty()).is_err() {
        // Échoue aussi si rien n'est monté : sans conséquence.
        sync();
        let _ = umount2(DATA, MntFlags::MNT_DETACH);
    }
}

#[cfg(test)]
mod tests {
    use std::{env, fs, path::Path, process};

    use super::find;

    fn add(root: &Path, name: &str, magic: [u8; 2], label: &[u8]) -> std::io::Result<()> {
        let mut image = vec![0; 1024 + 0x78];
        image.splice(1024 + 0x38..1024 + 0x3a, magic);
        image.extend(label);
        image.resize(4096, 0);
        fs::create_dir_all(root.join("sys").join(name))?;
        fs::create_dir_all(root.join("dev"))?;
        fs::write(root.join("dev").join(name), image)
    }

    #[test]
    fn mounts_only_the_partition_with_our_name() -> std::io::Result<()> {
        let root = env::temp_dir().join(format!("rustine-stockage-{}", process::id()));
        let look = || find(&root.join("sys"), &root.join("dev"));
        add(&root, "mmcblk0p1", [0; 2], b"RUSTINE")?;
        add(&root, "mmcblk0p37", [0x53, 0xef], b"cache")?;
        add(&root, "mmcblk0p38", [0x53, 0xef], b"RUSTINE2")?;
        add(&root, "mmcblk0p39", [0x53, 0xef], b"")?;
        fs::write(root.join("dev/mmcblk0p1"), "trop court")?;
        assert_eq!(look(), None);
        add(&root, "mmcblk0p30", [0x53, 0xef], b"RUSTINE")?;
        assert_eq!(look().as_deref(), Some("mmcblk0p30"));
        fs::remove_dir_all(root)
    }
}
