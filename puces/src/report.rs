//! Le récit d'une puce : dans un fichier de `/data`, au cas où le noyau planterait, et dans le
//! journal. Ce qui identifie le téléphone ou sa carte y est caché.

use std::{
    fs::{self, File, OpenOptions},
    io::{self, Read, Write},
    os::unix::fs::OpenOptionsExt,
};

/// `O_NONBLOCK`, pour s'arrêter à la fin du journal du noyau.
const NONBLOCK: i32 = nix::fcntl::OFlag::O_NONBLOCK.bits();
/// Au-delà, le récit recommence.
const REPORT_MAX: u64 = 64 << 10;
/// Un nombre de tant de chiffres identifie sans doute quelqu'un ou quelque chose.
const LONG: usize = 9;

/// Le récit d'un programme.
#[derive(Clone, Copy, Debug)]
pub struct Report {
    /// Nom écrit devant chaque ligne du journal.
    pub tag: &'static str,
    /// Fichier du récit.
    pub path: &'static str,
    /// Fichier où copier les messages du noyau.
    pub kernel: &'static str,
}

impl Report {
    /// Écrit une ligne, et s'assure qu'elle est enregistrée avant de continuer.
    pub fn say(&self, message: &str) {
        // Le journal du noyau préfère les lettres sans accent.
        let plain = |c: char| match c {
            'é' | 'è' | 'ê' => 'e',
            'à' | 'â' => 'a',
            'î' => 'i',
            'ô' => 'o',
            'ç' => 'c',
            'É' => 'E',
            c if c.is_ascii() => c,
            _ => '\'',
        };
        let plain: String = message.chars().map(plain).collect();
        if let Ok(mut log) = OpenOptions::new().write(true).open("/dev/kmsg") {
            let _ = log.write_all(format!("{}: {plain}\n", self.tag).as_bytes());
        }
        if fs::metadata(self.path).is_ok_and(|info| info.len() > REPORT_MAX) {
            self.restart();
        }
        let file = OpenOptions::new().create(true).append(true).open(self.path);
        if let Ok(mut file) = file {
            let _ = writeln!(file, "{message}").and_then(|()| file.sync_data());
        }
    }

    /// Recommence le récit : il ne garde que le dernier essai.
    pub fn restart(&self) {
        let _ = fs::remove_file(self.path);
    }

    /// Copie dans `/data` les messages du noyau qui contiennent l'un de ces mots.
    pub fn save_kernel_messages(&self, words: &[&str]) {
        let about = |line: &&String| {
            let line = line.to_ascii_lowercase();
            words.iter().any(|word| line.contains(word))
        };
        let lines = read_kernel().unwrap_or_default();
        let lines: Vec<_> = lines
            .iter()
            .filter(about)
            .filter(|line| !is_raw(line))
            .map(|line| hide_numbers(&hide_addresses(line)))
            .collect();
        if let Err(e) = fs::write(self.kernel, lines.join("\n") + "\n") {
            self.say(&format!("{} : {e}", self.kernel));
        }
    }
}

/// Vrai pour une ligne d'octets bruts : elle peut contenir n'importe quoi.
fn is_raw(line: &str) -> bool {
    let words = line.split([' ', ',', '-', ':']);
    let hex = |length| {
        let hex = |word: &&str| word.len() == length && word.bytes().all(|b| b.is_ascii_hexdigit());
        words.clone().filter(hex).count()
    };
    // Octet par octet, ou par mots de 32 bits.
    hex(2) >= 8 || hex(8) >= 3
}

/// Cache les longues suites de chiffres : numéro de téléphone, de carte ou d'appareil.
#[must_use]
pub fn hide_numbers(line: &str) -> String {
    let mut hidden = String::with_capacity(line.len());
    let mut run = String::new();
    for c in line.chars().map(Some).chain([None]) {
        if let Some(digit) = c.filter(char::is_ascii_digit) {
            run.push(digit);
            continue;
        }
        if run.len() >= LONG {
            hidden.extend(run.chars().map(|_| 'x'));
        } else {
            hidden.push_str(&run);
        }
        run.clear();
        hidden.extend(c);
    }
    hidden
}

fn read_kernel() -> io::Result<Vec<String>> {
    let mut file: File = OpenOptions::new()
        .read(true)
        .custom_flags(NONBLOCK)
        .open("/dev/kmsg")?;
    let (mut lines, mut record) = (Vec::new(), [0; 8192]);
    loop {
        match file.read(&mut record) {
            Ok(0) => return Ok(lines),
            Ok(length) => {
                let text = String::from_utf8_lossy(record.get(..length).unwrap_or_default());
                // « niveau,numéro,microsecondes,-;message », puis des détails.
                if let Some((head, message)) = text.split_once(';') {
                    let time = head.split(',').nth(2).and_then(|t| t.parse::<u64>().ok());
                    let message = message.lines().next().unwrap_or_default();
                    lines.push(format!("[{}] {message}", time.unwrap_or(0) / 1000));
                }
            }
            // Des messages ont été perdus : la lecture reprend plus loin.
            Err(e) if e.kind() == io::ErrorKind::BrokenPipe => {}
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => return Ok(lines),
            Err(e) => return Err(e),
        }
    }
}

/// Cache la fin des adresses MAC, qui identifient un appareil.
fn hide_addresses(line: &str) -> String {
    let mut bytes = line.as_bytes().to_vec();
    let is_address = |part: &[u8]| {
        part.chunks(3).all(|chunk| match *chunk {
            [a, b, separator] => {
                a.is_ascii_hexdigit() && b.is_ascii_hexdigit() && matches!(separator, b':' | b'-')
            }
            [a, b] => a.is_ascii_hexdigit() && b.is_ascii_hexdigit(),
            _ => false,
        })
    };
    let places: Vec<usize> = bytes
        .windows(17)
        .enumerate()
        .filter_map(|(at, part)| is_address(part).then_some(at))
        .collect();
    for at in places {
        for byte in bytes.iter_mut().skip(at + 9).take(8) {
            if byte.is_ascii_hexdigit() {
                *byte = b'x';
            }
        }
    }
    String::from_utf8_lossy(&bytes).into_owned()
}

#[cfg(test)]
mod tests {
    use super::{hide_addresses, hide_numbers, is_raw};

    #[test]
    fn hides_the_end_of_an_address() {
        assert_eq!(
            hide_addresses("mac 02:0a:1b:2c:3d:4e, canal 6"),
            "mac 02:0a:1b:xx:xx:xx, canal 6"
        );
        assert_eq!(hide_addresses("rien 12:34 à cacher"), "rien 12:34 à cacher");
    }

    #[test]
    fn hides_long_numbers_and_raw_bytes() {
        // Un faux numéro d'appareil, celui des exemples de la norme.
        assert_eq!(
            hide_numbers("IMEI 490154203237518, 0639981234, version 12345678"),
            "IMEI xxxxxxxxxxxxxxx, xxxxxxxxxx, version 12345678"
        );
        assert!(is_raw("[12] ccci 4a 09 51 24 30 32 57 81"));
        assert!(is_raw(
            "[12] ccci1/prx:000: 4A095124 30325781 00000000 00000001"
        ));
        assert!(!is_raw("[12] ccci md_state change from 2 to 4"));
    }
}
