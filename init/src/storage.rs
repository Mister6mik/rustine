//! Fichiers gardés entre deux démarrages, dans `/data`.
//!
//! On ne monte qu'une partition ext4 nommée `RUSTINE`, quel que soit son emplacement.
//! S'il y en a plusieurs, la plus grande l'emporte. Le système de fichiers est agrandi au
//! besoin : on peut donc écrire une petite image dans une grande partition.
//! Celles d'Android ne portent pas ce nom : elles sont lues pour le vérifier, jamais montées.

use std::{
    fs::{self, File, OpenOptions},
    io::{self, Write},
    os::{fd::AsRawFd, unix::fs::FileExt},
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

nix::ioctl_write_ptr!(
    /// `EXT4_IOC_RESIZE_FS` : nouvelle taille d'un système ext4 monté, en blocs.
    resize_fs,
    b'f',
    16,
    u64
);

const LABEL: &[u8] = b"RUSTINE";
const DATA: &str = "/data";
/// Journal gardé entre deux démarrages.
pub const JOURNAL: &str = "/data/journal.txt";
const OLD_JOURNAL: &str = "/data/journal-ancien.txt";
/// Au-delà, le journal est mis de côté au démarrage suivant.
const JOURNAL_MAX: u64 = 1 << 20;
const PERIOD: Duration = Duration::from_secs(1);
/// Au-delà, on considère qu'il n'y a pas de partition à ouvrir.
const OPEN_TIMEOUT: Duration = Duration::from_secs(30);
/// Attente avant de rouvrir le journal après un échec.
const JOURNAL_RETRY: Duration = Duration::from_secs(10);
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
        let started = Instant::now();
        let mut error = String::new();
        // La même erreur n'est écrite qu'une fois de suite.
        let mut report = |message: String| {
            if message != error {
                log(&message);
                error = message;
            }
        };
        let mut journal = None;
        let mut journal_at = started;
        let mut header = "\n--- demarrage ---\n";
        while !CLOSING.load(Ordering::SeqCst) {
            // Une partition peut apparaître un peu après l'init.
            if !READY.load(Ordering::SeqCst) && started.elapsed() < OPEN_TIMEOUT {
                match open() {
                    Ok(()) => READY.store(true, Ordering::SeqCst),
                    Err(e) => report(format!("stockage : {e}")),
                }
            }
            // Un journal en échec n'empêche pas de se servir de `/data` : on réessaie plus tard.
            if READY.load(Ordering::SeqCst) && journal.is_none() && Instant::now() >= journal_at {
                match open_journal(header) {
                    Ok(file) => {
                        journal = Some(file);
                        header = "";
                    }
                    Err(e) => {
                        report(format!("journal : {e}"));
                        journal_at = Instant::now() + JOURNAL_RETRY;
                    }
                }
            }
            if let Some(file) = &mut journal
                && let Err(e) = flush(file)
            {
                report(format!("journal : {e}"));
                journal = None;
                journal_at = Instant::now() + JOURNAL_RETRY;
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

/// Monte `/data` et l'agrandit au besoin.
pub fn open() -> io::Result<()> {
    let found = find(Path::new("/sys/class/block"), Path::new("/dev"))
        .ok_or_else(|| io::Error::other("aucune partition RUSTINE, rien ne sera garde"))?;
    let device = &found.name;
    fs::create_dir_all(DATA)?;
    let flags = MsFlags::MS_NOSUID | MsFlags::MS_NODEV | MsFlags::MS_NOATIME;
    let path = format!("/dev/{device}");
    mount(Some(path.as_str()), DATA, Some("ext4"), flags, None::<&str>)?;
    log(&format!("stockage : {device} dans {DATA}"));
    if let Some(blocks) = found.grown_blocks() {
        match grow(blocks) {
            Ok(()) => log("stockage agrandi a toute la partition"),
            Err(e) => log(&format!("stockage pas agrandi : {e}")),
        }
    }
    Ok(())
}

/// Agrandit le système de fichiers monté, sans toucher à ce qu'il contient.
fn grow(blocks: u64) -> io::Result<()> {
    let folder = File::open(DATA)?;
    // SAFETY: le descripteur est ouvert, et `blocks` est un entier de 64 bits que
    // l'ioctl ne fait que lire.
    unsafe { resize_fs(folder.as_raw_fd(), &raw const blocks) }?;
    Ok(())
}

/// Une partition à notre nom, et ce que dit son superbloc.
#[derive(Debug, PartialEq, Eq)]
struct Partition {
    name: String,
    /// Taille de la partition, en octets.
    size: u64,
    block_size: u64,
    /// Taille du système de fichiers, en blocs.
    blocks: u64,
}

impl Partition {
    /// Nouvelle taille en blocs, si la partition est nettement plus grande.
    fn grown_blocks(&self) -> Option<u64> {
        let possible = self.size / self.block_size;
        // Un petit reste ne suffit pas à former un groupe : inutile d'y revenir sans fin.
        (possible > self.blocks + self.blocks / 8).then_some(possible)
    }
}

/// Cherche la plus grande partition (ou disque) qui porte notre nom.
fn find(blocks: &Path, dev: &Path) -> Option<Partition> {
    let partitions = fs::read_dir(blocks).ok()?.flatten().filter_map(|entry| {
        let name = entry.file_name().into_string().ok()?;
        let device = File::open(dev.join(&name)).ok()?;
        // Le superbloc ext4 commence à l'octet 1024.
        let (mut magic, mut label) = ([0; 2], [0; 16]);
        device.read_exact_at(&mut magic, 1024 + 0x38).ok()?;
        device.read_exact_at(&mut label, 1024 + 0x78).ok()?;
        let label = label.split(|byte| *byte == 0).next();
        if magic != [0x53, 0xef] || label != Some(LABEL) {
            return None;
        }
        let number = |offset: u64| {
            let mut bytes = [0; 4];
            device.read_exact_at(&mut bytes, 1024 + offset).ok()?;
            Some(u32::from_le_bytes(bytes))
        };
        let sectors = fs::read_to_string(entry.path().join("size")).ok()?;
        Some(Partition {
            name,
            size: sectors.trim().parse::<u64>().ok()?.checked_mul(512)?,
            // 64 Kio au plus : une autre valeur signale un superbloc abîmé.
            block_size: 1024 << number(0x18).filter(|log| *log <= 6)?,
            blocks: number(0x04)?.into(),
        })
    });
    partitions.max_by_key(|partition| partition.size)
}

/// Ouvre le journal et y écrit `header`.
fn open_journal(header: &str) -> io::Result<File> {
    if fs::metadata(JOURNAL).is_ok_and(|info| info.len() > JOURNAL_MAX) {
        fs::rename(JOURNAL, OLD_JOURNAL)?;
    }
    let mut journal = OpenOptions::new().create(true).append(true).open(JOURNAL)?;
    journal.write_all(header.as_bytes())?;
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
pub fn unmount() {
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

    /// Partition de `sectors` secteurs, avec un système de 16 blocs de 4 Kio.
    fn add(
        root: &Path,
        name: &str,
        magic: [u8; 2],
        label: &[u8],
        sectors: u32,
    ) -> std::io::Result<()> {
        let mut image = vec![0; 1024 + 0x78];
        image.splice(1024 + 0x04..1024 + 0x08, 16_u32.to_le_bytes());
        image.splice(1024 + 0x18..1024 + 0x1c, 2_u32.to_le_bytes());
        image.splice(1024 + 0x38..1024 + 0x3a, magic);
        image.extend(label);
        image.resize(4096, 0);
        fs::create_dir_all(root.join("sys").join(name))?;
        fs::create_dir_all(root.join("dev"))?;
        fs::write(
            root.join("sys").join(name).join("size"),
            format!("{sectors}\n"),
        )?;
        fs::write(root.join("dev").join(name), image)
    }

    #[test]
    fn mounts_only_the_largest_partition_with_our_name() -> std::io::Result<()> {
        let root = env::temp_dir().join(format!("rustine-stockage-{}", process::id()));
        let look = || {
            let found = find(&root.join("sys"), &root.join("dev"));
            found.map(|p| (p.name.clone(), p.grown_blocks()))
        };
        let ext4 = [0x53, 0xef];
        add(&root, "mmcblk0p1", [0; 2], b"RUSTINE", 9999)?;
        add(&root, "mmcblk0p37", ext4, b"cache", 9999)?;
        add(&root, "mmcblk0p38", ext4, b"RUSTINE2", 9999)?;
        add(&root, "mmcblk0p39", ext4, b"", 9999)?;
        fs::write(root.join("dev/mmcblk0p1"), "trop court")?;
        assert_eq!(look(), None);
        add(&root, "mmcblk0p30", ext4, b"RUSTINE", 16 * 8)?;
        assert_eq!(look(), Some(("mmcblk0p30".into(), None)));
        add(&root, "mmcblk0p42", ext4, b"RUSTINE", 1000 * 8)?;
        assert_eq!(look(), Some(("mmcblk0p42".into(), Some(1000))));
        fs::remove_dir_all(root)
    }
}
