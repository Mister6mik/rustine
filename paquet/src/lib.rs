//! Paquets `.rustine` : les lire et les vérifier.
//!
//! Un paquet est une archive `tar` de trois fichiers : `appli.toml` (nom et version),
//! `icone.svg` et `appli`, un programme ARM 32 bits statique.

use std::io::{self, Read};

use appli::icons::Icon;

/// Nom et version de l'appli, dans son paquet et dans son dossier.
pub const MANIFEST: &str = "appli.toml";
/// Son icône.
pub const ICON: &str = "icone.svg";
/// Son programme.
pub const PROGRAM: &str = "appli";
/// Taille maximale du programme.
pub const PROGRAM_MAX: u64 = 64 << 20;
/// Taille maximale des deux autres fichiers.
pub const TEXT_MAX: u64 = 64 << 10;
/// Taille maximale d'un paquet : ses fichiers, et une marge pour les en-têtes.
pub const LARGEST: u64 = PROGRAM_MAX + 2 * TEXT_MAX + (16 << 10);
const BLOCK: usize = 512;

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

/// Le fichier `appli.toml`.
#[derive(Debug, PartialEq, Eq)]
pub struct Manifest {
    /// Identifiant : lettres minuscules, chiffres et tirets.
    pub id: String,
    /// Nom affiché.
    pub name: String,
    /// Version, comme l'auteur l'écrit.
    pub version: String,
    /// Vrai si l'appli demandera internet. Sinon, elle ne pourra pas le demander.
    pub internet: bool,
    /// Ce qu'elle fera des fichiers reçus. Sans rien dire, elle ne pourra pas les demander.
    pub files: Sharing,
    /// Vrai si l'appli demandera à écouter le micro. Sinon, elle ne pourra pas le demander.
    pub microphone: bool,
    /// Où la ranger parmi les autres, comme l'auteur l'écrit. Peut être vide.
    pub family: String,
}

/// Ce qu'une appli fait des fichiers reçus par le téléphone.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Sharing {
    /// Rien.
    #[default]
    Nothing,
    /// `fichiers = "lire"`.
    Read,
    /// `fichiers = "ecrire"`. Réservé aux applis livrées avec Rustine : une autre ne fera que
    /// les lire.
    Write,
}

impl Manifest {
    /// Lit les lignes `clé = "valeur"`, le seul sous-ensemble de TOML accepté.
    ///
    /// # Errors
    ///
    /// Si une ligne est incorrecte, ou s'il manque l'identifiant, le nom ou la version.
    pub fn parse(text: &str) -> io::Result<Self> {
        let (mut id, mut name, mut version) = (None, None, None);
        let (mut internet, mut files, mut microphone) = (false, Sharing::Nothing, false);
        let mut family = String::new();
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
                "internet" => internet = value == "oui",
                "micro" => microphone = value == "oui",
                "famille" => family = value,
                "fichiers" => {
                    files = match value.as_str() {
                        "lire" => Sharing::Read,
                        "ecrire" => Sharing::Write,
                        _ => Sharing::Nothing,
                    }
                }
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
            internet,
            files,
            microphone,
            family,
        })
    }
}

/// Un identifiant devient un nom de dossier : ni point, ni barre oblique.
#[must_use]
pub fn is_valid_id(id: &str) -> bool {
    let allowed = |byte: u8| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-';
    (1..=40).contains(&id.len()) && !id.starts_with('-') && id.bytes().all(allowed)
}

/// Domaine d'une adresse `https`, pour dire chez qui elle mène. `None` si l'adresse est
/// incorrecte, ou si elle pourrait tromper : `https://rustine.example@ailleurs.example/`.
#[must_use]
pub fn host(address: &str) -> Option<&str> {
    let rest = address.strip_prefix("https://")?;
    let clean = rest.bytes().all(|byte| byte.is_ascii_graphic());
    let host = rest.split(['/', '?', '#', '\\']).next()?;
    let allowed = |byte: u8| byte.is_ascii_alphanumeric() || b"-.:".contains(&byte);
    (clean && !host.is_empty() && host.bytes().all(allowed)).then_some(host)
}

/// Un paquet lu en entier et vérifié.
#[derive(Debug)]
pub struct Package {
    /// Ce que dit `appli.toml`.
    pub manifest: Manifest,
    /// Son icône.
    pub icon: Icon,
    files: Files,
}

impl Package {
    /// Lit et vérifie une archive.
    ///
    /// # Errors
    ///
    /// Si l'archive est abîmée, contient autre chose que les trois fichiers attendus, ou si le
    /// téléphone ne pourrait pas lancer son programme.
    pub fn read(archive: impl Read) -> io::Result<Self> {
        let files = read_archive(archive)?;
        let manifest = Manifest::parse(&files.manifest)?;
        let icon = Icon::from_svg(&files.icon).ok_or_else(|| invalid("icone illisible"))?;
        check_program(&files.program)?;
        Ok(Self {
            manifest,
            icon,
            files,
        })
    }

    /// Ses fichiers : nom, droits et contenu.
    #[must_use]
    pub fn files(&self) -> [(&'static str, u32, &[u8]); 3] {
        [
            (MANIFEST, 0o644, self.files.manifest.as_bytes()),
            (ICON, 0o644, self.files.icon.as_bytes()),
            (PROGRAM, 0o755, &self.files.program),
        ]
    }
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

/// De quoi fabriquer des paquets dans les essais.
#[cfg(any(test, feature = "essais"))]
pub mod samples {
    use super::BLOCK;

    /// Pour les essais.
    pub const TOML: &str = "# Essai\nid = \"essai\"\nnom = \"Essai d'appli\"\nversion = \"1\"\n";
    /// Pour les essais.
    pub const SVG: &str = r#"<svg><path d="M4 6h16"/></svg>"#;

    /// Pour les essais.
    #[must_use]
    pub fn program() -> Vec<u8> {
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

    /// Pour les essais.
    #[must_use]
    pub fn tar(files: &[(&str, &[u8])]) -> Vec<u8> {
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
}

#[cfg(test)]
mod tests {
    use super::{samples::*, *};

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
        let online = |line: &str| Manifest::parse(&format!("{TOML}{line}")).map(|m| m.internet);
        assert!(matches!(online(""), Ok(false)));
        assert!(matches!(online("internet = \"oui\""), Ok(true)));
        let files = |line: &str| Manifest::parse(&format!("{TOML}{line}")).map(|m| m.files);
        assert!(matches!(files(""), Ok(Sharing::Nothing)));
        assert!(matches!(files("fichiers = \"lire\""), Ok(Sharing::Read)));
        assert!(matches!(files("fichiers = \"ecrire\""), Ok(Sharing::Write)));
    }

    #[test]
    fn an_address_says_whose_it_is() {
        assert_eq!(host("https://example.org/a@b"), Some("example.org"));
        assert_eq!(host("https://example.org:8443"), Some("example.org:8443"));
        for bad in [
            "http://example.org/a",
            "example.org",
            "https://",
            "https:///a",
            "https://rustine.example@ailleurs.example/",
            "https://ex\u{430}mple.org/",
            "https://example.org/\n",
        ] {
            assert_eq!(host(bad), None, "{bad}");
        }
    }
}
