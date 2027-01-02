//! Paquets `.rustine` : les trouver, les vérifier et les installer.
//!
//! La crate `paquet` lit l'archive. Une appli installée est un dossier qui contient ses trois
//! fichiers, et dont le nom est son identifiant.

use std::{
    fs::{self, File, OpenOptions},
    io::{self, Read, Write},
    os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt, chown},
    path::{Path, PathBuf},
    time::SystemTime,
};

use appli::{
    file,
    icons::Icon,
    protocol::{DOWNLOADED, STORE},
};
use nix::libc;
use paquet::{
    ICON, LARGEST, MANIFEST, Manifest, PROGRAM, Package as Archive, Sharing, TEXT_MAX, is_valid_id,
};

use crate::log::log;

/// Applis livrées avec Rustine.
pub const SYSTEM: &str = "/applis";
/// Applis installées. Un paquet posé ici est installé aussitôt.
pub const INSTALLED: &str = "/data/applis";
/// Fichiers des applis : un dossier chacune, qu'elle seule peut lire.
pub const DATA: &str = "/data/donnees";
/// Remplace `DATA` si `/data` est absent : rien n'est alors gardé.
const TEMPORARY: &str = "/tmp/donnees";

/// Dans le dossier d'une appli : d'où elle vient, ou rien si le paquet a été posé à la main.
const ORIGIN: &str = "origine";
/// Premier numéro d'utilisateur donné à une appli.
const FIRST_USER: u32 = 10_000;

/// Une appli installée.
#[derive(Clone, Debug, PartialEq)]
pub struct Package {
    /// Nom du dossier : lettres minuscules, chiffres et tirets.
    pub id: String,
    pub name: String,
    pub version: String,
    /// D'où elle vient : une adresse, ou rien.
    pub origin: String,
    /// Vrai si elle peut demander internet.
    pub internet: bool,
    /// Ce qu'elle peut faire des fichiers reçus, une fois d'accord.
    pub files: Sharing,
    /// Vrai si elle peut demander le micro.
    pub microphone: bool,
    /// La famille que son auteur lui donne, comme il l'écrit.
    pub family: String,
    pub icon: Icon,
    pub program: PathBuf,
    /// Date du programme : elle change quand l'appli est remplacée.
    modified: Option<SystemTime>,
}

impl Package {
    /// Vrai si l'appli est livrée avec Rustine, dans l'image que personne d'autre ne modifie.
    pub fn is_system(&self) -> bool {
        self.program.starts_with(SYSTEM)
    }
}

#[cfg(test)]
impl Package {
    /// Un paquet inventé, livré avec Rustine, sans fichiers.
    pub fn invented(id: &str, name: &str) -> Self {
        Self {
            id: id.to_owned(),
            name: name.to_owned(),
            version: "1".to_owned(),
            origin: String::new(),
            internet: true,
            files: Sharing::Read,
            microphone: true,
            family: String::new(),
            icon: appli::icons::WEATHER,
            program: Path::new(SYSTEM).join(id).join("appli"),
            modified: None,
        }
    }

    /// Une appli du dépôt, avec sa vraie icône et sa vraie famille.
    pub fn from_sources(id: &str) -> Option<Self> {
        let folder = Path::new("../applis").join(id);
        let text = |name| fs::read_to_string(folder.join(name)).ok();
        let manifest = Manifest::parse(&text(MANIFEST)?).ok()?;
        Some(Self {
            family: manifest.family,
            icon: Icon::from_svg(&text(ICON)?)?,
            ..Self::invented(id, &manifest.name)
        })
    }

    /// Un paquet inventé, installé depuis cette origine.
    pub fn installed(id: &str, name: &str, origin: &str) -> Self {
        Self {
            origin: origin.to_owned(),
            program: Path::new(INSTALLED).join(id).join("appli"),
            ..Self::invented(id, name)
        }
    }
}

/// Applis d'un dossier, par ordre alphabétique d'identifiant.
pub fn list(folder: &Path) -> Vec<Package> {
    let mut packages: Vec<_> = entries(folder)
        .filter(|path| path.is_dir())
        .filter_map(|path| match open(&path) {
            Ok(package) => Some(package),
            Err(e) => {
                log(&format!("appli {} : {e}", path.display()));
                None
            }
        })
        .collect();
    packages.sort_by(|a, b| a.id.cmp(&b.id));
    packages
}

/// Contenu d'un dossier, sans les noms cachés.
fn entries(folder: &Path) -> impl Iterator<Item = PathBuf> {
    let visible = |path: &PathBuf| {
        let name = path.file_name().unwrap_or_default();
        !name.as_encoded_bytes().starts_with(b".")
    };
    fs::read_dir(folder)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .filter(visible)
}

/// Ce qui change quand une appli est ajoutée ou retirée : bien plus rapide que `list`.
pub fn stamp(folder: &Path) -> Vec<(PathBuf, Option<SystemTime>)> {
    let mut stamp: Vec<_> = entries(folder)
        .map(|path| {
            let modified = fs::metadata(&path).and_then(|info| info.modified()).ok();
            (path, modified)
        })
        .collect();
    stamp.sort();
    stamp
}

/// Lit une appli installée.
fn open(folder: &Path) -> io::Result<Package> {
    let id = folder.file_name().and_then(|name| name.to_str());
    let id = id.filter(|id| is_valid_id(id));
    let id = id.ok_or_else(|| io::Error::other("nom de dossier incorrect"))?;
    let text = |name: &str| {
        let mut text = String::new();
        let file = File::open(folder.join(name))?;
        file.take(TEXT_MAX).read_to_string(&mut text)?;
        Ok::<_, io::Error>(text)
    };
    let manifest = Manifest::parse(&text(MANIFEST)?)?;
    let icon = Icon::from_svg(&text(ICON)?).ok_or_else(|| io::Error::other("icone illisible"))?;
    let program = folder.join(PROGRAM);
    let info = fs::metadata(&program)?;
    Ok(Package {
        id: id.to_owned(),
        name: manifest.name,
        version: manifest.version,
        origin: text(ORIGIN).unwrap_or_default(),
        internet: manifest.internet,
        files: manifest.files,
        microphone: manifest.microphone,
        family: manifest.family,
        icon,
        program,
        modified: info.modified().ok(),
    })
}

/// Installe les paquets posés dans `folder`. Un paquet refusé est renommé en `.refuse`, et son
/// nom est renvoyé.
pub fn install_waiting(folder: &Path) -> Vec<String> {
    let mut refused = Vec::new();
    let waiting = entries(folder).filter(|path| path.extension().is_some_and(|e| e == "rustine"));
    for path in waiting {
        // Une copie en cours n'est pas encore lisible en entier : on attend qu'elle cesse.
        if !is_settled(&path) {
            continue;
        }
        let done = match install(&path, folder) {
            Ok(id) => {
                log(&format!("appli {id} installee"));
                fs::remove_file(&path)
            }
            Err(e) => {
                log(&format!("paquet {} refuse : {e}", path.display()));
                let name = path.file_stem().unwrap_or_default();
                refused.push(name.to_string_lossy().into_owned());
                fs::rename(&path, path.with_extension("refuse"))
            }
        };
        if let Err(e) = done {
            log(&format!("paquet {} : {e}", path.display()));
        }
    }
    refused
}

/// Vrai si le fichier n'a pas changé depuis deux secondes.
fn is_settled(path: &Path) -> bool {
    let modified = fs::metadata(path).and_then(|info| info.modified());
    // Une date dans le futur, après un réglage de l'heure, ne doit pas bloquer.
    modified.is_ok_and(|time| time.elapsed().map_or(true, |age| age.as_secs() >= 2))
}

/// Lit un paquet, puis le copie dans `folder`. Renvoie l'identifiant de l'appli.
fn install(archive: &Path, folder: &Path) -> io::Result<String> {
    let package = Archive::read(File::open(archive)?)?;
    write_in(&package, "", folder)?;
    Ok(package.manifest.id)
}

/// Copie un paquet vérifié dans `folder`, et note d'où il vient.
///
/// Tout est écrit à côté, puis renommé : une coupure ne laisse pas d'appli à moitié là.
pub fn write_in(package: &Archive, origin: &str, folder: &Path) -> io::Result<()> {
    let temporary = folder.join(".installation");
    let old = folder.join(".ancienne");
    for leftover in [&temporary, &old] {
        erase(leftover)?;
    }
    fs::create_dir_all(&temporary)?;
    let origin = (ORIGIN, 0o644, origin.as_bytes());
    for (name, mode, data) in package.files().into_iter().chain([origin]) {
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(mode)
            .open(temporary.join(name))?;
        file.write_all(data)?;
        file.sync_all()?;
    }
    let place = folder.join(&package.manifest.id);
    if place.exists() {
        fs::rename(&place, &old)?;
    }
    fs::rename(&temporary, &place)?;
    File::open(folder)?.sync_all()?;
    let _ = fs::remove_dir_all(&old);
    Ok(())
}

/// Lit le paquet qu'une appli a téléchargé dans son dossier, avec ce qu'elle dit de son origine.
///
/// L'appli pourrait y mettre un lien ou un tube : seul un vrai fichier est lu.
pub fn downloaded(folder: &Path) -> io::Result<Archive> {
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(folder.join(DOWNLOADED))?;
    if !file.metadata()?.is_file() {
        return Err(io::Error::other("ce n'est pas un fichier"));
    }
    Archive::read(file.take(LARGEST))
}

/// Retire une appli installée de `folder`. Ses fichiers, dans `data`, partent aussi, ou sont
/// gardés pour son retour.
pub fn remove(package: &Package, keep: bool, folder: &Path, data: &Path) -> io::Result<()> {
    let id = &package.id;
    if !is_valid_id(id) {
        return Err(io::Error::other("identifiant incorrect"));
    }
    if keep {
        file::replace(&owner(id, data), package.origin.as_bytes())?;
    }
    // Renommée d'abord : à moitié effacée, elle ne doit plus se lancer.
    let old = folder.join(".ancienne");
    erase(&old)?;
    fs::rename(folder.join(id), &old)?;
    erase(&old)?;
    if keep { Ok(()) } else { erase(&data.join(id)) }
}

/// Une appli arrive : elle retrouve les fichiers qu'elle avait laissés. Ceux d'une autre, qui
/// avait le même identifiant, sont effacés.
pub fn claim_data(id: &str, origin: &str, data: &Path) -> io::Result<()> {
    let note = owner(id, data);
    let mine = match fs::read_to_string(&note) {
        Ok(owner) => owner == origin,
        // Des fichiers sans note viennent d'une appli que Rustine livrait avant le magasin.
        Err(_) => origin == STORE,
    };
    if !mine {
        erase(&data.join(id))?;
    }
    match fs::remove_file(note) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

/// Note qui dit à qui sont des fichiers gardés : l'origine de l'appli retirée.
fn owner(id: &str, data: &Path) -> PathBuf {
    data.join(format!(".{id}.origine"))
}

/// Efface un dossier, s'il existe.
fn erase(folder: &Path) -> io::Result<()> {
    match fs::remove_dir_all(folder) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

/// Place prise par les fichiers d'une appli, en octets.
pub fn weight(id: &str, data: &Path) -> u64 {
    // Une appli peut ranger ses fichiers sans fin : au-delà, le total n'est plus exact.
    let mut left = 2000_u32;
    let mut folders = vec![data.join(id)];
    let mut total = 0_u64;
    while let Some(folder) = folders.pop() {
        for entry in fs::read_dir(folder).into_iter().flatten().flatten() {
            left = left.saturating_sub(1);
            if left == 0 {
                return total;
            }
            // Ni l'un ni l'autre ne suit un lien.
            if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
                folders.push(entry.path());
            } else if let Ok(info) = entry.metadata() {
                total = total.saturating_add(info.len());
            }
        }
    }
    total
}

/// Dossier des fichiers d'une appli, et son numéro d'utilisateur.
pub fn data_folder(id: &str) -> io::Result<(PathBuf, u32)> {
    let root = if data_is_mounted() { DATA } else { TEMPORARY };
    data_folder_in(Path::new(root), id)
}

fn data_folder_in(root: &Path, id: &str) -> io::Result<(PathBuf, u32)> {
    let folder = root.join(id);
    if let Ok(info) = fs::metadata(&folder)
        && info.uid() >= FIRST_USER
    {
        return Ok((folder, info.uid()));
    }
    fs::create_dir_all(&folder)?;
    fs::set_permissions(&folder, fs::Permissions::from_mode(0o700))?;
    let users = entries(root).filter_map(|path| Some(fs::metadata(path).ok()?.uid()));
    let user = users
        .filter(|user| *user >= FIRST_USER)
        .max()
        .map_or(FIRST_USER, |last| last.saturating_add(1));
    chown(&folder, Some(user), Some(user))?;
    Ok((folder, user))
}

/// Vrai si une partition est montée sur `/data`.
pub fn data_is_mounted() -> bool {
    fs::read_to_string("/proc/mounts").is_ok_and(|mounts| {
        mounts
            .lines()
            .any(|line| line.split(' ').nth(1) == Some("/data"))
    })
}

#[cfg(test)]
mod tests {
    use std::{env, process};

    use paquet::samples::{SVG, TOML, program, tar};

    use super::*;

    #[test]
    fn installs_replaces_and_refuses_packages() -> io::Result<()> {
        let folder = env::temp_dir().join(format!("rustine-paquets-{}", process::id()));
        fs::create_dir_all(&folder)?;
        let put = |name: &str, data: &[u8]| {
            let path = folder.join(name);
            fs::write(&path, data)?;
            File::options()
                .write(true)
                .open(&path)?
                .set_modified(SystemTime::UNIX_EPOCH)
        };
        let program = program();
        let good = [
            (MANIFEST, TOML.as_bytes()),
            (ICON, SVG.as_bytes()),
            ("./appli", &program),
        ];
        put("a.rustine", &tar(&good))?;
        install_waiting(&folder);
        let found = list(&folder);
        let names: Vec<_> = found.iter().map(|p| (p.id.as_str(), &*p.name)).collect();
        assert_eq!(names, [("essai", "Essai d'appli")]);
        assert_eq!(fs::read(folder.join("essai/appli"))?, program);
        let mode = fs::metadata(folder.join("essai/appli"))?.permissions();
        assert_eq!(mode.mode() & 0o111, 0o111);
        assert!(!folder.join("a.rustine").exists());

        let newer = TOML.replace("\"1\"", "\"2\"");
        let [_, icon, appli] = good;
        put(
            "b.rustine",
            &tar(&[(MANIFEST, newer.as_bytes()), icon, appli]),
        )?;
        install_waiting(&folder);
        let versions: Vec<_> = list(&folder).into_iter().map(|p| p.version).collect();
        assert_eq!(versions, ["2"]);

        let whole = tar(&good);
        let mut damaged = whole.clone();
        damaged.splice(0..1, *b"z");
        for (name, data) in [
            ("vide", Vec::new()),
            ("coupe", whole.get(..1600).unwrap_or_default().to_vec()),
            ("abime", damaged),
            ("chemin", tar(&[("../init", b"x")])),
            ("incomplet", tar(&[icon])),
            ("double", tar(&[icon, icon])),
            (
                "programme",
                tar(&[(MANIFEST, TOML.as_bytes()), icon, (PROGRAM, b"#!/bin/sh")]),
            ),
        ] {
            put(&format!("{name}.rustine"), &data)?;
            install_waiting(&folder);
            assert!(folder.join(format!("{name}.refuse")).exists(), "{name}");
        }
        assert_eq!(list(&folder).len(), 1);
        fs::remove_dir_all(folder)
    }

    #[test]
    fn each_app_keeps_its_own_user() -> io::Result<()> {
        // `chown` demande d'être root.
        if !nix::unistd::geteuid().is_root() {
            return Ok(());
        }
        let root = env::temp_dir().join(format!("rustine-donnees-{}", process::id()));
        let user = |id| Ok::<_, io::Error>(data_folder_in(&root, id)?.1);
        assert_eq!(
            (user("a")?, user("b")?, user("a")?),
            (10_000, 10_001, 10_000)
        );
        fs::remove_dir_all(root)
    }
}
