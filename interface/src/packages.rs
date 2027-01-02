//! Paquets `.rustine` : les trouver, les vérifier et les installer.
//!
//! Un paquet est une archive `tar` de trois fichiers : `appli.toml` (nom et version),
//! `icone.svg` et `appli`, un programme ARM 32 bits statique. Une appli installée est un
//! dossier qui contient ces mêmes fichiers, et dont le nom est son identifiant.

use std::{
    fs::{self, File, OpenOptions},
    io::{self, Read, Write},
    os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt, chown},
    path::{Path, PathBuf},
    time::SystemTime,
};

use appli::icons::Icon;

use crate::log::log;

/// Applis livrées avec Rustine.
pub const SYSTEM: &str = "/applis";
/// Applis installées. Un paquet posé ici est installé aussitôt.
pub const INSTALLED: &str = "/data/applis";
/// Fichiers des applis : un dossier chacune, qu'elle seule peut lire.
const DATA: &str = "/data/donnees";
/// Remplace `DATA` si `/data` est absent : rien n'est alors gardé.
const TEMPORARY: &str = "/tmp/donnees";

const MANIFEST: &str = "appli.toml";
const ICON: &str = "icone.svg";
const PROGRAM: &str = "appli";
/// Taille maximale du programme, et des deux autres fichiers.
const PROGRAM_MAX: u64 = 64 << 20;
const TEXT_MAX: u64 = 64 << 10;
/// Premier numéro d'utilisateur donné à une appli.
const FIRST_USER: u32 = 10_000;
const BLOCK: usize = 512;

/// Une appli installée.
#[derive(Clone, Debug, PartialEq)]
pub struct Package {
    /// Nom du dossier : lettres minuscules, chiffres et tirets.
    pub id: String,
    pub name: String,
    pub version: String,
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
            icon: appli::icons::WEATHER,
            program: Path::new(SYSTEM).join(id).join("appli"),
            modified: None,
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
    let id = id.ok_or_else(|| invalid("nom de dossier incorrect"))?;
    let text = |name: &str| {
        let mut text = String::new();
        let file = File::open(folder.join(name))?;
        file.take(TEXT_MAX).read_to_string(&mut text)?;
        Ok::<_, io::Error>(text)
    };
    let manifest = Manifest::parse(&text(MANIFEST)?)?;
    let icon = Icon::from_svg(&text(ICON)?).ok_or_else(|| invalid("icone illisible"))?;
    let program = folder.join(PROGRAM);
    let info = fs::metadata(&program)?;
    Ok(Package {
        id: id.to_owned(),
        name: manifest.name,
        version: manifest.version,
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

/// Vérifie un paquet, puis le copie dans `folder`. Renvoie l'identifiant de l'appli.
fn install(archive: &Path, folder: &Path) -> io::Result<String> {
    let files = read_archive(File::open(archive)?)?;
    let manifest = Manifest::parse(&files.manifest)?;
    if Icon::from_svg(&files.icon).is_none() {
        return Err(invalid("icone illisible"));
    }
    check_program(&files.program)?;

    // Tout est écrit à côté, puis renommé : une coupure ne laisse pas d'appli à moitié là.
    let temporary = folder.join(".installation");
    let old = folder.join(".ancienne");
    for leftover in [&temporary, &old] {
        if leftover.exists() {
            fs::remove_dir_all(leftover)?;
        }
    }
    fs::create_dir(&temporary)?;
    let write = |name: &str, mode: u32, data: &[u8]| {
        let path = temporary.join(name);
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(mode)
            .open(path)?;
        file.write_all(data)?;
        file.sync_all()
    };
    write(MANIFEST, 0o644, files.manifest.as_bytes())?;
    write(ICON, 0o644, files.icon.as_bytes())?;
    write(PROGRAM, 0o755, &files.program)?;
    let place = folder.join(&manifest.id);
    if place.exists() {
        fs::rename(&place, &old)?;
    }
    fs::rename(&temporary, &place)?;
    File::open(folder)?.sync_all()?;
    let _ = fs::remove_dir_all(&old);
    Ok(manifest.id)
}

/// Refuse un programme que le téléphone ne pourrait pas lancer.
fn check_program(program: &[u8]) -> io::Result<()> {
    let is_elf = program.starts_with(b"\x7fELF\x01\x01");
    if !is_elf || program.get(18..20) != Some(&[40, 0]) {
        return Err(invalid("ce n'est pas un programme ARM 32 bits"));
    }
    match needs_loader(program) {
        Some(false) => Ok(()),
        Some(true) => Err(invalid("le programme doit etre statique")),
        None => Err(invalid("programme abime")),
    }
}

/// Vrai si un programme ELF 32 bits demande un chargeur, que Rustine n'a pas. `None` si son
/// en-tête est abîmé.
fn needs_loader(program: &[u8]) -> Option<bool> {
    const PT_INTERP: [u8; 4] = [3, 0, 0, 0];
    let short = |at: usize| Some(u16::from_le_bytes(*program.get(at..)?.first_chunk()?));
    let table = u32::from_le_bytes(*program.get(28..)?.first_chunk()?);
    let table = program.get(usize::try_from(table).ok()?..)?;
    let (size, count) = (usize::from(short(42)?), usize::from(short(44)?));
    if size < 32 || count == 0 || table.len() < size * count {
        return None;
    }
    let mut segments = table.chunks_exact(size).take(count);
    Some(segments.any(|segment| segment.starts_with(&PT_INTERP)))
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

/// Le fichier `appli.toml`.
#[derive(Debug, PartialEq, Eq)]
struct Manifest {
    id: String,
    name: String,
    version: String,
}

impl Manifest {
    /// Lit les lignes `clé = "valeur"`, le seul sous-ensemble de TOML accepté.
    fn parse(text: &str) -> io::Result<Self> {
        let (mut id, mut name, mut version) = (None, None, None);
        for line in text.lines().map(str::trim) {
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let (key, value) = line
                .split_once('=')
                .and_then(|(key, value)| {
                    let value = value.trim().strip_prefix('"')?.strip_suffix('"')?;
                    let simple = !value.contains(['"', '\\']) && !value.contains(char::is_control);
                    simple.then(|| (key.trim(), value.to_owned()))
                })
                .ok_or_else(|| invalid("appli.toml : ligne incorrecte"))?;
            match key {
                "id" => id = Some(value),
                "nom" => name = Some(value),
                "version" => version = Some(value),
                // Une clé d'une version future ne doit pas bloquer l'appli.
                _ => {}
            }
        }
        let short = |value: &String| (1..=20).contains(&value.chars().count());
        Ok(Self {
            id: id
                .filter(|id| is_valid_id(id))
                .ok_or_else(|| invalid("appli.toml : id absent ou incorrect"))?,
            name: name
                .filter(short)
                .ok_or_else(|| invalid("appli.toml : nom absent ou trop long"))?,
            version: version
                .filter(short)
                .ok_or_else(|| invalid("appli.toml : version absente ou trop longue"))?,
        })
    }
}

/// Un identifiant devient un nom de dossier : ni point, ni barre oblique.
fn is_valid_id(id: &str) -> bool {
    let allowed = |byte: u8| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-';
    (1..=40).contains(&id.len()) && !id.starts_with('-') && id.bytes().all(allowed)
}

/// Les trois fichiers d'un paquet.
#[derive(Debug)]
struct Files {
    manifest: String,
    icon: String,
    program: Vec<u8>,
}

/// Lit une archive `tar`. Tout fichier inattendu la fait refuser.
fn read_archive(mut archive: impl Read) -> io::Result<Files> {
    let (mut manifest, mut icon, mut program) = (None, None, None);
    loop {
        let mut header = [0; BLOCK];
        archive.read_exact(&mut header)?;
        // Un bloc nul marque la fin.
        if header == [0; BLOCK] {
            break;
        }
        let (name, size) = parse_header(&header).ok_or_else(|| invalid("archive abimee"))?;
        let (slot, limit) = match name.strip_prefix("./").unwrap_or(name) {
            MANIFEST => (&mut manifest, TEXT_MAX),
            ICON => (&mut icon, TEXT_MAX),
            PROGRAM => (&mut program, PROGRAM_MAX),
            other => return Err(invalid(&format!("fichier inattendu : {other:?}"))),
        };
        if size > limit || slot.is_some() {
            return Err(invalid("fichier trop gros, ou en double"));
        }
        let mut data = Vec::new();
        archive.by_ref().take(size).read_to_end(&mut data)?;
        let padding = size.next_multiple_of(BLOCK as u64) - size;
        let skipped = io::copy(&mut archive.by_ref().take(padding), &mut io::sink())?;
        if data.len() as u64 != size || skipped != padding {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        *slot = Some(data);
    }
    let missing = || invalid("il manque appli.toml, icone.svg ou appli");
    let text = |data: Option<Vec<u8>>| {
        String::from_utf8(data.ok_or_else(missing)?).map_err(io::Error::other)
    };
    Ok(Files {
        manifest: text(manifest)?,
        icon: text(icon)?,
        program: program.ok_or_else(missing)?,
    })
}

/// Nom et taille d'un fichier ordinaire, si la somme de contrôle est juste.
fn parse_header(header: &[u8; BLOCK]) -> Option<(&str, u64)> {
    let field = |start: usize, length: usize| {
        let bytes = header.get(start..start + length)?;
        str::from_utf8(bytes.split(|byte| *byte == 0).next()?).ok()
    };
    let octal = |start, length| u64::from_str_radix(field(start, length)?.trim(), 8).ok();
    // La somme compte son propre champ comme des espaces.
    let sum: u64 = header
        .iter()
        .enumerate()
        .map(|(index, byte)| {
            let inside = (148..156).contains(&index);
            u64::from(if inside { b' ' } else { *byte })
        })
        .sum();
    let regular = matches!(header.get(156)?, b'0' | 0);
    (octal(148, 8)? == sum && regular).then_some((field(0, 100)?, octal(124, 12)?))
}

fn invalid(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}

#[cfg(test)]
mod tests {
    use std::{env, process};

    use super::*;

    const TOML: &str = "# Essai\nid = \"essai\"\nnom = \"Essai d'appli\"\nversion = \"1\"\n";
    const SVG: &str = r#"<svg><path d="M4 6h16"/></svg>"#;

    fn program() -> Vec<u8> {
        let mut program = b"\x7fELF\x01\x01".to_vec();
        program.resize(18, 0);
        program.extend([40, 0]);
        // Un seul segment, décrit à l'octet 52.
        program.resize(28, 0);
        program.extend([52, 0, 0, 0]);
        program.resize(42, 0);
        program.extend([32, 0, 1, 0]);
        program.resize(52, 0);
        program.extend([1, 0, 0, 0]);
        program.resize(1000, 7);
        program
    }

    #[test]
    fn refuses_programs_the_phone_cannot_start() {
        let refused = |change: &dyn Fn(&mut Vec<u8>)| {
            let mut program = program();
            change(&mut program);
            check_program(&program).is_err()
        };
        assert!(!refused(&|_| {}));
        assert!(refused(&|p| p.truncate(60)), "tronqué");
        assert!(
            refused(&|p| drop(p.splice(18..20, [62, 0]))),
            "autre processeur"
        );
        assert!(
            refused(&|p| drop(p.splice(52..56, [3, 0, 0, 0]))),
            "dynamique"
        );
    }

    fn tar(files: &[(&str, &[u8])]) -> Vec<u8> {
        let mut archive = Vec::new();
        for (name, data) in files {
            let mut header = vec![0; BLOCK];
            header.splice(..name.len(), name.bytes());
            header.splice(124..135, format!("{:011o}", data.len()).into_bytes());
            header.splice(148..156, *b"        ");
            header.splice(156..157, *b"0");
            let sum: u32 = header.iter().map(|byte| u32::from(*byte)).sum();
            header.splice(148..155, format!("{sum:06o}\0").into_bytes());
            archive.extend(header);
            archive.extend(*data);
            archive.resize(archive.len().next_multiple_of(BLOCK), 0);
        }
        archive.resize(archive.len() + 2 * BLOCK, 0);
        archive
    }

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
    fn manifest_needs_a_safe_id() {
        assert!(Manifest::parse(TOML).is_ok());
        for bad in ["", "..", "a/b", "A", "-a", "é", "a b"] {
            let text = TOML.replace("\"essai\"", &format!("\"{bad}\""));
            assert!(Manifest::parse(&text).is_err(), "{bad}");
        }
        for bad in ["id = 3", "[table]", "nom = \"a\\n\"", "id"] {
            assert!(Manifest::parse(&format!("{TOML}{bad}\n")).is_err(), "{bad}");
        }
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
