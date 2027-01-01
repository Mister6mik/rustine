//! Le récit du service : dans `/data/wifi.txt`, au cas où le noyau planterait, et dans le
//! journal. Ni mot de passe ni clé n'y figurent, et pas non plus le nom des réseaux.

use std::{
    fs::{self, File, OpenOptions},
    io::{self, Read, Write},
    os::unix::fs::OpenOptionsExt,
};

const REPORT: &str = "/data/wifi.txt";
const KERNEL: &str = "/data/wifi-noyau.txt";
/// `O_NONBLOCK`, pour s'arrêter à la fin du journal du noyau.
const NONBLOCK: i32 = nix::fcntl::OFlag::O_NONBLOCK.bits();
/// Au-delà, le récit recommence.
const REPORT_MAX: u64 = 64 << 10;

/// Écrit une ligne, et s'assure qu'elle est enregistrée avant de continuer.
pub fn say(message: &str) {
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
        let _ = log.write_all(format!("wifi: {plain}\n").as_bytes());
    }
    if fs::metadata(REPORT).is_ok_and(|info| info.len() > REPORT_MAX) {
        restart();
    }
    let file = OpenOptions::new().create(true).append(true).open(REPORT);
    if let Ok(mut file) = file {
        let _ = writeln!(file, "{message}").and_then(|()| file.sync_data());
    }
}

/// Recommence le rapport : il ne garde que le dernier essai.
pub fn restart() {
    let _ = fs::remove_file(REPORT);
}

/// Copie dans `/data` les messages du noyau sur la radio.
pub fn save_kernel_messages() {
    let about = |line: &&String| {
        let line = line.to_ascii_lowercase();
        [
            "wmt", "wlan", "wifi", "consys", "btif", "stp", "firmware", "emi",
        ]
        .iter()
        .any(|word| line.contains(word))
    };
    let lines = read_kernel().unwrap_or_default();
    let lines: Vec<_> = lines
        .iter()
        .filter(about)
        .map(|line| hide_addresses(line))
        .collect();
    if let Err(e) = fs::write(KERNEL, lines.join("\n") + "\n") {
        say(&format!("{KERNEL} : {e}"));
    }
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
    use super::hide_addresses;

    #[test]
    fn hides_the_end_of_an_address() {
        assert_eq!(
            hide_addresses("mac 02:0a:1b:2c:3d:4e, canal 6"),
            "mac 02:0a:1b:xx:xx:xx, canal 6"
        );
        assert_eq!(hide_addresses("rien 12:34 à cacher"), "rien 12:34 à cacher");
    }
}
