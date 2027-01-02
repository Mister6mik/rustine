//! Télécharge une adresse `https`, avec des certificats embarqués : Rustine n'a pas de
//! magasin de certificats.

use std::{
    error::Error,
    fmt::{self, Write},
    sync::Arc,
    time::Duration,
};

use rustls::crypto::ring;
use ureq::tls::TlsConfig;

/// Au-delà, le téléchargement est abandonné.
const PATIENCE: Duration = Duration::from_secs(20);

/// Pourquoi un téléchargement a échoué.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Trouble {
    /// Le serveur n'a pas pu être joint : pas d'internet, le plus souvent.
    Unreachable(String),
    /// Le serveur a répondu par ce numéro d'erreur.
    Status(u16),
    /// La réponse dépasse la taille permise.
    TooLong,
}

impl fmt::Display for Trouble {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unreachable(reason) => write!(f, "serveur injoignable : {reason}"),
            Self::Status(number) => write!(f, "le serveur répond {number}"),
            Self::TooLong => f.write_str("réponse trop longue"),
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
    #[expect(
        deprecated,
        reason = "rustls préfère un fournisseur écrit en C, que musl ne lie pas"
    )]
    let provider = Arc::new(ring::default_provider());
    let agent = ureq::Agent::config_builder()
        .timeout_global(Some(PATIENCE))
        .user_agent("Rustine")
        .tls_config(
            TlsConfig::builder()
                .unversioned_rustls_crypto_provider(provider)
                .build(),
        )
        .build()
        .new_agent();
    fetch(&agent, address, most)
}

fn fetch(agent: &ureq::Agent, address: &str, most: u64) -> Result<Vec<u8>, Trouble> {
    let trouble = |error| match error {
        ureq::Error::StatusCode(number) => Trouble::Status(number),
        ureq::Error::BodyExceedsLimit(_) => Trouble::TooLong,
        error => Trouble::Unreachable(error.to_string()),
    };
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
    fn text_fits_in_an_address() {
        assert_eq!(encoded("Saint-Élan sur Mer"), "Saint-%C3%89lan%20sur%20Mer");
    }
}
