//! Le code de verrouillage : ce qui est gardé de lui, et les essais ratés.
//!
//! Il empêche d'ouvrir le téléphone depuis l'écran. Il ne chiffre rien : le port USB et le
//! mode fastboot donnent toujours accès aux données.

use std::{
    fmt,
    fs::{self, File, Permissions},
    io::{self, Read},
    os::unix::fs::PermissionsExt,
    path::Path,
    time::{Duration, Instant},
};

use appli::file;
use pbkdf2::pbkdf2_hmac_array;
use sha2::Sha256;
use subtle::ConstantTimeEq;

/// Le fichier : le sel puis l'empreinte, en hexadécimal. L'effacer retire le code.
pub const FILE: &str = "/data/code";
/// Longueurs permises.
pub const SHORTEST: usize = 4;
pub const LONGEST: usize = 8;
/// Tours de calcul : environ un dixième de seconde sur le Wiko.
const ROUNDS: u32 = 20_000;
/// Essais ratés permis avant d'attendre.
const FREE: u32 = 5;
const WAIT: Duration = Duration::from_secs(30);

/// Ce qu'on garde du code : de quoi le reconnaître, pas de quoi le relire.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Code {
    salt: [u8; 16],
    print: [u8; 32],
}

impl fmt::Debug for Code {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Code")
    }
}

impl Code {
    pub fn new(digits: &str) -> io::Result<Self> {
        let mut salt = [0; 16];
        File::open("/dev/urandom")?.read_exact(&mut salt)?;
        let print = print(digits, &salt);
        Ok(Self { salt, print })
    }

    pub fn matches(&self, digits: &str) -> bool {
        print(digits, &self.salt).ct_eq(&self.print).into()
    }

    /// Relit le fichier. `None` s'il n'y a pas de code, ou s'il est abîmé.
    pub fn read(path: &Path) -> Option<Self> {
        Self::parse(&fs::read_to_string(path).ok()?)
    }

    fn parse(text: &str) -> Option<Self> {
        let (salt, print) = text.trim().split_once(' ')?;
        Some(Self {
            salt: bytes(salt)?,
            print: bytes(print)?,
        })
    }

    fn to_text(self) -> String {
        let hex = |bytes: &[u8]| -> String {
            let digits = bytes.iter().flat_map(|byte| [byte >> 4, byte & 15]);
            digits
                .filter_map(|digit| char::from_digit(digit.into(), 16))
                .collect()
        };
        [hex(&self.salt), hex(&self.print)].join(" ")
    }

    /// Le garde, lisible seulement par le système.
    pub fn save(self, path: &Path) -> io::Result<()> {
        file::replace(path, self.to_text().as_bytes())?;
        fs::set_permissions(path, Permissions::from_mode(0o600))
    }
}

fn print(digits: &str, salt: &[u8]) -> [u8; 32] {
    pbkdf2_hmac_array::<Sha256, 32>(digits.as_bytes(), salt, ROUNDS)
}

/// Lit des octets en hexadécimal.
fn bytes<const N: usize>(text: &str) -> Option<[u8; N]> {
    let digits: Option<Vec<_>> = text.chars().map(|c| c.to_digit(16)).collect();
    let digits = digits.filter(|digits| digits.len() == 2 * N)?;
    let mut bytes = [0; N];
    for (byte, pair) in bytes.iter_mut().zip(digits.as_chunks().0) {
        let [high, low] = pair;
        *byte = u8::try_from(high * 16 + low).ok()?;
    }
    Some(bytes)
}

/// Essais ratés de suite. Après le cinquième, il faut attendre, de plus en plus.
#[derive(Clone, Copy, Debug, Default)]
pub struct Tries {
    missed: u32,
    until: Option<Instant>,
}

impl Tries {
    /// Temps qu'il reste à attendre avant le prochain essai.
    pub fn wait(&self, now: Instant) -> Option<Duration> {
        let left = self.until?.saturating_duration_since(now);
        (left > Duration::ZERO).then_some(left)
    }

    pub fn miss(&mut self, now: Instant) {
        self.missed = self.missed.saturating_add(1);
        if let Some(extra) = self.missed.checked_sub(FREE) {
            // 30 secondes, puis le double à chaque fois, jusqu'à 8 minutes.
            self.until = Some(now + WAIT * (1 << extra.min(4)));
        }
    }

    /// Ce qu'il faut dire après un essai raté. Vide s'il n'y en a pas.
    pub fn words(&self, now: Instant) -> String {
        if let Some(wait) = self.wait(now) {
            let seconds = wait.as_secs() + 1;
            return if seconds >= 120 {
                format!("Trop d'essais. Attends {} minutes.", seconds.div_ceil(60))
            } else {
                format!("Trop d'essais. Attends {seconds} secondes.")
            };
        }
        match self.missed {
            0 => String::new(),
            _ => "Ce n'est pas le bon code.".to_owned(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recognises_the_code_without_keeping_it() -> io::Result<()> {
        let code = Code::new("2580")?;
        assert!(code.matches("2580"));
        assert!(!code.matches("2581") && !code.matches("25800"));
        assert_ne!(Code::new("2580")?, code, "le sel change");
        let text = code.to_text();
        assert_eq!(Code::parse(&text), Some(code));
        assert_eq!(text.len(), 32 + 1 + 64);
        for damaged in ["", "00 11", "zz"] {
            assert_eq!(Code::parse(damaged), None);
        }
        let path = std::env::temp_dir().join(format!("rustine-code-{}", std::process::id()));
        code.save(&path)?;
        assert_eq!(Code::read(&path), Some(code));
        assert_eq!(fs::metadata(&path)?.permissions().mode() & 0o777, 0o600);
        fs::remove_file(path)
    }

    #[test]
    fn many_misses_make_it_wait() {
        let now = Instant::now();
        let mut tries = Tries::default();
        assert_eq!(tries.words(now), "");
        for _ in 0..4 {
            tries.miss(now);
        }
        assert_eq!(tries.wait(now), None);
        assert_eq!(tries.words(now), "Ce n'est pas le bon code.");
        tries.miss(now);
        assert_eq!(tries.wait(now), Some(WAIT));
        assert_eq!(tries.wait(now + WAIT), None);
        for _ in 0..40 {
            tries.miss(now);
        }
        assert_eq!(tries.wait(now), Some(WAIT * 16));
        assert_eq!(tries.words(now), "Trop d'essais. Attends 9 minutes.");
    }
}
