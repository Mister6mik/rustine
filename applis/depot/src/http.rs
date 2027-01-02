//! Le peu de HTTP qu'il faut à une page et à quelques fichiers. Ce qui arrive ici vient du
//! réseau : tout est borné, et rien n'est cru sur parole.

use std::io::{self, BufRead, Read, Write};

/// Taille de la première ligne et des en-têtes.
const LONGEST: u64 = 8 << 10;

/// Une demande, sans son contenu, qui reste à lire.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Request {
    pub method: String,
    pub path: String,
    query: Vec<(String, String)>,
    headers: Vec<(String, String)>,
}

impl Request {
    /// Lit une demande. `None` si elle est incompréhensible ou trop longue.
    pub fn read(reader: &mut impl BufRead) -> io::Result<Option<Self>> {
        let mut head = reader.take(LONGEST);
        let mut line = String::new();
        let mut next = |line: &mut String| -> io::Result<bool> {
            line.clear();
            let read = head.read_line(line);
            // Du texte qui n'en est pas ne mérite pas de réponse.
            let whole = read.is_ok() && line.ends_with('\n');
            line.truncate(line.trim_end().len());
            match read {
                Err(e) if e.kind() != io::ErrorKind::InvalidData => Err(e),
                _ => Ok(whole),
            }
        };
        if !next(&mut line)? {
            return Ok(None);
        }
        let mut words = line.split(' ');
        let (Some(method), Some(target), Some("HTTP/1.1" | "HTTP/1.0"), None) =
            (words.next(), words.next(), words.next(), words.next())
        else {
            return Ok(None);
        };
        let (path, query) = target.split_once('?').unwrap_or((target, ""));
        let pairs = query.split('&').filter_map(|pair| {
            let (name, value) = pair.split_once('=')?;
            Some((name.to_owned(), decoded(value)?))
        });
        let mut request = Self {
            method: method.to_owned(),
            path: path.to_owned(),
            query: pairs.collect(),
            headers: Vec::new(),
        };
        loop {
            if !next(&mut line)? {
                return Ok(None);
            }
            if line.is_empty() {
                return Ok(Some(request));
            }
            let Some((name, value)) = line.split_once(':') else {
                return Ok(None);
            };
            let header = (name.to_ascii_lowercase(), value.trim().to_owned());
            request.headers.push(header);
        }
    }

    pub fn parameter(&self, name: &str) -> Option<&str> {
        find(&self.query, name)
    }

    pub fn header(&self, name: &str) -> Option<&str> {
        find(&self.headers, name)
    }

    pub fn cookie(&self, name: &str) -> Option<&str> {
        let pairs = self.header("cookie")?.split(';');
        pairs
            .filter_map(|pair| pair.trim().split_once('='))
            .find(|(known, _)| *known == name)
            .map(|(_, value)| value)
    }

    /// Taille annoncée du contenu. Une demande découpée en morceaux n'en a pas.
    pub fn length(&self) -> Option<u64> {
        let length = self.header("content-length")?;
        // `parse` accepterait un signe.
        let digits = length.bytes().all(|byte| byte.is_ascii_digit());
        length.parse().ok().filter(|_| digits)
    }
}

fn find<'a>(pairs: &'a [(String, String)], name: &str) -> Option<&'a str> {
    let found = pairs.iter().find(|(known, _)| known == name);
    found.map(|(_, value)| value.as_str())
}

/// Lit les `%C3%A9` d'une adresse. `None` si le résultat n'est pas du texte.
fn decoded(text: &str) -> Option<String> {
    let mut bytes = Vec::with_capacity(text.len());
    let mut rest = text.as_bytes();
    while let Some((first, after)) = rest.split_first() {
        rest = after;
        if *first == b'%' {
            let (code, after) = rest.split_at_checked(2)?;
            let digits = str::from_utf8(code).ok()?;
            let hex = digits.bytes().all(|byte| byte.is_ascii_hexdigit());
            bytes.push(u8::from_str_radix(digits, 16).ok().filter(|_| hex)?);
            rest = after;
        } else {
            bytes.push(*first);
        }
    }
    String::from_utf8(bytes).ok()
}

/// Écrit un nom pour qu'il tienne dans un en-tête.
pub fn encoded(text: &str) -> String {
    text.bytes()
        .map(|byte| {
            if byte.is_ascii_alphanumeric() || b"-_.".contains(&byte) {
                char::from(byte).to_string()
            } else {
                format!("%{byte:02X}")
            }
        })
        .collect()
}

/// Début d'une réponse de cette taille. Chaque réponse ferme la connexion.
pub fn head(
    out: &mut impl Write,
    status: &str,
    kind: &str,
    length: u64,
    extra: &[(&str, &str)],
) -> io::Result<()> {
    write!(
        out,
        "HTTP/1.1 {status}\r\nContent-Type: {kind}\r\nContent-Length: {length}\r\n\
         Connection: close\r\nCache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\n\
         Referrer-Policy: no-referrer\r\nX-Frame-Options: DENY\r\n\
         Content-Security-Policy: default-src 'none'; script-src 'self'; style-src 'self'; \
         connect-src 'self'; base-uri 'none'; form-action 'none'\r\n"
    )?;
    for (name, value) in extra {
        write!(out, "{name}: {value}\r\n")?;
    }
    out.write_all(b"\r\n")
}

/// Une réponse entière.
pub fn reply(out: &mut impl Write, status: &str, kind: &str, body: &[u8]) -> io::Result<()> {
    head(out, status, kind, body.len() as u64, &[])?;
    out.write_all(body)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(text: &str) -> Option<Request> {
        Request::read(&mut text.as_bytes()).ok().flatten()
    }

    #[test]
    fn a_request_is_read() {
        let text = "PUT /recu?nom=L%27%C3%A9t%C3%A9.mp3&rang=1 HTTP/1.1\r\nHost: 10.0.0.2\r\n\
                    Content-Length: 12\r\nCookie: a=b; porte=abc\r\n\r\nbonjour";
        let mut reader = text.as_bytes();
        let request = Request::read(&mut reader)
            .ok()
            .flatten()
            .unwrap_or_default();
        assert_eq!(
            (request.method.as_str(), request.path.as_str()),
            ("PUT", "/recu")
        );
        assert_eq!(request.parameter("nom"), Some("L'été.mp3"));
        assert_eq!(request.header("host"), Some("10.0.0.2"));
        assert_eq!(request.cookie("porte"), Some("abc"));
        assert_eq!(request.length(), Some(12));
        assert_eq!(reader, b"bonjour", "le contenu reste à lire");
    }

    #[test]
    fn nonsense_is_refused() {
        for text in [
            "",
            "GET /",
            "GET / HTTP/1.1\r\n",
            "GET / HTTP/1.1\r\nHost\r\n\r\n",
            "GET  / HTTP/1.1\r\n\r\n",
            "GET / HTTP/2\r\n\r\n",
        ] {
            assert_eq!(read(text), None, "{text:?}");
        }
        let endless = format!("GET /{} HTTP/1.1\r\n\r\n", "a".repeat(9000));
        assert_eq!(read(&endless), None);
        for length in ["-1", "+1", "deux", "99999999999999999999"] {
            let text = format!("GET / HTTP/1.1\r\nContent-Length: {length}\r\n\r\n");
            assert_eq!(read(&text).and_then(|request| request.length()), None);
        }
        assert_eq!(decoded("%"), None);
        assert_eq!(decoded("%+1"), None);
        assert_eq!(decoded("%FF"), None);
        assert_eq!(
            decoded(&encoded("d\u{e9}j\u{e0}\r\n/")).as_deref(),
            Some("d\u{e9}j\u{e0}\r\n/")
        );
    }
}
