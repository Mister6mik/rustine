//! Un enregistrement sur le disque : un fichier WAV, une voie, 16 bits, 24 000 échantillons par
//! seconde. La voix y tient, et n'importe quel ordinateur sait le lire.

use std::{
    fs::{self, File, OpenOptions},
    io::{self, BufReader, BufWriter, Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
};

/// Échantillons par seconde.
pub const RATE: u32 = 24_000;
/// Taille de l'en-tête.
const HEAD: u32 = 44;

/// L'en-tête, pour un son de tant d'octets.
fn header(bytes: u32) -> Vec<u8> {
    let mut head = Vec::new();
    let mut number = |name: &[u8], value: u32| {
        head.extend(name);
        head.extend(value.to_le_bytes());
    };
    number(b"RIFF", bytes.saturating_add(HEAD - 8));
    number(b"WAVEfmt ", 16);
    // Échantillons bruts, puis une seule voie.
    number(b"\x01\x00\x01\x00", RATE);
    number(b"", RATE * 2);
    number(b"\x02\x00\x10\x00data", bytes);
    head
}

/// Ce qui s'écrit.
pub struct Writer {
    file: BufWriter<File>,
    /// Son nom tant qu'il n'est pas fini.
    partial: PathBuf,
    path: PathBuf,
    pub samples: u64,
}

impl Writer {
    pub fn create(path: &Path) -> io::Result<Self> {
        let partial = path.with_extension("en-cours");
        let mut options = OpenOptions::new();
        let file = options.write(true).create_new(true).open(&partial)?;
        let mut file = BufWriter::new(file);
        file.write_all(&header(0))?;
        Ok(Self {
            file,
            partial,
            path: path.to_owned(),
            samples: 0,
        })
    }

    pub fn write(&mut self, samples: &[i16]) -> io::Result<()> {
        for sample in samples {
            self.file.write_all(&sample.to_le_bytes())?;
        }
        self.samples += u64::try_from(samples.len()).unwrap_or(0);
        Ok(())
    }

    /// Le nom qu'il aura.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Ce qui est écrit survivra à l'arrêt de l'appli.
    pub fn flush(&mut self) -> io::Result<()> {
        self.file.flush()
    }

    /// Garde l'enregistrement.
    pub fn finish(mut self) -> io::Result<()> {
        // Même si la fin ne peut pas s'écrire, ce qui précède est gardé.
        let flushed = self.file.flush();
        mend(&self.partial, &self.path)?;
        flushed
    }

    /// Jette l'enregistrement.
    pub fn discard(self) -> io::Result<()> {
        fs::remove_file(&self.partial)
    }
}

/// Écrit la vraie longueur d'un enregistrement dans son en-tête, et lui donne son nom.
fn mend(partial: &Path, path: &Path) -> io::Result<()> {
    let mut file = OpenOptions::new().write(true).open(partial)?;
    let bytes = file.metadata()?.len().saturating_sub(u64::from(HEAD)) & !1;
    file.set_len(bytes + u64::from(HEAD))?;
    file.write_all(&header(u32::try_from(bytes).unwrap_or(u32::MAX)))?;
    file.sync_all()?;
    fs::rename(partial, path)
}

/// Garde les enregistrements que l'arrêt du téléphone a coupés. Ceux de moins d'une seconde
/// sont jetés.
pub fn recover(folder: &Path) -> io::Result<()> {
    for entry in fs::read_dir(folder)? {
        let partial = entry?.path();
        if partial.extension().is_none_or(|end| end != "en-cours") {
            continue;
        }
        if samples(&partial)? < u64::from(RATE) {
            fs::remove_file(&partial)?;
        } else {
            mend(&partial, &partial.with_extension("wav"))?;
        }
    }
    Ok(())
}

/// Longueur d'un enregistrement.
pub fn samples(path: &Path) -> io::Result<u64> {
    Ok(fs::metadata(path)?.len().saturating_sub(u64::from(HEAD)) / 2)
}

/// Ce qui se relit.
pub struct Reader(BufReader<File>);

impl Reader {
    /// Ouvre un enregistrement à cet échantillon.
    pub fn open(path: &Path, sample: u64) -> io::Result<Self> {
        let mut file = BufReader::new(File::open(path)?);
        file.seek(SeekFrom::Start(u64::from(HEAD) + sample * 2))?;
        Ok(Self(file))
    }

    /// La suite, au plus `most` échantillons. Vide à la fin.
    pub fn read(&mut self, most: u64) -> io::Result<Vec<i16>> {
        let mut bytes = Vec::new();
        self.0.by_ref().take(most * 2).read_to_end(&mut bytes)?;
        let (pairs, _) = bytes.as_chunks::<2>();
        Ok(pairs.iter().map(|pair| i16::from_le_bytes(*pair)).collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_cut_recording_is_kept() -> io::Result<()> {
        let folder = std::env::temp_dir().join(format!("rustine-wav-{}", std::process::id()));
        fs::create_dir_all(&folder)?;
        let path = |name: &str| folder.join(name);
        let sound: Vec<i16> = (0..30_000).collect();
        let mut writer = Writer::create(&path("1.wav"))?;
        writer.write(&sound)?;
        drop(writer);
        let mut short = Writer::create(&path("2.wav"))?;
        short.write(&[1, 2, 3])?;
        drop(short);
        recover(&folder)?;
        assert_eq!(fs::read_dir(&folder)?.count(), 1);
        assert_eq!(samples(&path("1.wav"))?, 30_000);

        let bytes = fs::read(path("1.wav"))?;
        assert_eq!(bytes.get(..4), Some(&b"RIFF"[..]));
        assert_eq!(bytes.get(4..8), Some(&60_036_u32.to_le_bytes()[..]));
        assert_eq!(
            bytes.get(8..44),
            Some(
                &b"WAVEfmt \x10\0\0\0\x01\0\x01\0\xc0\x5d\0\0\x80\xbb\0\0\x02\0\x10\0data\x60\xea\0\0"
                    [..]
            )
        );
        let mut reader = Reader::open(&path("1.wav"), 29_998)?;
        assert_eq!(reader.read(100)?, [29_998, 29_999]);
        assert_eq!(reader.read(100)?.len(), 0);
        fs::remove_dir_all(folder)
    }
}
