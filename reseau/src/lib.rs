//! Télécharge une adresse `https`, avec des certificats embarqués : Rustine n'a pas de
//! magasin de certificats.

use std::{
    error::Error,
    fmt::{self, Write},
    io::Read,
    num::NonZeroUsize,
    sync::Arc,
    time::Duration,
};

use rustls::crypto::ring;
use ureq::{config::ConfigBuilder, tls::TlsConfig, typestate::AgentScope};

/// Au-delà, le téléchargement est abandonné.
const PATIENCE: Duration = Duration::from_secs(20);
/// Un gros fichier a tout son temps, mais pas un silence plus long que cela.
const SILENCE: Duration = Duration::from_secs(20);
/// Une radio qui se tait aussi longtemps est coupée.
const DROPPED: Duration = Duration::from_secs(10);

/// Pourquoi un téléchargement a échoué.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Trouble {
    /// Le serveur n'a pas pu être joint : pas d'internet, le plus souvent.
    Unreachable(String),
    /// Le serveur a répondu par ce numéro d'erreur.
    Status(u16),
    /// La réponse dépasse la taille permise.
    TooLong,
    /// Celui qui recevait la réponse n'en veut plus.
    Stopped,
}

impl fmt::Display for Trouble {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unreachable(reason) => write!(f, "serveur injoignable : {reason}"),
            Self::Status(number) => write!(f, "le serveur répond {number}"),
            Self::TooLong => f.write_str("réponse trop longue"),
            Self::Stopped => f.write_str("téléchargement arrêté"),
        }
    }
}

impl Error for Trouble {}

/// Contenu d'une adresse, de `most` octets au plus. Attend la réponse : à appeler depuis un
/// autre fil que celui de l'écran.
///
/// # Errors
///
/// Voir [`Trouble`].
pub fn get(address: &str, most: u64) -> Result<Vec<u8>, Trouble> {
    let config = secure().timeout_global(Some(PATIENCE)).build();
    fetch(&config.new_agent(), address, most)
}

/// Télécharge un fichier de `most` octets au plus, morceau par morceau. `receive` reçoit chaque
/// morceau et la taille annoncée, et renvoie `false` pour arrêter. Attend la réponse, comme
/// [`get`].
///
/// # Errors
///
/// Voir [`Trouble`].
pub fn download(
    address: &str,
    most: u64,
    receive: impl FnMut(&[u8], Option<u64>) -> bool,
) -> Result<(), Trouble> {
    resume(address, 0, most, receive)
}

/// Comme [`download`], à partir de l'octet `from`. Si le serveur ne sait pas reprendre, ce qui
/// est déjà reçu est relu et ignoré.
///
/// # Errors
///
/// Voir [`Trouble`].
pub fn resume(
    address: &str,
    from: u64,
    most: u64,
    receive: impl FnMut(&[u8], Option<u64>) -> bool,
) -> Result<(), Trouble> {
    let config = secure()
        .timeout_connect(Some(SILENCE))
        .timeout_recv_response(Some(SILENCE))
        .timeout_per_read(Some(SILENCE))
        .build();
    stream(&config.new_agent(), address, from, most, receive)
}

/// Une radio en direct : elle ne finit que si la connexion se coupe.
pub struct Live {
    /// Le son, et des titres glissés dedans si `every` le dit.
    pub sound: Box<dyn Read + Send>,
    /// Nombre d'octets de son entre deux titres.
    pub every: Option<NonZeroUsize>,
}

/// Se branche sur une radio. Attend la réponse, puis chaque lecture attend la suite, mais pas
/// un silence plus long que dix secondes.
///
/// # Errors
///
/// Voir [`Trouble`].
pub fn listen(address: &str) -> Result<Live, Trouble> {
    let config = secure()
        .timeout_connect(Some(DROPPED))
        .timeout_recv_response(Some(DROPPED))
        .timeout_per_read(Some(DROPPED))
        .build();
    tune(&config.new_agent(), address)
}

fn tune(agent: &ureq::Agent, address: &str) -> Result<Live, Trouble> {
    let request = agent.get(address).header("Icy-MetaData", "1");
    let response = request.call().map_err(trouble)?;
    let every = response.headers().get("icy-metaint");
    let every = every.and_then(|every| every.to_str().ok()?.trim().parse().ok());
    let body = response.into_body().into_with_config().limit(u64::MAX);
    Ok(Live {
        sound: Box::new(body.reader()),
        every,
    })
}

/// Réglages communs : `https` seulement, même après une redirection.
fn secure() -> ConfigBuilder<AgentScope> {
    #[expect(
        deprecated,
        reason = "rustls préfère un fournisseur écrit en C, que musl ne lie pas"
    )]
    let provider = Arc::new(ring::default_provider());
    ureq::Agent::config_builder()
        .https_only(true)
        .user_agent("Rustine")
        .tls_config(
            TlsConfig::builder()
                .unversioned_rustls_crypto_provider(provider)
                .build(),
        )
}

/// Ce qu'une erreur veut dire pour nous.
fn trouble(error: ureq::Error) -> Trouble {
    match error {
        ureq::Error::StatusCode(number) => Trouble::Status(number),
        ureq::Error::BodyExceedsLimit(_) => Trouble::TooLong,
        error => Trouble::Unreachable(error.to_string()),
    }
}

fn stream(
    agent: &ureq::Agent,
    address: &str,
    from: u64,
    most: u64,
    mut receive: impl FnMut(&[u8], Option<u64>) -> bool,
) -> Result<(), Trouble> {
    let mut request = agent.get(address);
    if from > 0 {
        request = request.header("Range", format!("bytes={from}-"));
    }
    let mut response = request.call().map_err(trouble)?;
    // 206 : la suite seulement. 200 : tout, depuis le début.
    let mut ignored = if response.status().as_u16() == 206 {
        0
    } else {
        from
    };
    let expected = response.body().content_length();
    if expected.is_some_and(|size| size > most) {
        return Err(Trouble::TooLong);
    }
    let mut reader = response.body_mut().with_config().limit(most).reader();
    let mut piece = vec![0; 32 << 10];
    let mut total = 0_u64;
    loop {
        let length = reader
            .read(&mut piece)
            .map_err(|e| trouble(ureq::Error::from(e)))?;
        let Some(read) = piece.get(..length).filter(|read| !read.is_empty()) else {
            break;
        };
        total += read.len() as u64;
        let known = usize::try_from(ignored).map_or(read.len(), |known| known.min(read.len()));
        ignored -= known as u64;
        let read = read.get(known..).unwrap_or_default();
        if read.is_empty() {
            continue;
        }
        if !receive(read, expected) {
            return Err(Trouble::Stopped);
        }
    }
    // Une connexion coupée ressemble à une fin normale.
    if expected.is_some_and(|size| size != total) {
        return Err(Trouble::Unreachable("réponse coupée".to_owned()));
    }
    Ok(())
}

fn fetch(agent: &ureq::Agent, address: &str, most: u64) -> Result<Vec<u8>, Trouble> {
    let mut response = agent.get(address).call().map_err(trouble)?;
    let body = response.body_mut().with_config().limit(most);
    body.read_to_vec().map_err(trouble)
}

/// Écrit un texte pour qu'il puisse faire partie d'une adresse.
#[must_use]
pub fn encoded(text: &str) -> String {
    let mut out = String::new();
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || b"-_.~".contains(&byte) {
            out.push(char::from(byte));
        } else {
            // Écrire dans une chaîne ne peut pas échouer.
            let _ = write!(out, "%{byte:02X}");
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use std::{
        io::{self, Read, Write},
        net::TcpListener,
        thread,
    };

    use super::*;

    /// Un serveur qui répond une fois, et son adresse.
    fn serve(answer: &'static str) -> io::Result<String> {
        let listener = TcpListener::bind("127.0.0.1:0")?;
        let address = format!("http://{}/", listener.local_addr()?);
        thread::spawn(move || -> io::Result<()> {
            let (mut client, _) = listener.accept()?;
            let mut asked = [0; 1024];
            let _ = client.read(&mut asked)?;
            client.write_all(answer.as_bytes())
        });
        Ok(address)
    }

    #[test]
    fn reads_answers_and_says_what_went_wrong() -> io::Result<()> {
        // Sans le proxy de la machine qui fait l'essai.
        let agent = ureq::Agent::config_builder()
            .proxy(None)
            .build()
            .new_agent();
        let fine = "HTTP/1.1 200 OK\r\nContent-Length: 7\r\n\r\nbonjour";
        let found = fetch(&agent, &serve(fine)?, 100);
        assert_eq!(found, Ok(b"bonjour".to_vec()));
        assert_eq!(fetch(&agent, &serve(fine)?, 3), Err(Trouble::TooLong));
        let missing = "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n";
        let found = fetch(&agent, &serve(missing)?, 100);
        assert_eq!(found, Err(Trouble::Status(404)));
        let found = fetch(&agent, "http://127.0.0.1:1/", 100);
        assert!(matches!(found, Err(Trouble::Unreachable(_))), "{found:?}");
        Ok(())
    }

    #[test]
    fn files_arrive_in_pieces() -> io::Result<()> {
        let agent = ureq::Agent::config_builder()
            .proxy(None)
            .build()
            .new_agent();
        let fine = "HTTP/1.1 200 OK\r\nContent-Length: 7\r\n\r\nbonjour";
        let mut received = Vec::new();
        let done = stream(&agent, &serve(fine)?, 0, 7, |piece, size| {
            received.extend(piece);
            size == Some(7)
        });
        assert_eq!((done, received), (Ok(()), b"bonjour".to_vec()));
        let done = stream(&agent, &serve(fine)?, 0, 6, |_, _| true);
        assert_eq!(done, Err(Trouble::TooLong));
        let done = stream(&agent, &serve(fine)?, 0, 7, |_, _| false);
        assert_eq!(done, Err(Trouble::Stopped));
        // Sans taille annoncée, la limite vaut quand même.
        let silent = "HTTP/1.1 200 OK\r\n\r\nbonjour";
        assert_eq!(stream(&agent, &serve(silent)?, 0, 7, |_, _| true), Ok(()));
        let done = stream(&agent, &serve(silent)?, 0, 6, |_, _| true);
        assert_eq!(done, Err(Trouble::TooLong));
        let cut = "HTTP/1.1 200 OK\r\nContent-Length: 9\r\n\r\nbonjour";
        let done = stream(&agent, &serve(cut)?, 0, 9, |_, _| true);
        assert!(matches!(done, Err(Trouble::Unreachable(_))), "{done:?}");
        // Reprendre, que le serveur sache le faire ou non.
        let rest = "HTTP/1.1 206 Partial Content\r\nContent-Length: 4\r\n\r\njour";
        for answer in [rest, fine] {
            let mut received = Vec::new();
            let done = stream(&agent, &serve(answer)?, 3, 7, |piece, _| {
                received.extend(piece);
                true
            });
            assert_eq!((done, received), (Ok(()), b"jour".to_vec()));
        }
        // Jamais sans chiffrement.
        let done = download(&serve(fine)?, 7, |_, _| true);
        assert!(matches!(done, Err(Trouble::Unreachable(_))), "{done:?}");
        Ok(())
    }

    #[test]
    fn a_radio_says_where_its_titles_are() -> io::Result<()> {
        let agent = ureq::Agent::config_builder()
            .proxy(None)
            .build()
            .new_agent();
        let titled = "HTTP/1.0 200 OK\r\nicy-metaint: 4\r\n\r\nbonjour";
        let plain = "HTTP/1.0 200 OK\r\n\r\nbonjour";
        for (answer, every) in [(titled, NonZeroUsize::new(4)), (plain, None)] {
            let mut live = tune(&agent, &serve(answer)?).map_err(io::Error::other)?;
            assert_eq!(live.every, every);
            let mut heard = String::new();
            live.sound.read_to_string(&mut heard)?;
            assert_eq!(heard, "bonjour");
        }
        Ok(())
    }

    #[test]
    fn text_fits_in_an_address() {
        assert_eq!(encoded("Saint-Élan sur Mer"), "Saint-%C3%89lan%20sur%20Mer");
    }
}
