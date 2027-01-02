//! Télécharge l'annonce d'une version de Rustine, ou son image, et l'écrit sur sa sortie.
//!
//! - `mise-a-jour annonce`
//! - `mise-a-jour image NUMERO DEBUT TAILLE`, à partir de l'octet `DEBUT`
//!
//! L'interface peut tout écrire sur le téléphone : elle ne va donc pas elle-même sur
//! internet. Elle lance ce programme sans aucun droit, puis vérifie ce qu'il donne.

use std::{
    env,
    io::{self, Write},
    process::ExitCode,
};

use reseau::Trouble;

#[cfg(not(feature = "essai"))]
use github as source;

/// Une annonce plus longue n'en est pas une.
const LONGEST: u64 = 16 << 10;

/// Ce qui est demandé.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Wanted {
    Announcement,
    Image { number: u32, from: u64, size: u64 },
}

fn parse(arguments: &[String]) -> Option<Wanted> {
    let words: Vec<_> = arguments.iter().map(String::as_str).collect();
    match words.as_slice() {
        ["annonce"] => Some(Wanted::Announcement),
        ["image", number, from, size] => {
            let (from, size) = (from.parse().ok()?, size.parse().ok()?);
            (from < size && size <= versions::LARGEST).then_some(Wanted::Image {
                number: number.parse().ok()?,
                from,
                size,
            })
        }
        _ => None,
    }
}

fn main() -> ExitCode {
    let arguments: Vec<_> = env::args().skip(1).collect();
    let Some(wanted) = parse(&arguments) else {
        eprintln!("usage : mise-a-jour annonce | image NUMERO DEBUT TAILLE");
        return ExitCode::from(2);
    };
    let mut out = io::stdout().lock();
    let mut receive = |piece: &[u8]| out.write_all(piece).is_ok();
    let done = match wanted {
        Wanted::Announcement => source::fetch("derniere.txt", 0, LONGEST, &mut receive),
        Wanted::Image { number, from, size } => {
            source::fetch(&format!("rustine-{number}.gz"), from, size, &mut receive)
        }
    };
    match done {
        Ok(()) => ExitCode::SUCCESS,
        Err(trouble) => {
            eprintln!("mise-a-jour: {trouble}");
            // L'interface ne distingue que « rien à cette adresse » du reste.
            ExitCode::from(match trouble {
                Trouble::Status(_) | Trouble::TooLong => versions::ABSENT,
                Trouble::Unreachable(_) | Trouble::Stopped => 1,
            })
        }
    }
}

#[cfg(not(feature = "essai"))]
mod github {
    use reseau::{Trouble, resume};

    /// Où les versions sont publiées.
    const ADDRESS: &str = "https://raw.githubusercontent.com/Mister6mik/rustine/main/systeme";

    pub fn fetch(
        name: &str,
        from: u64,
        most: u64,
        receive: &mut dyn FnMut(&[u8]) -> bool,
    ) -> Result<(), Trouble> {
        let address = format!("{ADDRESS}/{name}");
        resume(&address, from, most, |piece, _| receive(piece))
    }
}

/// Des fichiers du téléphone à la place de GitHub, qui arrivent lentement. Le fichier
/// `coupure`, s'il existe, dit après combien d'octets la connexion se perd.
#[cfg(feature = "essai")]
mod source {
    use std::{fs, thread, time::Duration};

    use reseau::Trouble;

    pub fn fetch(
        name: &str,
        from: u64,
        most: u64,
        receive: &mut dyn FnMut(&[u8]) -> bool,
    ) -> Result<(), Trouble> {
        let data = fs::read(format!("/data/essai/{name}")).map_err(|_| Trouble::Status(404))?;
        if data.len() as u64 > most {
            return Err(Trouble::TooLong);
        }
        let cut = fs::read_to_string("/data/essai/coupure").ok();
        let cut: Option<u64> = cut.and_then(|text| text.trim().parse().ok());
        let mut at = from;
        let rest = usize::try_from(from).ok().and_then(|from| data.get(from..));
        for piece in rest.unwrap_or_default().chunks(100_000) {
            if cut.is_some_and(|cut| at >= cut) {
                return Err(Trouble::Unreachable("coupure d'essai".to_owned()));
            }
            if !receive(piece) {
                return Err(Trouble::Stopped);
            }
            at += piece.len() as u64;
            thread::sleep(Duration::from_millis(150));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::{Wanted, parse};

    #[test]
    fn only_sensible_requests_are_served() {
        let asked = |text: &str| parse(&text.split(' ').map(str::to_owned).collect::<Vec<_>>());
        assert_eq!(asked("annonce"), Some(Wanted::Announcement));
        let image = Wanted::Image {
            number: 22,
            from: 5,
            size: 90,
        };
        assert_eq!(asked("image 22 5 90"), Some(image));
        for wrong in [
            "",
            "image",
            "image ../22 0 9",
            "image 22 9 9",
            "image 22 0 99999999999",
        ] {
            assert_eq!(asked(wrong), None, "{wrong}");
        }
    }
}
