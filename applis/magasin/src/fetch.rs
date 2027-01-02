//! Télécharge un paquet pendant que l'écran vit sa vie.

use std::{
    fmt::Write as _,
    fs::{self, File},
    io::{self, BufReader, Write},
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64, Ordering::Relaxed},
        mpsc::{self, Receiver, TryRecvError},
    },
    thread,
};

use appli::{icons::Icon, protocol::DOWNLOADED, units};
use nix::sys::statvfs::statvfs;
use paquet::{LARGEST, Manifest, Package};
use reseau::Trouble;
use sha2::{Digest, Sha256};

/// Nom d'un téléchargement en cours. L'interface ne lit que [`DOWNLOADED`].
const PARTIAL: &str = "partiel-";
/// Place laissée libre, pour que les applis puissent encore enregistrer.
const MARGIN: u64 = 1_000_000;

/// Reçoit un morceau et la taille annoncée, et dit s'il faut continuer.
pub type Receive<'a> = &'a mut dyn FnMut(&[u8], Option<u64>) -> bool;

/// Comment le magasin va sur internet. Les essais y répondent eux-mêmes.
#[derive(Clone, Copy)]
pub struct Source {
    pub list: fn() -> Result<Vec<u8>, Trouble>,
    pub package: fn(&str, Receive<'_>) -> Result<(), Trouble>,
}

/// Pourquoi rien n'a été reçu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Failure {
    /// Internet a manqué.
    Lost,
    /// Le serveur n'a rien à cette adresse.
    Absent,
    /// Ce n'est pas le paquet attendu, ou pas un paquet.
    Damaged,
    /// Il manque cette place, en octets.
    NoRoom(u64),
    /// Le téléphone n'a pas pu écrire.
    Disk,
}

impl Failure {
    /// Ce qui s'est passé, en une phrase.
    pub fn words(self) -> String {
        match self {
            Self::Lost => "Connexion perdue. Rien n'a été installé.".to_owned(),
            Self::Absent | Self::Damaged => {
                "Le paquet reçu est abîmé. Rien n'a été installé.".to_owned()
            }
            Self::NoRoom(bytes) => {
                let missing = bytes.div_ceil(1_000_000);
                format!("Il manque {missing}\u{a0}Mo de place.")
            }
            Self::Disk => "Le téléphone n'a pas pu l'enregistrer.".to_owned(),
        }
    }
}

/// Un paquet reçu, et prêt à être installé.
#[derive(Debug)]
pub struct Found {
    pub manifest: Manifest,
    pub icon: Icon,
    pub size: u64,
}

/// Ce que la liste promet d'un paquet.
pub struct Promise {
    pub size: u64,
    pub hash: String,
}

/// Où en est un téléchargement.
#[derive(Debug, Default)]
struct Progress {
    received: AtomicU64,
    /// Zéro si la taille n'est pas connue.
    total: AtomicU64,
    stopped: AtomicBool,
}

/// Un téléchargement en cours. Le lâcher l'arrête.
pub struct Fetch {
    progress: Arc<Progress>,
    answer: Receiver<Result<Found, Failure>>,
}

impl Fetch {
    /// Commence à télécharger dans `folder`.
    pub fn start(
        source: Source,
        address: String,
        promise: Option<Promise>,
        folder: PathBuf,
    ) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let progress = Arc::new(Progress::default());
        if let Some(promise) = &promise {
            progress.total.store(promise.size, Relaxed);
        }
        let (sender, answer) = mpsc::channel();
        let shared = Arc::clone(&progress);
        // Un téléchargement arrêté peut encore tenir son fichier quand le suivant commence.
        let partial = folder.join(format!("{PARTIAL}{}", NEXT.fetch_add(1, Relaxed)));
        thread::spawn(move || {
            let job = Job {
                source,
                address,
                promise,
                progress: &shared,
                partial: &partial,
            };
            let result = job.run(&folder);
            if let Err(failure) = &result {
                eprintln!("telechargement : {failure:?}");
                let _ = fs::remove_file(&partial);
            }
            let _ = sender.send(result);
        });
        Self { progress, answer }
    }

    /// Octets reçus, et taille totale si elle est connue.
    pub fn progress(&self) -> (u64, Option<u64>) {
        let total = self.progress.total.load(Relaxed);
        (
            self.progress.received.load(Relaxed),
            (total > 0).then_some(total),
        )
    }

    /// Le résultat, s'il est arrivé.
    pub fn answer(&self) -> Option<Result<Found, Failure>> {
        match self.answer.try_recv() {
            Ok(result) => Some(result),
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => Some(Err(Failure::Disk)),
        }
    }
}

impl Drop for Fetch {
    fn drop(&mut self) {
        self.progress.stopped.store(true, Relaxed);
    }
}

/// Efface ce qu'un téléchargement coupé a laissé, et le dernier paquet reçu.
pub fn clean(folder: &Path) {
    for entry in fs::read_dir(folder).into_iter().flatten().flatten() {
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if name.starts_with(PARTIAL) || name == DOWNLOADED {
            let _ = fs::remove_file(entry.path());
        }
    }
}

/// Le travail, dans son propre fil.
struct Job<'a> {
    source: Source,
    address: String,
    promise: Option<Promise>,
    progress: &'a Progress,
    partial: &'a Path,
}

impl Job<'_> {
    fn run(&self, folder: &Path) -> Result<Found, Failure> {
        let disk = |e: io::Error| {
            eprintln!("telechargement : {e}");
            Failure::Disk
        };
        let most = self
            .promise
            .as_ref()
            .map_or(LARGEST, |promise| promise.size);
        if let Some(promise) = &self.promise {
            check_room(folder, promise.size)?;
        }
        let mut file = File::create(self.partial).map_err(disk)?;
        let mut hash = Sha256::new();
        let (mut size, mut problem) = (0_u64, None);
        let result = (self.source.package)(&self.address, &mut |piece, announced| {
            if size == 0
                && self.promise.is_none()
                && let Some(total) = announced
            {
                self.progress.total.store(total, Relaxed);
                problem = check_room(folder, total).err();
            }
            size += piece.len() as u64;
            if size > most {
                problem = Some(Failure::Damaged);
            }
            if problem.is_some() || self.progress.stopped.load(Relaxed) {
                return false;
            }
            hash.update(piece);
            if let Err(e) = file.write_all(piece) {
                problem = Some(disk(e));
                return false;
            }
            self.progress.received.store(size, Relaxed);
            true
        });
        if let Some(problem) = problem {
            return Err(problem);
        }
        result.map_err(|trouble| {
            eprintln!("telechargement : {trouble}");
            match trouble {
                Trouble::Unreachable(_) | Trouble::Stopped => Failure::Lost,
                Trouble::Status(_) => Failure::Absent,
                Trouble::TooLong => Failure::Damaged,
            }
        })?;
        file.sync_all().map_err(disk)?;
        drop(file);
        if let Some(promise) = &self.promise {
            let found = hash.finalize();
            let found = hex(&found);
            if size != promise.size || found != promise.hash {
                return Err(Failure::Damaged);
            }
        }
        let package = File::open(self.partial).map_err(disk)?;
        let package = Package::read(BufReader::new(package)).map_err(|e| {
            eprintln!("paquet : {e}");
            Failure::Damaged
        })?;
        // Un arrêt arrivé trop tard pour être vu plus haut ne doit rien laisser.
        if self.progress.stopped.load(Relaxed) {
            return Err(Failure::Lost);
        }
        fs::rename(self.partial, folder.join(DOWNLOADED)).map_err(disk)?;
        Ok(Found {
            manifest: package.manifest,
            icon: package.icon,
            size,
        })
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().fold(String::new(), |mut text, byte| {
        // Écrire dans une chaîne ne peut pas échouer.
        let _ = write!(text, "{byte:02x}");
        text
    })
}

/// Le paquet, puis l'appli qui en sort, doivent tenir ensemble.
fn check_room(folder: &Path, size: u64) -> Result<(), Failure> {
    let Ok(disk) = statvfs(folder) else {
        return Ok(());
    };
    #[allow(clippy::useless_conversion, reason = "32 bits sur le téléphone")]
    let free = u64::from(disk.blocks_available()) * u64::from(disk.fragment_size());
    let needed = size.saturating_mul(2).saturating_add(MARGIN);
    match needed.checked_sub(free) {
        None | Some(0) => Ok(()),
        Some(missing) => Err(Failure::NoRoom(missing)),
    }
}

/// « 0,7 sur 1,2 Mo », ou « 0,7 Mo reçus ».
pub fn amount((received, total): (u64, Option<u64>)) -> String {
    match total {
        Some(total) => format!(
            "{} sur {}\u{a0}Mo",
            units::millions(received),
            units::millions(total)
        ),
        None => format!("{}\u{a0}Mo reçus", units::millions(received)),
    }
}

#[cfg(test)]
mod tests {
    use std::{env, process, time::Duration};

    use paquet::samples::{SVG, TOML, program, tar};

    use super::*;

    fn package() -> Vec<u8> {
        tar(&[
            (paquet::MANIFEST, TOML.as_bytes()),
            (paquet::ICON, SVG.as_bytes()),
            (paquet::PROGRAM, &program()),
        ])
    }

    const FINE: Source = Source {
        list: || Err(Trouble::Status(404)),
        package: |address, receive| {
            let package = package();
            match address {
                "coupe" => Err(Trouble::Unreachable("essai".to_owned())),
                "absent" => Err(Trouble::Status(404)),
                "lent" => {
                    while receive(&[0], None) {
                        thread::sleep(Duration::from_millis(1));
                    }
                    Err(Trouble::Stopped)
                }
                "enorme" => {
                    receive(b"a", Some(1 << 60));
                    Err(Trouble::Stopped)
                }
                _ => {
                    for piece in package.chunks(700) {
                        if !receive(piece, Some(package.len() as u64)) {
                            return Err(Trouble::Stopped);
                        }
                    }
                    Ok(())
                }
            }
        },
    };

    fn wait(fetch: &Fetch) -> Result<Found, Failure> {
        loop {
            if let Some(answer) = fetch.answer() {
                return answer;
            }
            thread::sleep(Duration::from_millis(1));
        }
    }

    #[test]
    fn only_the_promised_package_is_kept() -> io::Result<()> {
        let folder = env::temp_dir().join(format!("rustine-telecharge-{}", process::id()));
        fs::create_dir_all(&folder)?;
        let package = package();

        let hash = hex(&Sha256::digest(&package));
        let size = package.len() as u64;
        let get = |address: &str, promise: Option<(u64, &str)>| {
            let promise = promise.map(|(size, hash)| Promise {
                size,
                hash: hash.to_owned(),
            });
            wait(&Fetch::start(
                FINE,
                address.to_owned(),
                promise,
                folder.clone(),
            ))
        };
        let names = || {
            let entries = fs::read_dir(&folder).into_iter().flatten().flatten();
            entries.map(|entry| entry.file_name()).collect::<Vec<_>>()
        };
        for (address, promise, failure) in [
            ("coupe", None, Failure::Lost),
            ("absent", None, Failure::Absent),
            ("x", Some((size, "00")), Failure::Damaged),
            ("x", Some((size - 1, hash.as_str())), Failure::Damaged),
            ("x", Some((size + 1, hash.as_str())), Failure::Damaged),
        ] {
            assert_eq!(get(address, promise).err(), Some(failure));
        }
        for promise in [None, Some((1 << 60, ""))] {
            assert!(matches!(get("enorme", promise), Err(Failure::NoRoom(_))));
        }
        assert_eq!(names(), [""; 0]);

        let found = get("x", Some((size, &hash))).map(|found| (found.manifest.id, found.size));
        assert_eq!(found, Ok(("essai".to_owned(), size)));
        assert_eq!(names(), [DOWNLOADED]);
        clean(&folder);
        assert_eq!(names(), [""; 0]);

        // « Annuler » n'attend pas, et ne laisse rien.
        let slow = Fetch::start(FINE, "lent".to_owned(), None, folder.clone());
        while slow.progress().0 < 3 {
            thread::sleep(Duration::from_millis(1));
        }
        assert_eq!(slow.progress().1, None);
        drop(slow);
        for _ in 0..1000 {
            if names().is_empty() {
                break;
            }
            thread::sleep(Duration::from_millis(1));
        }
        fs::remove_dir(folder)
    }

    #[test]
    fn amounts_read_well() {
        assert_eq!(amount((700_000, Some(1_200_000))), "0,7 sur 1,2\u{a0}Mo");
        assert_eq!(amount((700_000, None)), "0,7\u{a0}Mo reçus");
    }
}
