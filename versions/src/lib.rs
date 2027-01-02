//! Les versions de Rustine rangées dans `/data`, et celle à démarrer.
//!
//! La partition de démarrage contient une première version, la base, que Rustine ne récrit
//! jamais. Les suivantes sont des fichiers, des images du même format. L'init de la base lit
//! [`State`] à chaque démarrage et choisit : une version qui n'a pas fait ses preuves laisse
//! la place à la précédente, et la base prend le relais si rien d'autre ne marche.

use std::{
    fmt::Write as _,
    fs::{self, File},
    io::{self, Read, Write as _},
    path::Path,
};

use sha2::{Digest, Sha256};

pub use release::{Release, news};

mod release;

/// Où sont les versions et leur état.
pub const FOLDER: &str = "/data/rustine";
/// Numéro de la version, dans chaque image.
pub const NUMBER_FILE: &str = "/etc/version";
/// Taille maximale d'une image.
pub const LARGEST: u64 = 64 << 20;
/// Code de sortie du programme qui télécharge, si le serveur n'a pas ce qu'on lui demande.
pub const ABSENT: u8 = 4;
const STATE: &str = "etat";
/// Démarrages permis sans confirmation : une version nouvelle n'a qu'une chance.
const TRIAL_STARTS: u32 = 1;
/// Une version qui marchait peut avoir été éteinte trop tôt, par son utilisateur.
const USUAL_STARTS: u32 = 3;

/// Empreinte SHA-256 d'une image.
pub type Hash = [u8; 32];

/// Une version rangée dans `/data`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Kept {
    /// Son numéro.
    pub number: u32,
    /// Empreinte de son image, vérifiée à chaque démarrage.
    pub hash: Hash,
}

impl Kept {
    /// Nom du fichier de l'image.
    #[must_use]
    pub fn file(&self) -> String {
        format!("{}.gz", self.number)
    }

    /// Lit l'image et vérifie son empreinte.
    ///
    /// # Errors
    ///
    /// Si l'image manque, est illisible ou abîmée.
    pub fn load(&self, folder: &Path) -> io::Result<Vec<u8>> {
        let mut image = Vec::new();
        File::open(folder.join(self.file()))?
            .take(LARGEST)
            .read_to_end(&mut image)?;
        if hash(&image) != self.hash {
            return Err(io::Error::other("image abimee"));
        }
        Ok(image)
    }
}

/// Empreinte d'une image.
#[must_use]
pub fn hash(image: &[u8]) -> Hash {
    Sha256::digest(image).into()
}

/// Écrit une empreinte en hexadécimal.
#[must_use]
pub fn hex(hash: &Hash) -> String {
    hash.iter().fold(String::new(), |mut text, byte| {
        // Écrire dans une chaîne n'échoue pas.
        let _ = write!(text, "{byte:02x}");
        text
    })
}

/// Lit une empreinte en hexadécimal.
#[must_use]
pub fn unhex(text: &str) -> Option<Hash> {
    if text.len() != 64 || !text.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return None;
    }
    let mut hash = Hash::default();
    for (at, byte) in hash.iter_mut().enumerate() {
        *byte = u8::from_str_radix(text.get(2 * at..2 * at + 2)?, 16).ok()?;
    }
    Some(hash)
}

/// Ce qu'il faut savoir pour choisir la version à démarrer.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct State {
    /// La version à démarrer, ou la base.
    pub current: Option<Kept>,
    /// Celle d'avant, ou la base. Sans intérêt si `current` est la base.
    pub previous: Option<Kept>,
    /// Vrai tant que `current` n'a pas fait ses preuves.
    pub trial: bool,
    /// Démarrages de `current` depuis la dernière confirmation.
    pub starts: u32,
    /// Version qui a échoué, tant que l'utilisateur ne le sait pas.
    pub failed: Option<u32>,
    /// Version dont il est revenu, ou qui a échoué : inutile de la proposer à nouveau.
    pub skipped: Option<u32>,
    /// Numéro de la base, noté par elle : une autre version ne peut pas le lire.
    pub base: Option<u32>,
}

impl State {
    /// Choisit la version à démarrer, `None` pour la base, et compte ce démarrage.
    ///
    /// L'état est à écrire AVANT de démarrer la version, sinon elle aurait toutes les chances.
    pub fn choose(&mut self, base: u32) -> Option<Kept> {
        self.base = Some(base);
        if self
            .current
            .as_ref()
            .is_some_and(|kept| kept.number <= base)
        {
            // Une base plus récente a été écrite par câble.
            self.current = None;
            self.settle();
        }
        let most = if self.trial {
            TRIAL_STARTS
        } else {
            USUAL_STARTS
        };
        if self.starts >= most {
            if self.trial {
                self.give_up();
            } else {
                // La base, cette fois seulement.
                self.starts = 0;
                return None;
            }
        }
        let chosen = self.current.clone()?;
        self.starts += 1;
        Some(chosen)
    }

    /// La version actuelle ne marche pas : revient à la précédente.
    pub fn give_up(&mut self) {
        let failed = self.current.take().map(|kept| kept.number);
        self.failed = failed;
        self.skipped = failed;
        self.current = self.previous.take();
        self.settle();
    }

    /// Revient à la version précédente, à la demande de l'utilisateur.
    pub fn go_back(&mut self) {
        self.skipped = self.current.take().map(|kept| kept.number);
        self.current = self.previous.take();
        self.settle();
    }

    /// Numéro de la version à laquelle [`State::go_back`] mènerait.
    #[must_use]
    pub fn before(&self) -> Option<u32> {
        self.current.as_ref()?;
        let kept = self.previous.as_ref().map(|kept| kept.number);
        kept.or(self.base)
    }

    /// Prépare une nouvelle version, pour le prochain démarrage.
    pub fn stage(&mut self, kept: Kept) {
        // La même version, retéléchargée, ne doit pas devenir sa propre remplaçante.
        if self.current.as_ref().map(|old| old.number) != Some(kept.number) {
            self.previous = self.current.take();
        }
        self.current = Some(kept);
        self.trial = true;
        self.starts = 0;
        self.failed = None;
        self.skipped = None;
    }

    /// La version `running` a fait ses preuves. Renvoie `true` si l'état a changé.
    pub fn confirm(&mut self, running: u32) -> bool {
        let same = self
            .current
            .as_ref()
            .is_some_and(|kept| kept.number == running);
        if !same || (!self.trial && self.starts == 0) {
            return false;
        }
        self.settle();
        true
    }

    fn settle(&mut self) {
        self.trial = false;
        self.starts = 0;
        if self.current.is_none() {
            self.previous = None;
        }
    }

    /// Lit l'état. Un fichier absent ou abîmé mène à la base.
    #[must_use]
    pub fn read(folder: &Path) -> Self {
        fs::read_to_string(folder.join(STATE)).map_or_default(|text| Self::parse(&text))
    }

    fn parse(text: &str) -> Self {
        let mut state = Self::default();
        for line in text.lines() {
            let mut words = line.split_ascii_whitespace();
            let Some(key) = words.next() else { continue };
            let number = words.next().and_then(|word| word.parse::<u32>().ok());
            let kept = number
                .zip(words.next().and_then(unhex))
                .map(|(number, hash)| Kept { number, hash });
            match key {
                "actuelle" => state.current = kept,
                "avant" => state.previous = kept,
                "essai" => state.trial = true,
                "demarrages" => state.starts = number.unwrap_or_default(),
                "echec" => state.failed = number,
                "ecartee" => state.skipped = number,
                "base" => state.base = number,
                // Écrit par une version future.
                _ => {}
            }
        }
        state
    }

    /// Enregistre l'état. Une coupure laisse l'ancien ou le nouveau, jamais un mélange.
    ///
    /// # Errors
    ///
    /// Si l'état n'a pas pu être écrit sur la mémoire du téléphone.
    pub fn write(&self, folder: &Path) -> io::Result<()> {
        write_whole(folder, STATE, self.to_string().as_bytes())
    }

    /// Vrai si l'image de ce nom ne sert plus.
    #[must_use]
    pub fn is_unused(&self, file: &str) -> bool {
        file != STATE
            && ![&self.current, &self.previous]
                .into_iter()
                .flatten()
                .any(|kept| kept.file() == file)
    }
}

impl std::fmt::Display for State {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        for (key, kept) in [("actuelle", &self.current), ("avant", &self.previous)] {
            if let Some(kept) = kept {
                writeln!(f, "{key} {} {}", kept.number, hex(&kept.hash))?;
            }
        }
        if self.trial {
            writeln!(f, "essai")?;
        }
        writeln!(f, "demarrages {}", self.starts)?;
        for (key, number) in [
            ("echec", self.failed),
            ("ecartee", self.skipped),
            ("base", self.base),
        ] {
            if let Some(number) = number {
                writeln!(f, "{key} {number}")?;
            }
        }
        Ok(())
    }
}

/// Écrit un fichier en entier ou pas du tout, et attend qu'il soit sur la mémoire.
///
/// # Errors
///
/// Si une étape échoue. Le fichier d'avant est alors toujours là.
pub fn write_whole(folder: &Path, name: &str, data: &[u8]) -> io::Result<()> {
    let draft = folder.join(format!("{name}.nouveau"));
    let mut file = File::create(&draft)?;
    file.write_all(data)?;
    file.sync_all()?;
    drop(file);
    fs::rename(&draft, folder.join(name))?;
    // Le nouveau nom, lui aussi, doit être enregistré.
    File::open(folder)?.sync_all()
}

/// Numéro écrit dans un fichier [`NUMBER_FILE`].
#[must_use]
pub fn number(file: &Path) -> Option<u32> {
    fs::read_to_string(file).ok()?.trim().parse().ok()
}

#[cfg(test)]
mod tests {
    use std::{env, fs, io, process};

    use super::{Kept, State, hash, hex, number, unhex, write_whole};

    fn kept(number: u32) -> Kept {
        Kept {
            number,
            hash: hash(&number.to_le_bytes()),
        }
    }

    /// Un téléphone qui tourne avec la version 21, rangée dans `/data`, sur une base 20.
    fn running_21() -> State {
        let mut state = State::default();
        state.stage(kept(21));
        assert_eq!(state.choose(20), Some(kept(21)));
        assert!(state.confirm(21));
        state
    }

    #[test]
    fn a_confirmed_version_starts_every_time() {
        let mut state = running_21();
        for _ in 0..10 {
            assert_eq!(state.choose(20), Some(kept(21)));
            assert!(state.confirm(21));
            assert!(!state.confirm(21), "rien de nouveau à écrire");
        }
    }

    #[test]
    fn a_new_version_has_one_chance() {
        let mut state = running_21();
        state.stage(kept(22));
        assert_eq!(state.choose(20), Some(kept(22)));
        // Elle n'a rien confirmé.
        assert_eq!(state.choose(20), Some(kept(21)));
        assert_eq!((state.failed, state.skipped), (Some(22), Some(22)));
        assert!(!state.confirm(22));
        assert!(state.confirm(21));
        assert_eq!(state.choose(20), Some(kept(21)));
    }

    #[test]
    fn the_base_takes_over_when_nothing_else_works() {
        let mut state = State::default();
        state.stage(kept(21));
        assert_eq!(state.choose(20), Some(kept(21)));
        assert_eq!(state.choose(20), None);
        assert_eq!((state.failed, &state.current), (Some(21), &None));

        // Une version qui marchait et ne démarre plus.
        let mut state = running_21();
        let starts: Vec<_> = (0..5).map(|_| state.choose(20).is_some()).collect();
        assert_eq!(starts, [true, true, true, false, true]);
    }

    #[test]
    fn a_damaged_image_gives_way_to_the_one_before() {
        let mut state = running_21();
        state.stage(kept(22));
        assert_eq!(state.choose(20), Some(kept(22)));
        state.give_up();
        assert_eq!(state.choose(20), Some(kept(21)));
        state.give_up();
        assert_eq!(state.choose(20), None);
    }

    #[test]
    fn a_newer_base_wins() {
        let mut state = running_21();
        state.stage(kept(22));
        assert_eq!(state.clone().choose(21), Some(kept(22)));
        assert_eq!(state.choose(22), None);
        let fresh = State {
            base: Some(22),
            ..State::default()
        };
        assert_eq!(state, fresh);
    }

    #[test]
    fn going_back_is_possible_down_to_the_base() {
        let mut state = running_21();
        state.stage(kept(22));
        state.choose(20);
        state.confirm(22);
        assert_eq!(state.before(), Some(21));
        state.go_back();
        assert_eq!(state.before(), Some(20), "la base");
        assert_eq!(state.choose(20), Some(kept(21)));
        assert_eq!((state.failed, state.skipped), (None, Some(22)));
        state.go_back();
        assert_eq!(state.choose(20), None);
    }

    #[test]
    fn staging_twice_keeps_the_version_before() {
        let mut state = running_21();
        state.stage(kept(22));
        state.stage(kept(22));
        assert_eq!(state.previous, Some(kept(21)));
        assert!(!state.is_unused("21.gz") && !state.is_unused("22.gz"));
        assert!(!state.is_unused("etat") && state.is_unused("20.gz"));
    }

    #[test]
    fn keeps_its_state_between_two_starts() -> io::Result<()> {
        let folder = env::temp_dir().join(format!("rustine-versions-{}", process::id()));
        fs::create_dir_all(&folder)?;
        assert_eq!(State::read(&folder), State::default());
        let mut state = running_21();
        state.stage(kept(22));
        state.choose(20);
        state.failed = Some(19);
        state.skipped = Some(18);
        state.write(&folder)?;
        assert_eq!(State::read(&folder), state);

        let good = Kept {
            number: 7,
            hash: hash(b"image"),
        };
        write_whole(&folder, &good.file(), b"image")?;
        assert_eq!(good.load(&folder)?, b"image");
        write_whole(&folder, &good.file(), b"imagf")?;
        assert!(good.load(&folder).is_err());
        write_whole(&folder, "version", b"22\n")?;
        assert_eq!(number(&folder.join("version")), Some(22));
        fs::remove_dir_all(folder)
    }

    #[test]
    fn a_damaged_state_leads_to_the_base() {
        for text in [
            "",
            "actuelle",
            "actuelle 21",
            "actuelle 21 abc",
            "actuelle -1 00",
            "\0\0\0",
        ] {
            assert_eq!(State::parse(text).choose(20), None, "{text:?}");
        }
        let text = format!("futur 3 4\nactuelle 21 {}\n", hex(&kept(21).hash));
        assert_eq!(State::parse(&text).current, Some(kept(21)));
        assert_eq!(unhex(&"é".repeat(32)), None);
    }
}
