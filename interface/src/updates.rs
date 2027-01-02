//! Les mises à jour de Rustine : chercher, télécharger, puis préparer le prochain démarrage.
//!
//! Un programme sans droits va sur internet. Ici, on lit ce qu'il donne, on vérifie la taille
//! et l'empreinte, et on range l'image à côté des autres. Rien ne s'installe sans un appui :
//! le choix de la version à démarrer n'est écrit qu'à ce moment-là.

use std::{
    ffi::OsStr,
    fmt::Write as _,
    fs::{self, File, OpenOptions},
    io::{self, Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    process::{Child, ChildStdout, Command, Stdio},
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering::Relaxed},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

use appli::protocol::Access;
use nix::sys::statvfs::statvfs;
use sha2::{Digest, Sha256};
use versions::{NUMBER_FILE, Release, State};

use crate::{access::Rights, log::log, process::confine};

/// Ce que cette version apporte, dans son image.
const NEWS_FILE: &str = "/etc/nouveautes";
const PROGRAM: &str = "/sbin/mise-a-jour";
/// Utilisateur de ce programme. Il ne possède aucun fichier.
const USER: u32 = 9000;
/// Mémoire des recherches, dans le dossier des versions.
const MEMORY: &str = "recherche";
/// Temps entre deux recherches, en secondes, et après un échec.
const DAY: i64 = 24 * 3600;
const AGAIN: Duration = Duration::from_secs(3600);
/// Place laissée libre pour le reste du téléphone.
const MARGIN: u64 = 4_000_000;
/// Une annonce plus longue n'en est pas une.
const LONGEST: u64 = 16 << 10;
/// Temps entre deux regards sur un téléchargement.
const GLANCE: Duration = Duration::from_millis(250);

/// Ce qui n'a pas marché.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Problem {
    /// La recherche a échoué.
    Search,
    /// La connexion s'est perdue pendant le téléchargement.
    Cut,
    /// L'image reçue n'est pas la bonne.
    Damaged,
    /// Cette version n'est plus en ligne.
    Gone,
    /// Il manque cette place, en octets.
    NoRoom(u64),
    /// Le téléphone n'a pas pu écrire.
    Disk,
}

/// Où en est la mise à jour.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Stage<'a> {
    UpToDate,
    Available(&'a Release),
    Downloading(&'a Release, u64),
    Ready(&'a Release),
}

/// Ce que les recherches ont appris, gardé d'un démarrage à l'autre.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Memory {
    /// Dernière recherche réussie, en secondes depuis 1970.
    searched_at: Option<i64>,
    /// Dernière version annoncée par un bandeau.
    announced: Option<u32>,
    release: Option<Release>,
}

impl Memory {
    fn parse(text: &str) -> Self {
        let value = |wanted: &str| {
            let mut lines = text.lines().filter_map(|line| line.split_once(' '));
            lines.find_map(|(key, value)| (key == wanted).then_some(value))
        };
        Self {
            searched_at: value("date").and_then(|date| date.parse().ok()),
            announced: value("annoncee").and_then(|number| number.parse().ok()),
            release: Release::parse(text),
        }
    }

    fn to_text(&self) -> String {
        // Écrire dans une chaîne n'échoue pas.
        let mut text = String::new();
        if let Some(date) = self.searched_at {
            let _ = writeln!(text, "date {date}");
        }
        if let Some(number) = self.announced {
            let _ = writeln!(text, "annoncee {number}");
        }
        if let Some(release) = &self.release {
            let _ = write!(text, "{release}");
        }
        text
    }
}

/// Ce que le programme a donné.
#[derive(Debug)]
enum Received {
    Release(Release),
    Image,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Task {
    /// Vrai si l'utilisateur l'a demandée.
    Search(bool),
    Download,
}

/// Le programme en marche, et le fil qui lit ce qu'il donne. Le lâcher arrête tout.
#[derive(Debug)]
struct Work {
    task: Task,
    child: Child,
    reader: Option<JoinHandle<Result<Received, Problem>>>,
    /// Octets de l'image déjà là.
    progress: Arc<AtomicU64>,
}

impl Work {
    fn start(
        task: Task,
        arguments: &[String],
        received: u64,
        read: impl FnOnce(ChildStdout, &AtomicU64) -> Result<Received, Problem> + Send + 'static,
    ) -> io::Result<Self> {
        let errors = OpenOptions::new().write(true).open("/dev/kmsg")?;
        let mut command = Command::new(PROGRAM);
        command
            .args(arguments)
            .env_clear()
            .current_dir("/")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(errors);
        let rights = Rights {
            internet: Access::Allowed,
            ..Rights::default()
        };
        confine(&mut command, USER, rights);
        let mut child = command.spawn()?;
        let progress = Arc::new(AtomicU64::new(received));
        let shared = Arc::clone(&progress);
        let reader = child.stdout.take().map(|out| {
            thread::Builder::new()
                .name("mise-a-jour".into())
                .spawn(move || read(out, &shared))
        });
        let mut work = Self {
            task,
            child,
            reader: None,
            progress,
        };
        // En cas d'erreur, `work` est lâché et le programme s'arrête avec lui.
        work.reader = reader.transpose()?;
        Ok(work)
    }

    /// Le résultat, s'il est arrivé.
    fn answer(&mut self) -> Option<Result<Received, Problem>> {
        let reader = self.reader.take_if(|reader| reader.is_finished())?;
        let answer = reader.join().unwrap_or(Err(Problem::Disk));
        // Sa sortie est fermée : il a fini, ou ne sert plus à rien.
        if answer.is_ok() {
            let _ = self.child.kill();
        }
        let status = self.child.wait().ok().and_then(|status| status.code());
        if status == Some(versions::ABSENT.into()) && answer.is_err() {
            return Some(Err(Problem::Gone));
        }
        Some(answer)
    }
}

impl Drop for Work {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        // Le fil voit la fin du programme. Son fichier est libre quand il s'arrête.
        if let Some(reader) = self.reader.take() {
            let _ = reader.join();
        }
    }
}

/// Les mises à jour, telles que les écrans les voient.
#[derive(Debug, Default)]
pub struct Updates {
    /// Version en marche. Absente hors du téléphone : rien ne se cherche alors.
    running: Option<u32>,
    /// Ce qu'elle apporte.
    news: Vec<String>,
    /// Dossier des versions, une fois `/data` ouverte.
    folder: Option<PathBuf>,
    state: State,
    confirmed: bool,
    memory: Memory,
    work: Option<Work>,
    problem: Option<Problem>,
    /// L'image de la version trouvée : octets déjà reçus, et vrai si elle est entière.
    kept: u64,
    ready: bool,
    retry_at: Option<Instant>,
}

impl Updates {
    /// La version de cette image, sans rien d'autre pour l'instant.
    pub fn new() -> Self {
        let news = fs::read_to_string(NEWS_FILE).unwrap_or_default();
        Self {
            running: versions::number(Path::new(NUMBER_FILE)),
            news: versions::news(news.lines()),
            ..Self::default()
        }
    }

    /// `/data` vient de s'ouvrir.
    pub fn open(&mut self, folder: &Path) {
        if let Err(e) = fs::create_dir_all(folder) {
            log(&format!("mise a jour : {e}"));
            return;
        }
        self.state = State::read(folder);
        let memory = fs::read_to_string(folder.join(MEMORY)).unwrap_or_default();
        self.memory = Memory::parse(&memory);
        self.folder = Some(folder.to_owned());
        if let Some(failed) = self.state.failed {
            // Une image qui ne démarre pas est à télécharger à nouveau.
            let _ = fs::remove_file(folder.join(format!("{failed}.gz")));
        }
        self.clean();
        self.look_at_image();
    }

    pub fn running(&self) -> Option<u32> {
        self.running
    }

    pub fn news(&self) -> &[String] {
        &self.news
    }

    /// Dernière recherche, en secondes depuis 1970.
    pub fn searched_at(&self) -> Option<i64> {
        self.memory.searched_at
    }

    pub fn is_searching(&self) -> bool {
        let task = self.work.as_ref().map(|work| work.task);
        matches!(task, Some(Task::Search(_)))
    }

    pub fn problem(&self) -> Option<Problem> {
        self.problem
    }

    /// Octets déjà reçus d'un téléchargement interrompu.
    pub fn kept(&self) -> u64 {
        self.kept
    }

    /// Oublie ce qui n'a pas marché : l'écran qui le disait est fermé.
    pub fn forget_problem(&mut self) {
        self.problem = None;
    }

    pub fn stage(&self) -> Stage<'_> {
        let Some(release) = self.newer() else {
            return Stage::UpToDate;
        };
        match &self.work {
            _ if self.ready => Stage::Ready(release),
            Some(work) if work.task == Task::Download => {
                Stage::Downloading(release, work.progress.load(Relaxed))
            }
            _ => Stage::Available(release),
        }
    }

    /// Version publiée plus récente que celle qui tourne.
    fn newer(&self) -> Option<&Release> {
        let running = self.running?;
        let release = self.memory.release.as_ref()?;
        (release.number > running).then_some(release)
    }

    /// Vrai si l'utilisateur est revenu de cette version, ou si elle n'a pas démarré.
    pub fn is_skipped(&self, number: u32) -> bool {
        self.state.skipped == Some(number)
    }

    /// Version gardée à laquelle on peut revenir.
    pub fn before(&self) -> Option<u32> {
        let current = self.state.current.as_ref().map(|kept| kept.number);
        if current.is_none() || current != self.running {
            return None;
        }
        let folder = self.folder.as_ref()?;
        let previous = self.state.previous.as_ref();
        if previous.is_some_and(|kept| !folder.join(kept.file()).exists()) {
            return None;
        }
        self.state.before()
    }

    /// Version qui n'a pas démarré. Elle n'est dite qu'une fois.
    pub fn take_failure(&mut self) -> Option<(u32, u32)> {
        let running = self.running?;
        let failed = self.state.failed.take()?;
        self.write_state();
        Some((failed, running))
    }

    /// Version à annoncer par un bandeau. Elle ne l'est qu'une fois.
    pub fn take_announcement(&mut self) -> Option<(u32, u64)> {
        let release = self.newer()?;
        let (number, size) = (release.number, release.size);
        if self.memory.announced == Some(number) || self.is_skipped(number) {
            return None;
        }
        self.memory.announced = Some(number);
        self.save();
        Some((number, size))
    }

    /// Cette version marche : sans cela, l'init reviendrait à la précédente.
    pub fn confirm(&mut self) {
        let Some(running) = self.running else { return };
        if self.confirmed || self.folder.is_none() {
            return;
        }
        self.confirmed = true;
        if self.state.confirm(running) && self.write_state() {
            log(&format!("version {running} confirmee"));
        }
    }

    /// Prochain moment où `tick` est utile.
    pub fn deadline(&self) -> Option<Instant> {
        self.work.as_ref().map(|_| Instant::now() + GLANCE)
    }

    /// À appeler régulièrement : suit le travail en cours, et cherche une fois par jour.
    pub fn tick(&mut self, connected: bool, now: i64) {
        if let Some(mut work) = self.work.take() {
            match work.answer() {
                Some(answer) => self.finish(work.task, answer, now),
                None => self.work = Some(work),
            }
        }
        let recent = |date: i64| (0..DAY).contains(&(now - date));
        let waiting = self.retry_at.is_some_and(|when| when > Instant::now());
        let known = self.memory.searched_at.is_some_and(recent);
        if connected && self.work.is_none() && !waiting && !known {
            self.start_search(false);
        }
    }

    fn finish(&mut self, task: Task, answer: Result<Received, Problem>, now: i64) {
        match (task, answer) {
            (Task::Search(asked), Ok(Received::Release(release))) => {
                log(&format!(
                    "mise a jour : version {} en ligne",
                    release.number
                ));
                if asked {
                    // Elle est déjà sous les yeux de l'utilisateur.
                    self.memory.announced = Some(release.number);
                }
                self.problem = None;
                self.memory.searched_at = Some(now);
                self.memory.release = Some(release);
                self.retry_at = None;
                self.save();
                self.clean();
            }
            (Task::Search(asked), _) => {
                self.retry_at = Instant::now().checked_add(AGAIN);
                if asked {
                    self.problem = Some(Problem::Search);
                }
            }
            (Task::Download, Ok(_)) => log("mise a jour : image recue et verifiee"),
            (Task::Download, Err(problem)) => {
                log(&format!("mise a jour : {problem:?}"));
                self.problem = Some(problem);
            }
        }
        self.look_at_image();
    }

    /// L'utilisateur veut savoir s'il y a une nouvelle version.
    pub fn search(&mut self) {
        self.problem = None;
        if let Some(work) = &mut self.work
            && let Task::Search(asked) = &mut work.task
        {
            *asked = true;
            return;
        }
        self.start_search(true);
    }

    fn start_search(&mut self, asked: bool) {
        if self.work.is_some() || self.folder.is_none() || self.running.is_none() {
            return;
        }
        let work = Work::start(Task::Search(asked), &["annonce".to_owned()], 0, |out, _| {
            let mut text = String::new();
            let read = out.take(LONGEST).read_to_string(&mut text);
            let release = read.ok().and_then(|_| Release::parse(&text));
            release.map(Received::Release).ok_or(Problem::Search)
        });
        match work {
            Ok(work) => self.work = Some(work),
            Err(e) => {
                log(&format!("mise a jour : {e}"));
                self.retry_at = Instant::now().checked_add(AGAIN);
                self.problem = asked.then_some(Problem::Search).or(self.problem);
            }
        }
    }

    /// Télécharge la version trouvée, ou la suite de ce qui est déjà reçu.
    pub fn download(&mut self) {
        self.problem = None;
        let (Some(release), Some(folder)) = (self.newer().cloned(), self.folder.clone()) else {
            return;
        };
        if self.ready {
            return;
        }
        // Une recherche du jour peut attendre.
        if self.is_searching() {
            self.work = None;
        }
        if self.work.is_some() {
            return;
        }
        if let Some(missing) = missing_room(&folder, release.size - self.kept.min(release.size)) {
            self.problem = Some(Problem::NoRoom(missing));
            return;
        }
        let from = self.kept;
        let arguments = [
            "image".to_owned(),
            release.number.to_string(),
            from.to_string(),
            release.size.to_string(),
        ];
        let work = Work::start(Task::Download, &arguments, from, move |out, progress| {
            receive(out, &release, &folder, from, progress)
        });
        match work {
            Ok(work) => self.work = Some(work),
            Err(e) => {
                log(&format!("mise a jour : {e}"));
                self.problem = Some(Problem::Disk);
            }
        }
    }

    /// Arrête le téléchargement. Ce qui est reçu est gardé.
    pub fn cancel(&mut self) {
        self.work = None;
        self.look_at_image();
    }

    /// Choisit l'image reçue pour le prochain démarrage. Renvoie vrai s'il faut redémarrer.
    pub fn install(&mut self) -> bool {
        let Some(release) = self.newer().filter(|_| self.ready) else {
            return false;
        };
        let (number, kept) = (release.number, release.kept());
        let before = self.state.clone();
        self.state.stage(kept);
        if !self.write_state() {
            self.state = before;
            self.problem = Some(Problem::Disk);
            return false;
        }
        log(&format!("mise a jour : version {number} choisie"));
        true
    }

    /// Choisit la version d'avant pour le prochain démarrage. Renvoie vrai s'il faut redémarrer.
    pub fn go_back(&mut self) -> bool {
        if self.before().is_none() {
            return false;
        }
        let state = self.state.clone();
        self.state.go_back();
        if !self.write_state() {
            self.state = state;
            return false;
        }
        log("mise a jour : retour a la version d'avant");
        true
    }

    fn write_state(&self) -> bool {
        let Some(folder) = &self.folder else {
            return false;
        };
        let written = self.state.write(folder);
        if let Err(e) = &written {
            log(&format!("etat des versions : {e}"));
        }
        written.is_ok()
    }

    fn save(&self) {
        if let Some(folder) = &self.folder
            && let Err(e) = versions::write_whole(folder, MEMORY, self.memory.to_text().as_bytes())
        {
            log(&format!("mise a jour : {e}"));
        }
    }

    /// Regarde ce qui est déjà reçu de la version trouvée.
    fn look_at_image(&mut self) {
        (self.kept, self.ready) = (0, false);
        let (Some(release), Some(folder)) = (self.newer(), &self.folder) else {
            return;
        };
        let length = |name: String| fs::metadata(folder.join(name)).map_or(0, |info| info.len());
        let ready = length(release.kept().file()) == release.size;
        let kept = length(partial(release));
        // Trop longue, elle ne peut pas être la bonne.
        (self.ready, self.kept) = (ready, if kept < release.size { kept } else { 0 });
    }

    /// Efface les images qui ne servent plus.
    fn clean(&self) {
        let Some(folder) = &self.folder else { return };
        let wanted = self.newer().map(|release| {
            let names = [release.kept().file(), partial(release)];
            names.map(|name| folder.join(name))
        });
        for entry in fs::read_dir(folder).into_iter().flatten().flatten() {
            let path = entry.path();
            let image = ["gz", "partiel"].map(OsStr::new);
            let name = entry.file_name();
            let useless = path.extension().is_some_and(|end| image.contains(&end))
                && self.state.is_unused(&name.to_string_lossy())
                && !wanted.iter().flatten().any(|kept| *kept == path);
            if useless {
                let _ = fs::remove_file(path);
            }
        }
    }
}

/// Nom de l'image pendant qu'elle arrive. Une autre image du même numéro ne s'y ajoute pas.
fn partial(release: &Release) -> String {
    let hash = versions::hex(&release.hash);
    let short = hash.get(..8).unwrap_or_default();
    format!("{}-{short}.partiel", release.number)
}

/// Place qui manque pour recevoir autant d'octets.
fn missing_room(folder: &Path, size: u64) -> Option<u64> {
    let disk = statvfs(folder).ok()?;
    #[allow(clippy::useless_conversion, reason = "32 bits sur le téléphone")]
    let free = u64::from(disk.blocks_available()) * u64::from(disk.fragment_size());
    let missing = size.saturating_add(MARGIN).saturating_sub(free);
    (missing > 0).then_some(missing)
}

/// Ajoute la suite de l'image aux `from` octets déjà là, et la range si elle est entière et
/// intacte.
fn receive(
    mut out: impl Read,
    release: &Release,
    folder: &Path,
    from: u64,
    progress: &AtomicU64,
) -> Result<Received, Problem> {
    let disk = |e: io::Error| {
        log(&format!("mise a jour : {e}"));
        Problem::Disk
    };
    let path = folder.join(partial(release));
    let mut file = File::options()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(&path)
        .map_err(disk)?;
    file.set_len(from).map_err(disk)?;
    let mut hash = Sha256::new();
    let mut piece = vec![0; 64 << 10];
    loop {
        let length = file.read(&mut piece).map_err(disk)?;
        let Some(read) = piece.get(..length).filter(|read| !read.is_empty()) else {
            break;
        };
        hash.update(read);
    }
    let mut size = file.seek(SeekFrom::End(0)).map_err(disk)?;
    loop {
        let length = match out.read(&mut piece) {
            Ok(length) => length,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(_) => 0,
        };
        let Some(read) = piece.get(..length).filter(|read| !read.is_empty()) else {
            break;
        };
        size += read.len() as u64;
        if size > release.size {
            break;
        }
        file.write_all(read).map_err(disk)?;
        hash.update(read);
        progress.store(size, Relaxed);
    }
    file.sync_all().map_err(disk)?;
    drop(file);
    if size < release.size {
        return Err(Problem::Cut);
    }
    if size > release.size || <[u8; 32]>::from(hash.finalize()) != release.hash {
        let _ = fs::remove_file(&path);
        return Err(Problem::Damaged);
    }
    fs::rename(&path, folder.join(release.kept().file())).map_err(disk)?;
    File::open(folder)
        .and_then(|folder| folder.sync_all())
        .map_err(disk)?;
    Ok(Received::Image)
}

#[cfg(test)]
pub mod tests {
    use std::{env, process};

    use super::*;

    const IMAGE: &[u8] = b"une image de Rustine";

    pub fn release(number: u32) -> Release {
        Release {
            number,
            size: 4_800_000,
            hash: versions::hash(IMAGE),
            news: [
                "L'écran s'allume plus vite.",
                "Le minuteur sonne aussi en veille.",
                "Deux défauts corrigés dans le Wi-Fi.",
            ]
            .map(str::to_owned)
            .into(),
        }
    }

    /// Un téléphone qui tourne avec la 21, sur une base 20, et connaît peut-être la 22.
    pub fn sample(ready: bool, release: Option<Release>, problem: Option<Problem>) -> Updates {
        let mut state = State::default();
        state.stage(versions::Kept {
            number: 21,
            hash: versions::hash(b"21"),
        });
        state.choose(20);
        state.confirm(21);
        Updates {
            running: Some(21),
            news: self::release(21).news,
            folder: Some(env::temp_dir().join("rustine-absent")),
            state,
            memory: Memory {
                searched_at: Some(1_798_790_400),
                announced: None,
                release,
            },
            ready,
            kept: if problem == Some(Problem::Cut) { 9 } else { 0 },
            problem,
            ..Updates::default()
        }
    }

    /// La 22 vient d'échouer.
    pub fn failed() -> Updates {
        let mut updates = sample(false, Some(release(22)), None);
        updates.state.stage(release(22).kept());
        updates.state.give_up();
        updates
    }

    /// Fait comme si un téléchargement était en cours.
    pub fn downloading(mut updates: Updates, received: u64) -> io::Result<Updates> {
        updates.work = Some(Work {
            task: Task::Download,
            child: Command::new("sleep").arg("60").spawn()?,
            reader: None,
            progress: Arc::new(AtomicU64::new(received)),
        });
        Ok(updates)
    }

    fn folder(name: &str) -> io::Result<PathBuf> {
        let folder = env::temp_dir().join(format!("rustine-maj-{name}-{}", process::id()));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(&folder)?;
        Ok(folder)
    }

    fn small(number: u32) -> Release {
        Release {
            size: IMAGE.len() as u64,
            ..release(number)
        }
    }

    fn phone(folder: &Path, running: u32) -> Updates {
        let mut updates = Updates {
            running: Some(running),
            ..Updates::default()
        };
        updates.open(folder);
        updates
    }

    #[test]
    fn an_image_arrives_in_two_times_and_is_checked() -> io::Result<()> {
        let folder = folder("recue")?;
        let mut updates = phone(&folder, 21);
        updates.finish(Task::Search(false), Ok(Received::Release(small(22))), 5000);
        assert_eq!(updates.stage(), Stage::Available(&small(22)));
        assert_eq!(updates.take_announcement(), Some((22, 20)));
        assert_eq!(updates.take_announcement(), None, "une seule fois");

        let progress = AtomicU64::new(0);
        let (start, rest) = IMAGE.split_at(8);
        let cut = receive(start, &small(22), &folder, 0, &progress).err();
        assert_eq!((cut, progress.load(Relaxed)), (Some(Problem::Cut), 8));
        // Un autre démarrage retrouve tout.
        let mut updates = phone(&folder, 21);
        assert_eq!((updates.kept(), updates.ready), (8, false));
        assert_eq!(updates.take_announcement(), None);
        assert!(!updates.install(), "rien à installer");
        assert!(receive(rest, &small(22), &folder, 8, &progress).is_ok());
        let mut updates = phone(&folder, 21);
        assert_eq!(updates.stage(), Stage::Ready(&small(22)));
        assert_eq!(State::read(&folder), State::default(), "rien sans un appui");
        assert!(updates.install());
        let mut state = State::read(&folder);
        assert!(state.trial);
        assert_eq!(state.choose(21), Some(small(22).kept()));
        fs::remove_dir_all(folder)
    }

    #[test]
    fn a_wrong_image_is_never_kept() -> io::Result<()> {
        let folder = folder("abimee")?;
        let progress = AtomicU64::new(0);
        for wrong in [
            &b"une image de rustine"[..],
            &b"une image de Rustine et plus"[..],
        ] {
            let answer = receive(wrong, &small(22), &folder, 0, &progress).err();
            assert_eq!(answer, Some(Problem::Damaged));
            assert_eq!(fs::read_dir(&folder)?.count(), 0);
        }
        fs::remove_dir_all(folder)
    }

    #[test]
    fn going_back_keeps_the_newer_image_but_does_not_offer_it() -> io::Result<()> {
        let folder = folder("retour")?;
        let mut state = State::default();
        state.stage(small(22).kept());
        state.choose(21);
        state.confirm(22);
        state.write(&folder)?;
        let text = Memory {
            release: Some(small(22)),
            ..Memory::default()
        };
        fs::write(folder.join(MEMORY), text.to_text())?;
        fs::write(folder.join("22.gz"), IMAGE)?;
        fs::write(folder.join("19.gz"), IMAGE)?;
        let mut updates = phone(&folder, 22);
        assert_eq!(updates.stage(), Stage::UpToDate);
        assert_eq!(updates.before(), Some(21));
        assert!(!folder.join("19.gz").exists(), "elle ne sert plus");
        assert!(updates.go_back());

        let mut updates = phone(&folder, 21);
        assert_eq!(updates.stage(), Stage::Ready(&small(22)));
        assert!(updates.is_skipped(22));
        assert_eq!(updates.take_announcement(), None);
        assert_eq!((updates.before(), updates.take_failure()), (None, None));
        fs::remove_dir_all(folder)
    }

    #[test]
    fn a_failed_version_is_told_once_and_downloaded_again() -> io::Result<()> {
        let folder = folder("echec")?;
        let mut state = State::default();
        state.stage(small(22).kept());
        state.choose(21);
        state.choose(21);
        state.write(&folder)?;
        let text = Memory {
            release: Some(small(22)),
            ..Memory::default()
        };
        fs::write(folder.join(MEMORY), text.to_text())?;
        fs::write(folder.join("22.gz"), IMAGE)?;
        let mut updates = phone(&folder, 21);
        assert_eq!(updates.stage(), Stage::Available(&small(22)));
        assert_eq!(updates.take_failure(), Some((22, 21)));
        assert_eq!(phone(&folder, 21).take_failure(), None);
        fs::remove_dir_all(folder)
    }

    #[test]
    fn what_a_search_learns_survives_a_round_trip() {
        let memory = Memory {
            searched_at: Some(1_798_790_400),
            announced: Some(21),
            release: Some(release(22)),
        };
        assert_eq!(Memory::parse(&memory.to_text()), memory);
        assert_eq!(Memory::parse("\0date x"), Memory::default());
    }
}
