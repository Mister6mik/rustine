//! Déballe une image de Rustine : une archive `cpio` compressée, comme celle que le noyau
//! déballe lui-même au démarrage.

use std::{
    fs::{self, DirBuilder, File, OpenOptions, Permissions},
    io::{self, BufReader, Read},
    os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt, symlink},
    path::{Component, Path, PathBuf},
};

use flate2::bufread::GzDecoder;
use nix::sys::stat::{Mode, SFlag, makedev, mknod};

const HEADER: usize = 110;
const TYPE: u32 = 0o170_000;
/// Taille maximale d'un nom ou de la cible d'un lien.
const NAME_MAX: u32 = 4096;
/// Taille maximale une fois déballée : la mémoire du téléphone est petite.
const UNPACKED_MAX: u64 = 128 << 20;

/// Déballe `image` dans le dossier `root`.
pub fn unpack(image: &[u8], root: &Path) -> io::Result<()> {
    let mut input = BufReader::new(GzDecoder::new(image).take(UNPACKED_MAX));
    loop {
        let mut header = [0; HEADER];
        input.read_exact(&mut header)?;
        let header = Header::parse(&header).ok_or_else(|| wrong("en-tete illisible"))?;
        let name = text(&mut input, header.name_size, HEADER)?;
        let name = name.trim_end_matches('\0');
        if name == "TRAILER!!!" {
            // Lire la fin vérifie la somme de contrôle de la compression.
            io::copy(&mut input, &mut io::sink())?;
            return Ok(());
        }
        let path = inside(root, name).ok_or_else(|| wrong("nom interdit"))?;
        create(&header, &path, &mut input)?;
    }
}

fn create(header: &Header, path: &Path, input: &mut impl Read) -> io::Result<()> {
    let mode = header.mode & 0o7777;
    match SFlag::from_bits_truncate(header.mode & TYPE) {
        SFlag::S_IFDIR => {
            DirBuilder::new().recursive(true).mode(0o755).create(path)?;
            fs::set_permissions(path, Permissions::from_mode(mode))?;
        }
        SFlag::S_IFREG => {
            // Dans ce format, un fichier à deux noms n'a son contenu qu'une fois.
            if header.links > 1 {
                return Err(wrong("lien physique"));
            }
            let mut file = new_file(path)?;
            let size = u64::from(header.size);
            if io::copy(&mut input.take(size), &mut file)? != size {
                return Err(io::ErrorKind::UnexpectedEof.into());
            }
            skip(input, padding(header.size))?;
            file.set_permissions(Permissions::from_mode(mode))?;
        }
        SFlag::S_IFLNK => symlink(text(input, header.size, 0)?, path)?,
        kind @ (SFlag::S_IFCHR | SFlag::S_IFBLK) => {
            let number = makedev(header.major.into(), header.minor.into());
            mknod(path, kind, Mode::from_bits_truncate(mode), number)?;
        }
        _ => return Err(wrong("type de fichier inconnu")),
    }
    Ok(())
}

/// Un fichier qui existe déjà, ou un lien à sa place, est une erreur.
fn new_file(path: &Path) -> io::Result<File> {
    OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)
}

/// Ce qui nous sert dans un en-tête `newc`.
struct Header {
    mode: u32,
    links: u32,
    size: u32,
    major: u32,
    minor: u32,
    name_size: u32,
}

impl Header {
    fn parse(bytes: &[u8; HEADER]) -> Option<Self> {
        let text = std::str::from_utf8(bytes).ok()?;
        let fields = text.strip_prefix("070701")?;
        let field = |at: usize| u32::from_str_radix(fields.get(at * 8..at * 8 + 8)?, 16).ok();
        Some(Self {
            mode: field(1)?,
            links: field(4)?,
            size: field(6)?,
            major: field(9)?,
            minor: field(10)?,
            name_size: field(11)?,
        })
    }
}

/// Lit `size` octets de texte et ce qui les complète. `before` octets les précèdent.
fn text(input: &mut impl Read, size: u32, before: usize) -> io::Result<String> {
    if size > NAME_MAX {
        return Err(wrong("nom trop long"));
    }
    let mut text = String::new();
    input.take(size.into()).read_to_string(&mut text)?;
    let before = u32::try_from(before).map_err(io::Error::other)?;
    skip(input, padding(before + size))?;
    Ok(text)
}

/// Chaque partie est complétée à un multiple de quatre octets.
fn padding(size: u32) -> u64 {
    u64::from(size.wrapping_neg() % 4)
}

fn skip(input: &mut impl Read, count: u64) -> io::Result<()> {
    io::copy(&mut input.take(count), &mut io::sink()).map(|_| ())
}

/// Le chemin de `name` dans `root`, s'il ne peut pas en sortir.
fn inside(root: &Path, name: &str) -> Option<PathBuf> {
    let mut path = root.to_owned();
    for part in Path::new(name).components() {
        match part {
            Component::Normal(part) => path.push(part),
            Component::CurDir => {}
            _ => return None,
        }
    }
    Some(path)
}

fn wrong(reason: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, reason)
}

#[cfg(test)]
mod tests {
    use std::{
        env, fs,
        io::{self, Write},
        os::unix::fs::PermissionsExt,
        path::Path,
        process,
    };

    use flate2::{Compression, write::GzEncoder};

    use super::{inside, unpack};

    fn entry(name: &str, mode: usize, links: usize, data: &[u8]) -> Vec<u8> {
        let fields = [
            0,
            mode,
            0,
            0,
            links,
            0,
            data.len(),
            0,
            0,
            0,
            0,
            name.len() + 1,
            0,
        ]
        .map(|field| format!("{field:08x}"));
        let mut out = format!("070701{}{name}\0", fields.concat()).into_bytes();
        out.resize(out.len().next_multiple_of(4), 0);
        out.extend(data);
        out.resize(out.len().next_multiple_of(4), 0);
        out
    }

    fn image(entries: &[Vec<u8>]) -> io::Result<Vec<u8>> {
        let mut out = GzEncoder::new(Vec::new(), Compression::fast());
        out.write_all(&entries.concat())?;
        out.write_all(&entry("TRAILER!!!", 0, 1, b""))?;
        out.write_all(&[0; 300])?;
        out.finish()
    }

    #[test]
    fn unpacks_an_image_and_refuses_a_bad_one() -> io::Result<()> {
        let root = env::temp_dir().join(format!("rustine-archive-{}", process::id()));
        let fresh = || {
            let _ = fs::remove_dir_all(&root);
            fs::create_dir_all(&root)
        };
        fresh()?;
        let entries = [
            entry(".", 0o40_755, 2, b""),
            entry("bin", 0o40_755, 2, b""),
            entry("bin/outil", 0o100_750, 1, b"abcde"),
            entry("./bin/lien", 0o120_777, 1, b"outil"),
            entry("vide", 0o100_644, 1, b""),
        ];
        let good = image(&entries)?;
        unpack(&good, &root)?;
        assert_eq!(fs::read(root.join("bin/lien"))?, b"abcde");
        let mode = fs::metadata(root.join("bin/outil"))?.permissions().mode();
        assert_eq!(mode & 0o7777, 0o750);
        assert!(root.join("vide").exists());

        for length in [0, 10, good.len() / 2, good.len() - 1] {
            fresh()?;
            let cut = good.get(..length).unwrap_or_default();
            assert!(unpack(cut, &root).is_err(), "coupée à {length}");
        }
        for bad in [
            entry("../dehors", 0o100_644, 1, b"x"),
            entry("double", 0o100_644, 2, b"x"),
            entry("tube", 0o10_644, 1, b""),
            b"n'importe quoi".repeat(20),
        ] {
            fresh()?;
            assert!(unpack(&image(&[bad])?, &root).is_err());
        }
        fs::remove_dir_all(root)
    }

    #[test]
    fn names_stay_inside() {
        let root = Path::new("/r");
        assert_eq!(inside(root, "./a/b").as_deref(), Some(Path::new("/r/a/b")));
        for bad in ["/etc", "a/../../b", ".."] {
            assert_eq!(inside(root, bad), None);
        }
    }
}
