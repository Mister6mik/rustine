//! Sert à la puce les fichiers qu'elle demande : ses réglages, qu'elle ne sait pas garder seule.
//!
//! Chaque demande a un numéro, des éléments, et une réponse dont le premier élément est un
//! résultat : un numéro de fichier ou zéro si tout va bien, un [`Failure`] sinon.

use std::{
    fs::{self, File, Metadata, OpenOptions},
    io::{self, Read, Seek, SeekFrom, Write},
    os::unix::fs::{MetadataExt, OpenOptionsExt},
    path::{Path, PathBuf},
};

use nix::{fcntl::OFlag, sys::statvfs::statvfs};

use crate::{
    drives::{self, Drive, Place},
    failure::Failure,
    wire::{Request, word},
};

/// Fichiers ouverts en même temps, au plus.
const OPEN_MAX: usize = 128;
/// Aucun réglage n'approche cette taille.
const FILE_MAX: u64 = 64 << 20;
/// Octets rendus par une lecture, au plus.
const READ_MAX: u32 = 0x4000;

const READ_ONLY: u32 = 0x100;
const FOLDER_TOO: u32 = 0x800;
const CREATE: u32 = 0x1_0000;
const CREATE_EMPTY: u32 = 0x2_0000;

const IS_READ_ONLY: u8 = 0x01;
const IS_FOLDER: u8 = 0x10;
const IS_FILE: u8 = 0x20;

/// Un fichier ouvert, ou une recherche en cours.
#[derive(Debug)]
enum Open {
    File(File, Access),
    Search(Search),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Access {
    Read,
    Write,
}

#[derive(Debug)]
struct Search {
    found: Vec<PathBuf>,
    drive: Drive,
}

/// Les fichiers vus par la puce.
#[derive(Debug)]
pub struct Files {
    drives: Vec<Drive>,
    open: Vec<Option<Open>>,
}

type Answer = Vec<Vec<u8>>;

/// Les éléments d'une demande.
struct Given<'a>(&'a [Vec<u8>]);

impl Given<'_> {
    fn bytes(&self, at: usize) -> Result<&[u8], Failure> {
        self.0.get(at).map(Vec::as_slice).ok_or(Failure::Parameter)
    }

    fn number(&self, at: usize) -> Result<u32, Failure> {
        word(self.bytes(at)?, 0).ok_or(Failure::Parameter)
    }

    fn name(&self, at: usize) -> Result<String, Failure> {
        drives::text(self.bytes(at)?)
    }
}

impl Files {
    pub fn new(drives: Vec<Drive>) -> Self {
        Self {
            drives,
            open: Vec::new(),
        }
    }

    /// Répond à une demande.
    pub fn answer(&mut self, request: &Request) -> Answer {
        let Some(elements) = &request.elements else {
            return vec![code(Failure::Parameter.code())];
        };
        let given = Given(elements);
        match request.operation {
            // Ces réponses ont plusieurs éléments, même en cas d'échec.
            0x1003 => match self.read(&given) {
                Ok(data) => vec![code(0), count(data.len()), data],
                Err(e) => vec![code(e.code()), count(0), Vec::new()],
            },
            0x1004 => with_number(self.write(&given)),
            0x1009 => with_number(self.size(&given)),
            0x100e => with_data(self.disk(), 84),
            0x1012 => found(self.search(&given)),
            0x1013 => found(self.search_on(&given)),
            0x1022 => self.read_at_once(&given),
            0x1023 | 0x1025 => with_data(self.times(request.operation, &given), 24),
            _ => {
                let result = self.simple(request.operation, &given);
                vec![code(result.unwrap_or_else(Failure::code))]
            }
        }
    }

    /// Les demandes dont la réponse tient dans un nombre.
    fn simple(&mut self, operation: u32, given: &Given) -> Result<i32, Failure> {
        let done = |result: io::Result<()>| result.map(|()| 0).map_err(Failure::from);
        match operation {
            0x1001 | 0x1011 => self.open(given),
            0x1002 => self.seek(given),
            0x1005 | 0x1014 => self.close(given),
            0x1006 => {
                self.open.clear();
                Ok(0)
            }
            0x1007 => done(fs::create_dir(self.to_write(given, 0)?)),
            0x1008 => done(fs::remove_dir(self.to_write(given, 0)?)),
            0x100b => {
                let (from, to) = (self.to_write(given, 0)?, self.to_write(given, 1)?);
                done(fs::rename(from, to))
            }
            0x100d => {
                let entries = fs::read_dir(self.find(given, 0)?.path)?.count();
                Ok(i32::try_from(entries).unwrap_or(i32::MAX))
            }
            0x100f => done(fs::remove_file(self.to_write(given, 0)?)),
            0x1010 => {
                let place = self.find(given, 0)?;
                let info = fs::symlink_metadata(&place.path)?;
                Ok(i32::from(attributes(&info, &place.drive)))
            }
            0x1017 if given.0.is_empty() => Ok(0),
            0x1017 | 0x1018 => {
                let path = self.to_write(given, 0)?;
                done(if path.is_dir() {
                    fs::remove_dir_all(path)
                } else {
                    fs::remove_file(path)
                })
            }
            // Questions sur les lecteurs, aux réponses toujours pareilles.
            0x1015 | 0x1019 | 0x101c => Ok(0),
            0x1016 => Ok(1),
            0x101a => Ok(i32::from(b'Z')),
            0x101b => Ok(4096),
            _ => Err(Failure::Unsupported),
        }
    }

    fn find(&self, given: &Given, at: usize) -> Result<Place, Failure> {
        drives::find(&self.drives, &given.name(at)?)
    }

    fn to_write(&self, given: &Given, at: usize) -> Result<PathBuf, Failure> {
        Ok(self.find(given, at).and_then(Place::into_writable)?.path)
    }

    /// Range un fichier ouvert et lui donne un numéro. Zéro n'en est pas un.
    fn keep(&mut self, open: Open) -> Result<i32, Failure> {
        let free = self.open.iter().position(Option::is_none);
        let at = free.unwrap_or(self.open.len());
        if at >= OPEN_MAX {
            return Err(Failure::TooManyFiles);
        }
        if let Some(slot) = self.open.get_mut(at) {
            *slot = Some(open);
        } else {
            self.open.push(Some(open));
        }
        i32::try_from(at + 1).map_err(|_| Failure::TooManyFiles)
    }

    fn slot(&mut self, given: &Given) -> Result<&mut Option<Open>, Failure> {
        let number = usize::try_from(given.number(0)?).map_err(|_| Failure::BadHandle)?;
        let at = number.checked_sub(1).ok_or(Failure::BadHandle)?;
        self.open.get_mut(at).ok_or(Failure::BadHandle)
    }

    fn file(&mut self, given: &Given) -> Result<(&mut File, Access), Failure> {
        match self.slot(given)? {
            Some(Open::File(file, access)) => Ok((file, *access)),
            _ => Err(Failure::BadHandle),
        }
    }

    fn open(&mut self, given: &Given) -> Result<i32, Failure> {
        let flags = given.number(1)?;
        let place = self.find(given, 0)?;
        if place.path.is_dir() && flags & FOLDER_TOO == 0 {
            return Err(Failure::NotFound);
        }
        let (file, access) = open(&place, flags)?;
        self.keep(Open::File(file, access))
    }

    fn close(&mut self, given: &Given) -> Result<i32, Failure> {
        match self.slot(given)?.take() {
            Some(Open::File(file, Access::Write)) => file.sync_all()?,
            Some(_) => {}
            None => return Err(Failure::BadHandle),
        }
        Ok(0)
    }

    fn seek(&mut self, given: &Given) -> Result<i32, Failure> {
        let place = position(given.number(1)?, given.number(2)?)?;
        let (file, _) = self.file(given)?;
        let at = file.seek(place)?;
        i32::try_from(at).map_err(|_| Failure::Parameter)
    }

    fn read(&mut self, given: &Given) -> Result<Vec<u8>, Failure> {
        let length = given.number(1)?;
        let (file, _) = self.file(given)?;
        Ok(read_some(file, length)?)
    }

    fn write(&mut self, given: &Given) -> Result<u32, Failure> {
        let (data, length) = (given.bytes(1)?, given.number(2)?);
        let length = usize::try_from(length).map_err(|_| Failure::Parameter)?;
        let data = data.get(..length).unwrap_or(data);
        let (file, access) = self.file(given)?;
        if access != Access::Write {
            return Err(Failure::Denied);
        }
        if file.stream_position()?.saturating_add(data.len() as u64) > FILE_MAX {
            return Err(Failure::Full);
        }
        file.write_all(data)?;
        u32::try_from(data.len()).map_err(|_| Failure::Parameter)
    }

    fn size(&mut self, given: &Given) -> Result<u32, Failure> {
        let (file, _) = self.file(given)?;
        Ok(size_of(&file.metadata()?))
    }

    /// Place libre, avec les seules informations que la puce regarde.
    fn disk(&self) -> Result<Vec<u8>, Failure> {
        let root = self.drives.first().ok_or(Failure::Denied)?;
        let disk = statvfs(&root.root).map_err(io::Error::from)?;
        let number = |value| u32::try_from(value).unwrap_or(u32::MAX);
        // Certaines cibles comptent ici en 32 bits, d'autres en 64.
        #[allow(clippy::useless_conversion)]
        let (block, blocks) = (u64::from(disk.block_size()), u64::from(disk.blocks()));
        let mut data = vec![0; 48];
        for value in [512, number(block >> 9), number(blocks), 0, 512] {
            data.extend(value.to_le_bytes());
        }
        data.resize(84, 0);
        Ok(data)
    }

    fn times(&mut self, operation: u32, given: &Given) -> Result<Vec<u8>, Failure> {
        let info = if operation == 0x1023 {
            self.file(given)?.0.metadata()?
        } else {
            fs::symlink_metadata(self.find(given, 0)?.path)?
        };
        let times = [info.mtime(), info.atime(), info.ctime()];
        Ok(times.iter().flat_map(|time| time.to_le_bytes()).collect())
    }

    /// Cherche des fichiers. Renvoie le numéro de la recherche et le premier trouvé.
    fn search(&mut self, given: &Given) -> Result<(i32, Vec<u8>, Vec<u8>), Failure> {
        let byte = |at| {
            given
                .bytes(at)
                .map(|b| b.first().copied().unwrap_or_default())
        };
        let (wanted, mask) = (byte(1)?, byte(2)?);
        let longest = given.number(3)?;
        let name = given.name(0)?;
        let (folder, pattern) = name.rsplit_once(['\\', '/']).ok_or(Failure::BadName)?;
        let place = drives::find(&self.drives, folder)?;
        let entries = fs::read_dir(&place.path).map_err(|e| match Failure::from(e) {
            Failure::NotFound => Failure::NoFolder,
            e => e,
        })?;
        let mut names: Vec<_> = entries
            .flatten()
            .filter(|entry| matches(pattern, &entry.file_name().to_string_lossy()))
            .filter(|entry| {
                let info = entry.metadata().ok();
                let found = info.map(|info| attributes(&info, &place.drive));
                found.is_some_and(|found| found & mask == wanted & mask)
            })
            .map(|entry| entry.path())
            .collect();
        // Le dernier est pris d'abord.
        names.sort_by(|a, b| b.cmp(a));
        let mut search = Search {
            found: names,
            drive: place.drive,
        };
        let (entry, name) = search.next(longest)?;
        Ok((self.keep(Open::Search(search))?, entry, name))
    }

    fn search_on(&mut self, given: &Given) -> Result<(i32, Vec<u8>, Vec<u8>), Failure> {
        let longest = given.number(1)?;
        let Some(Open::Search(search)) = self.slot(given)? else {
            return Err(Failure::BadHandle);
        };
        let (entry, name) = search.next(longest)?;
        Ok((0, entry, name))
    }

    /// Ouvre, mesure, lit et ferme en une seule demande.
    fn read_at_once(&self, given: &Given) -> Answer {
        let mut progress = Progress::default();
        let result = self.read_steps(given, &mut progress);
        let error = result.err().map_or(0, Failure::code);
        let mut state = progress.done.to_le_bytes().to_vec();
        state.extend(error.to_le_bytes());
        vec![
            state,
            progress.size.to_le_bytes().to_vec(),
            count(progress.data.len()),
            progress.data,
        ]
    }

    fn read_steps(&self, given: &Given, progress: &mut Progress) -> Result<(), Failure> {
        const OPENED: u32 = 1;
        const MEASURED: u32 = 2;
        const MOVED: u32 = 4;
        const READ: u32 = 8;
        const CLOSED: u32 = 16;
        let wish = given.bytes(1)?;
        let wish = |at| word(wish, at).unwrap_or_default();
        let steps = wish(0);
        if steps & OPENED == 0 {
            return Err(Failure::Parameter);
        }
        let flags = wish(12);
        let reading = if flags & (CREATE | CREATE_EMPTY) == 0 {
            READ_ONLY
        } else {
            0
        };
        let (mut file, _) = open(&self.find(given, 0)?, flags | reading)?;
        progress.done |= OPENED;
        if steps & MEASURED != 0 {
            progress.size = size_of(&file.metadata()?);
            progress.done |= MEASURED;
        }
        if steps & MOVED != 0 {
            file.seek(position(wish(20), wish(24))?)?;
            progress.done |= MOVED;
        }
        if steps & READ != 0 {
            progress.data = read_some(&mut file, wish(32))?;
            progress.done |= READ;
        }
        progress.done |= steps & CLOSED;
        Ok(())
    }
}

/// Jusqu'où est allée une lecture en une seule demande.
#[derive(Debug, Default)]
struct Progress {
    done: u32,
    size: u32,
    data: Vec<u8>,
}

impl Search {
    /// Le fichier suivant : sa fiche, puis son nom entier.
    fn next(&mut self, longest: u32) -> Result<(Vec<u8>, Vec<u8>), Failure> {
        while let Some(path) = self.found.pop() {
            // Il a pu disparaître depuis.
            let Ok(info) = fs::symlink_metadata(&path) else {
                continue;
            };
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            let longest = usize::try_from(longest).unwrap_or_default().clamp(1, 260);
            let units = name.encode_utf16().take(longest - 1).chain([0]);
            let whole = units.flat_map(u16::to_le_bytes).collect();
            return Ok((card(&name, &info, &self.drive), whole));
        }
        Err(Failure::NoMoreFiles)
    }
}

fn open(place: &Place, flags: u32) -> Result<(File, Access), Failure> {
    let create = flags & (CREATE | CREATE_EMPTY) != 0;
    let access = if place.drive.writable && !place.path.is_dir() && flags & READ_ONLY == 0 {
        Access::Write
    } else if create {
        return Err(Failure::Denied);
    } else {
        // La puce demande souvent à écrire sans en avoir besoin.
        Access::Read
    };
    let file = OpenOptions::new()
        .read(true)
        .write(access == Access::Write)
        .create(create)
        .truncate(flags & CREATE_EMPTY != 0)
        .mode(0o600)
        .custom_flags(OFlag::O_NOFOLLOW.bits() | OFlag::O_NONBLOCK.bits())
        .open(&place.path)?;
    Ok((file, access))
}

fn read_some(file: &mut File, length: u32) -> io::Result<Vec<u8>> {
    let mut data = Vec::new();
    file.take(u64::from(length.min(READ_MAX)))
        .read_to_end(&mut data)?;
    Ok(data)
}

/// Déplacement demandé, depuis le début, la position ou la fin.
fn position(offset: u32, from: u32) -> Result<SeekFrom, Failure> {
    let offset = i64::from(offset.cast_signed());
    match from {
        0 => u64::try_from(offset)
            .map(SeekFrom::Start)
            .map_err(|_| Failure::Parameter),
        1 => Ok(SeekFrom::Current(offset)),
        2 => Ok(SeekFrom::End(offset)),
        _ => Err(Failure::Parameter),
    }
}

fn attributes(info: &Metadata, drive: &Drive) -> u8 {
    let kind = if info.is_dir() { IS_FOLDER } else { IS_FILE };
    kind | if drive.writable { 0 } else { IS_READ_ONLY }
}

fn size_of(info: &Metadata) -> u32 {
    if info.is_dir() {
        return 0;
    }
    u32::try_from(info.len()).unwrap_or(u32::MAX)
}

/// Compare un nom à un modèle avec `*` et `?`, sans regarder les majuscules.
fn matches(pattern: &str, name: &str) -> bool {
    if pattern == "*.*" {
        return true;
    }
    let lower = |text: &str| text.to_lowercase().chars().collect::<Vec<_>>();
    let (pattern, name) = (lower(pattern), lower(name));
    let (mut p, mut n) = (0, 0);
    // Dernière étoile, et ce qu'elle couvre déjà.
    let mut star: Option<(usize, usize)> = None;
    while let Some(letter) = name.get(n) {
        match pattern.get(p) {
            Some('*') => {
                star = Some((p, n));
                p += 1;
            }
            Some(wanted) if *wanted == '?' || wanted == letter => {
                p += 1;
                n += 1;
            }
            _ => {
                let Some((at, covered)) = star else {
                    return false;
                };
                star = Some((at, covered + 1));
                p = at + 1;
                n = covered + 1;
            }
        }
    }
    pattern.iter().skip(p).all(|letter| *letter == '*')
}

/// La fiche d'un fichier, au format des disquettes : 52 octets.
fn card(name: &str, info: &Metadata, drive: &Drive) -> Vec<u8> {
    let (stem, extension) = match name.rsplit_once('.') {
        Some((stem, extension)) if !stem.is_empty() => (stem, extension),
        _ => (name, ""),
    };
    let short = |text: &str, length: usize| -> Vec<u8> {
        let letters = text.bytes().map(|b| b.to_ascii_uppercase());
        letters
            .chain(std::iter::repeat(b' '))
            .take(length)
            .collect()
    };
    let date = disk_date(info.mtime());
    let day = date >> 16;
    let mut card = short(stem, 8);
    card.extend(short(extension, 3));
    card.extend([attributes(info, drive), 0, 0]);
    card.extend(date.to_le_bytes());
    card.extend(day.to_le_bytes().iter().take(2));
    card.extend([0; 2]);
    card.extend(date.to_le_bytes());
    card.extend([0; 2]);
    card.extend(size_of(info).to_le_bytes());
    for value in [0, 0, 0, u32::from(drive.letter), 0] {
        card.extend(value.to_le_bytes());
    }
    card
}

/// Date et heure au format des disquettes, qui commence en 1980.
fn disk_date(seconds: i64) -> u32 {
    const FIRST: u32 = 1 << 21 | 1 << 16;
    let Ok(seconds) = u64::try_from(seconds) else {
        return FIRST;
    };
    let (mut days, time) = (seconds / 86400, seconds % 86400);
    // Années comptées depuis le 1er mars de l'an 0 : le 29 février tombe à la fin.
    days += 719_468;
    let (era, day) = (days / 146_097, days % 146_097);
    let year = (day - day / 1460 + day / 36_524 - day / 146_096) / 365;
    let day = day - (365 * year + year / 4 - year / 100);
    let month = (5 * day + 2) / 153;
    let day = day - (153 * month + 2) / 5 + 1;
    let (month, next) = if month < 10 {
        (month + 3, 0)
    } else {
        (month - 9, 1)
    };
    let Some(year) = (era * 400 + year + next).checked_sub(1980) else {
        return FIRST;
    };
    let date = year.min(127) << 25 | month << 21 | day << 16;
    let time = ((time / 3600) << 11) | ((time / 60 % 60) << 5) | (time % 60 / 2);
    u32::try_from(date | time).unwrap_or(FIRST)
}

fn code(value: i32) -> Vec<u8> {
    value.to_le_bytes().to_vec()
}

fn count(length: usize) -> Vec<u8> {
    u32::try_from(length)
        .unwrap_or(u32::MAX)
        .to_le_bytes()
        .to_vec()
}

fn with_number(result: Result<u32, Failure>) -> Answer {
    let number = result.unwrap_or_default();
    vec![
        code(result.err().map_or(0, Failure::code)),
        number.to_le_bytes().to_vec(),
    ]
}

fn with_data(result: Result<Vec<u8>, Failure>, length: usize) -> Answer {
    match result {
        Ok(data) => vec![code(0), data],
        Err(e) => vec![code(e.code()), vec![0; length]],
    }
}

fn found(result: Result<(i32, Vec<u8>, Vec<u8>), Failure>) -> Answer {
    match result {
        Ok((number, card, name)) => vec![code(number), card, name],
        Err(e) => vec![code(e.code()), vec![0; 52], Vec::new()],
    }
}

/// Le nom du fichier d'une demande, pour le récit : jamais son contenu.
pub fn name_of(request: &Request) -> Option<String> {
    let name = drives::text(request.elements.as_ref()?.first()?).ok()?;
    let is_path = name.get(1..2) == Some(":");
    let plain = |c: char| if c.is_ascii_graphic() { c } else { '?' };
    is_path.then(|| {
        let path: String = name.chars().map(plain).collect();
        Path::new(&path).display().to_string()
    })
}

#[cfg(test)]
pub mod tests {
    use std::{env, process};

    use super::*;
    use crate::wire::{Assembler, tests as chip};

    /// Dossier d'essai, effacé à la fin.
    pub struct Folder(pub PathBuf);

    impl Folder {
        pub fn new(name: &str) -> io::Result<Self> {
            let path = env::temp_dir().join(format!("rustine-modem-{name}-{}", process::id()));
            fs::create_dir_all(&path)?;
            Ok(Self(path))
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    pub fn utf16(text: &str) -> Vec<u8> {
        let units = text.encode_utf16().chain([0]);
        units.flat_map(u16::to_le_bytes).collect()
    }

    struct Bench {
        files: Files,
        folder: Folder,
    }

    impl Bench {
        fn new(name: &str) -> io::Result<Self> {
            let folder = Folder::new(name)?;
            fs::create_dir(folder.0.join("copie"))?;
            fs::create_dir(folder.0.join("fabricant"))?;
            fs::write(folder.0.join("fabricant/modem.img"), "code")?;
            let drive = |letter, name: &str, writable| Drive {
                letter,
                root: folder.0.join(name),
                writable,
            };
            let drives = vec![drive('Z', "copie", true), drive('W', "fabricant", false)];
            Ok(Self {
                files: Files::new(drives),
                folder,
            })
        }

        /// Pose une question comme la puce, et relit la réponse comme elle.
        fn ask(&mut self, operation: u32, elements: &[&[u8]]) -> Vec<Vec<u8>> {
            let mut assembler = Assembler::default();
            let frames = chip::ask(operation, elements);
            let request = frames.iter().find_map(|frame| assembler.push(frame));
            let Some(request) = request else {
                return Vec::new();
            };
            let frames = request.answer(&self.files.answer(&request));
            let (number, answer) = chip::read(&frames).unwrap_or_default();
            assert_eq!(number, operation | 0xffff_0000);
            answer
        }

        fn number(&mut self, operation: u32, elements: &[&[u8]]) -> i32 {
            result(&self.ask(operation, elements))
        }
    }

    fn result(answer: &[Vec<u8>]) -> i32 {
        let first = answer.first().and_then(|first| word(first, 0));
        first.map_or(i32::MAX, u32::cast_signed)
    }

    fn n(value: u32) -> [u8; 4] {
        value.to_le_bytes()
    }

    #[test]
    fn a_setting_is_written_then_read_back() -> io::Result<()> {
        let mut bench = Bench::new("reglage")?;
        let path = utf16(r"Z:\NVRAM\MP0B_001");
        assert_eq!(bench.number(0x1001, &[&path, &n(READ_ONLY)]), -9);
        assert_eq!(bench.number(0x1007, &[&utf16(r"Z:\NVRAM")]), 0);
        assert_eq!(bench.number(0x1001, &[&path, &n(CREATE)]), 1);
        let long: Vec<u8> = (0..=255).cycle().take(10_000).collect();
        let answer = bench.ask(0x1004, &[&n(1), &long, &n(10_000)]);
        assert_eq!(answer, [n(0), n(10_000)]);
        assert_eq!(bench.number(0x1002, &[&n(1), &n(9_990), &n(0)]), 9_990);
        let answer = bench.ask(0x1003, &[&n(1), &n(100)]);
        assert_eq!(answer.get(2).map(Vec::as_slice), long.get(9_990..));
        assert_eq!(bench.ask(0x1009, &[&n(1)]), [n(0), n(10_000)]);
        assert_eq!(bench.number(0x1005, &[&n(1)]), 0);
        assert_eq!(bench.number(0x1005, &[&n(1)]), -10);
        assert_eq!(fs::read(bench.folder.0.join("copie/NVRAM/MP0B_001"))?, long);
        // Son numéro resservira.
        assert_eq!(bench.number(0x1001, &[&path, &n(READ_ONLY)]), 1);
        assert_eq!(
            bench.ask(0x1004, &[&n(1), b"x", &n(1)]),
            [n((-16_i32).cast_unsigned()), n(0)]
        );
        assert_eq!(bench.number(0x1010, &[&path]), 0x20);
        assert_eq!(bench.ask(0x1023, &[&n(1)]).get(1).map(Vec::len), Some(24));
        Ok(())
    }

    #[test]
    fn the_maker_files_cannot_change() -> io::Result<()> {
        let mut bench = Bench::new("fabricant")?;
        let path = utf16(r"W:\modem.img");
        // Demander à écrire n'empêche pas de lire.
        assert_eq!(bench.number(0x1001, &[&path, &n(0)]), 1);
        assert_eq!(result(&bench.ask(0x1004, &[&n(1), b"x", &n(1)])), -16);
        assert_eq!(bench.number(0x1001, &[&path, &n(CREATE_EMPTY)]), -16);
        assert_eq!(bench.number(0x100f, &[&path]), -16);
        assert_eq!(bench.number(0x1017, &[&utf16("W:")]), -16);
        assert_eq!(bench.number(0x1017, &[&utf16("Z:")]), -16);
        assert_eq!(bench.number(0x100b, &[&path, &utf16(r"Z:\x")]), -16);
        assert_eq!(bench.number(0x1010, &[&path]), 0x21);
        assert_eq!(
            fs::read(bench.folder.0.join("fabricant/modem.img"))?,
            b"code"
        );
        Ok(())
    }

    #[test]
    fn a_search_lists_matching_files() -> io::Result<()> {
        let mut bench = Bench::new("recherche")?;
        for name in ["a_1.bin", "A_2.BIN", "autre.txt"] {
            fs::write(bench.folder.0.join("copie").join(name), "abc")?;
        }
        fs::create_dir(bench.folder.0.join("copie/a_dossier.bin"))?;
        let folder = &[IS_FOLDER];
        let answer = bench.ask(0x1012, &[&utf16(r"Z:\a_*.bin"), &[0], folder, &n(260)]);
        let (number, names) = (n(result(&answer).cast_unsigned()), answer.get(2).cloned());
        assert_eq!(number, n(1));
        assert_eq!(names, Some(utf16("A_2.BIN")));
        let card = answer.get(1).cloned().unwrap_or_default();
        assert_eq!(card.len(), 52);
        assert!(card.starts_with(b"A_2     BIN\x20"));
        assert_eq!(word(&card, 28), Some(3));
        let next = bench.ask(0x1013, &[&number, &n(4)]);
        assert_eq!(next.get(2), Some(&utf16("a_1")));
        assert_eq!(bench.number(0x1013, &[&number, &n(260)]), -6);
        assert_eq!(bench.number(0x1014, &[&number]), 0);
        let nowhere = utf16(r"Z:\rien\*");
        assert_eq!(bench.number(0x1012, &[&nowhere, &[0], &[0], &n(260)]), -19);
        assert_eq!(bench.number(0x100d, &[&utf16("Z:")]), 4);
        Ok(())
    }

    #[test]
    fn a_file_is_read_at_once() -> io::Result<()> {
        let mut bench = Bench::new("dun-coup")?;
        let wish = |steps, offset, length| -> Vec<u8> {
            let words = [steps, 0, 0, READ_ONLY, 0, offset, 0, 0, length, 0];
            words.iter().flat_map(|word| n(*word)).collect()
        };
        let path = utf16(r"W:\modem.img");
        let answer = bench.ask(0x1022, &[&path, &wish(31, 1, 50)]);
        let expected: [&[u8]; 4] = [&[31, 0, 0, 0, 0, 0, 0, 0], &n(4), &n(3), b"ode"];
        assert_eq!(answer, expected);
        let answer = bench.ask(0x1022, &[&utf16(r"W:\rien"), &wish(31, 0, 50)]);
        assert_eq!(answer.first().and_then(|a| word(a, 0)), Some(0));
        assert_eq!(
            answer.first().and_then(|a| word(a, 4)),
            Some((-9_i32).cast_unsigned())
        );
        Ok(())
    }

    #[test]
    fn strange_requests_get_an_error() -> io::Result<()> {
        let mut bench = Bench::new("etrange")?;
        assert_eq!(bench.number(0x1001, &[]), -2);
        assert_eq!(bench.number(0x1003, &[&n(0), &n(1)]), -10);
        assert_eq!(bench.number(0x1003, &[&n(u32::MAX), &n(1)]), -10);
        assert_eq!(bench.number(0x101d, &[]), -12);
        assert_eq!(bench.number(0x7777, &[&[1]]), -12);
        assert_eq!(bench.ask(0x100e, &[]).get(1).map(Vec::len), Some(84));
        // Trop de fichiers ouverts, puis tous fermés.
        let path = utf16(r"W:\modem.img");
        for _ in 0..OPEN_MAX {
            assert!(bench.number(0x1001, &[&path, &n(READ_ONLY)]) > 0);
        }
        assert_eq!(bench.number(0x1001, &[&path, &n(READ_ONLY)]), -5);
        assert_eq!(bench.number(0x1006, &[]), 0);
        assert_eq!(bench.number(0x1001, &[&path, &n(READ_ONLY)]), 1);
        // Un trou immense ne remplit pas le téléphone.
        assert_eq!(bench.number(0x1001, &[&utf16(r"Z:\x"), &n(CREATE)]), 2);
        bench.number(0x1002, &[&n(2), &n(0x7000_0000), &n(0)]);
        assert_eq!(result(&bench.ask(0x1004, &[&n(2), b"x", &n(1)])), -22);
        Ok(())
    }

    #[test]
    fn patterns_and_dates() {
        assert!(matches("*", "x") && matches("*.*", "x") && matches("m?_*b", "MP_abbab"));
        assert!(!matches("", "x") && !matches("a*c", "ab") && !matches("ab", "abc"));
        // 2 janvier 2027 à 18:31:10, puis le 29 février 2024 à minuit.
        let date = |y: u32, m: u32, d: u32| (y - 1980) << 25 | m << 21 | d << 16;
        let time = 18 << 11 | 31 << 5 | 5;
        assert_eq!(disk_date(1_798_914_670), date(2027, 1, 2) | time);
        assert_eq!(disk_date(1_709_164_800), date(2024, 2, 29));
        assert_eq!(disk_date(0), date(1980, 1, 1));
        assert_eq!(disk_date(-5), date(1980, 1, 1));
    }
}
