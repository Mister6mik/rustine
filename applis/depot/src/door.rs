//! La porte : un petit serveur, ouvert seulement tant que l'écran le montre.
//!
//! Il n'écoute que l'adresse du Wi-Fi, et ne répond qu'à un voisin. Le code protège l'entrée,
//! mais rien n'est chiffré : l'écran et la page le disent.

use std::{
    fs::File,
    io::{self, BufReader, Read, Write},
    net::{IpAddr, Ipv4Addr, Shutdown, SocketAddr, TcpListener, TcpStream, UdpSocket},
    os::fd::AsFd,
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

use nix::poll::{PollFd, PollFlags, PollTimeout, poll};
use serde_json::json;

use crate::{
    http::{Request, encoded, head, reply},
    shelf::{Item, Shelf},
};

/// Essais avant que la porte se ferme.
pub const TRIES: u8 = 5;
/// Connexions en même temps.
const CROWD: usize = 8;
/// Un ordinateur plus lent que cela est parti.
const PATIENCE: Duration = Duration::from_secs(15);
/// Temps laissé à l'ordinateur entre deux fichiers.
const PAUSE: Duration = Duration::from_secs(10);
/// Temps laissé à l'ordinateur pour lire une réponse arrivée avant la fin de sa demande.
const GOODBYE: Duration = Duration::from_secs(2);
/// Fichiers dans un même envoi.
const MOST: u32 = 9999;

const PAGE: &[u8] = include_bytes!("../page/page.html");
const STYLE: &[u8] = include_bytes!("../page/page.css");
const SCRIPT: &[u8] = include_bytes!("../page/page.js");

const HTML: &str = "text/html; charset=utf-8";
const JSON: &str = "application/json";
const TEXT: &str = "text/plain; charset=utf-8";

/// Un envoi de plusieurs fichiers.
#[derive(Clone, Debug, PartialEq)]
pub struct Batch {
    /// Fichiers déjà reçus, sur ce nombre.
    pub done: u32,
    pub total: u32,
    /// Celui qui arrive : son nom, ce qui est là et sa taille.
    pub name: String,
    pub bytes: u64,
    pub size: u64,
    /// Un fichier est en train d'arriver.
    busy: bool,
    touched: Instant,
}

/// Ce que l'écran montre.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct State {
    pub code: String,
    /// Essais restants.
    pub tries: u8,
    /// Un ordinateur a tapé le bon code.
    pub entered: bool,
    pub batch: Option<Batch>,
    /// Reçus depuis l'ouverture, le dernier d'abord.
    pub received: Vec<Item>,
    /// De nouveaux ordinateurs peuvent entrer.
    open: bool,
    /// Ce que le navigateur montre à chaque demande, une fois le code tapé.
    token: String,
}

impl State {
    /// Vrai si la porte répond encore.
    pub fn answers(&self) -> bool {
        self.open || self.batch.is_some()
    }
}

struct Shared {
    state: Mutex<State>,
    shelf: Shelf,
    /// Le nom que l'ordinateur doit avoir demandé.
    hosts: [String; 2],
    stop: AtomicBool,
    crowd: AtomicUsize,
}

/// La porte ouverte. L'oublier la ferme, et coupe l'envoi en cours.
pub struct Door {
    shared: Arc<Shared>,
    address: SocketAddr,
    keeper: Option<JoinHandle<()>>,
}

/// L'adresse du téléphone sur son réseau, s'il en a un.
pub fn own_address() -> Option<Ipv4Addr> {
    let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).ok()?;
    // Une adresse réservée aux exemples. Rien ne part : le noyau choisit seulement la route.
    socket.connect((Ipv4Addr::new(192, 0, 2, 1), 9)).ok()?;
    match socket.local_addr().ok()?.ip() {
        IpAddr::V4(address) if !address.is_loopback() && !address.is_unspecified() => Some(address),
        _ => None,
    }
}

fn is_neighbour(address: IpAddr) -> bool {
    match address {
        IpAddr::V4(address) => {
            address.is_private() || address.is_link_local() || address.is_loopback()
        }
        IpAddr::V6(_) => false,
    }
}

fn random<const N: usize>() -> io::Result<[u8; N]> {
    let mut bytes = [0; N];
    File::open("/dev/urandom")?.read_exact(&mut bytes)?;
    Ok(bytes)
}

/// Quatre chiffres, tous aussi probables.
fn new_code() -> io::Result<String> {
    loop {
        let number = u16::from_le_bytes(random()?);
        // 60000 est un multiple de 10000 : au-delà, certains codes reviendraient plus souvent.
        if number < 60_000 {
            return Ok(format!("{:04}", number % 10_000));
        }
    }
}

impl Door {
    /// Ouvre la porte sur cette adresse, avec un nouveau code.
    pub fn open(shelf: Shelf, address: Ipv4Addr) -> io::Result<Self> {
        // Sans port, l'adresse est plus courte à taper.
        let listener = TcpListener::bind((address, 80))
            .or_else(|_| TcpListener::bind((address, 8080)))
            .or_else(|_| TcpListener::bind((address, 0)))?;
        listener.set_nonblocking(true)?;
        let address = listener.local_addr()?;
        shelf.sweep();
        let token = u128::from_le_bytes(random()?);
        let shared = Arc::new(Shared {
            state: Mutex::new(State {
                code: new_code()?,
                tries: TRIES,
                open: true,
                token: format!("{token:032x}"),
                ..State::default()
            }),
            shelf,
            hosts: [address.ip().to_string(), address.to_string()],
            stop: AtomicBool::new(false),
            crowd: AtomicUsize::new(0),
        });
        let keeper = Arc::clone(&shared);
        let keeper = Some(thread::spawn(move || keeper.welcome(&listener)));
        Ok(Self {
            shared,
            address,
            keeper,
        })
    }

    /// Ce qu'on tape dans le navigateur.
    pub fn address(&self) -> String {
        if self.address.port() == 80 {
            self.address.ip().to_string()
        } else {
            self.address.to_string()
        }
    }

    pub fn state(&self) -> State {
        self.shared.state().clone()
    }

    pub fn is_at(&self, address: Option<Ipv4Addr>) -> bool {
        address.map(IpAddr::V4) == Some(self.address.ip())
    }

    /// Fermée, elle n'accepte plus personne, mais l'envoi en cours va jusqu'au bout.
    pub fn set_open(&self, open: bool) {
        self.shared.state().open = open;
    }
}

impl Drop for Door {
    fn drop(&mut self) {
        self.shared.stop.store(true, Relaxed);
        // Il rend le port tout de suite, pour la porte suivante.
        if let Some(keeper) = self.keeper.take() {
            let _ = keeper.join();
        }
    }
}

/// Une réponse courte : son statut, et une phrase.
type Answer = (&'static str, &'static str);

const FORBIDDEN: Answer = ("403 Forbidden", "Tape d'abord le code.");
const MISSING: Answer = ("404 Not Found", "Ce fichier n'est pas là.");
const WRONG: Answer = ("400 Bad Request", "Demande incorrecte.");
const BUSY: Answer = ("409 Conflict", "Un autre envoi est en cours.");
const FULL: Answer = ("507 Insufficient Storage", "Il n'y a plus assez de place.");
const FAILED: Answer = (
    "500 Internal Server Error",
    "Le fichier n'a pas pu être gardé.",
);

/// Finit la conversation. Fermer alors qu'il reste à lire couperait la réponse en chemin : il
/// faut d'abord laisser l'ordinateur finir sa phrase.
fn part(mut stream: &TcpStream) -> io::Result<()> {
    stream.shutdown(Shutdown::Write)?;
    stream.set_read_timeout(Some(GOODBYE))?;
    let end = Instant::now() + GOODBYE;
    let mut rest = vec![0; 16 << 10];
    while Instant::now() < end && matches!(stream.read(&mut rest), Ok(1..)) {}
    Ok(())
}

impl Shared {
    fn state(&self) -> MutexGuard<'_, State> {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        // L'ordinateur est parti au milieu d'un envoi.
        let gone = |batch: &mut Batch| !batch.busy && batch.touched.elapsed() > PAUSE;
        state.batch.take_if(gone);
        state
    }

    fn welcome(self: &Arc<Self>, listener: &TcpListener) {
        while !self.stop.load(Relaxed) {
            let mut watched = [PollFd::new(listener.as_fd(), PollFlags::POLLIN)];
            // Une attente courte, pour voir que la porte se ferme.
            let _ = poll(&mut watched, PollTimeout::from(50_u8));
            let Ok((stream, from)) = listener.accept() else {
                continue;
            };
            // Ce fil est le seul à en ajouter.
            if !is_neighbour(from.ip()) || self.crowd.load(Relaxed) >= CROWD {
                continue;
            }
            self.crowd.fetch_add(1, Relaxed);
            let shared = Arc::clone(self);
            thread::spawn(move || {
                if let Err(e) = shared.serve(&stream).and_then(|()| part(&stream)) {
                    eprintln!("ordinateur : {e}");
                }
                shared.crowd.fetch_sub(1, Relaxed);
            });
        }
    }

    fn serve(&self, stream: &TcpStream) -> io::Result<()> {
        stream.set_nonblocking(false)?;
        stream.set_read_timeout(Some(PATIENCE))?;
        stream.set_write_timeout(Some(PATIENCE))?;
        let mut reader = BufReader::with_capacity(64 << 10, stream);
        let mut out = stream;
        let Some(request) = Request::read(&mut reader)? else {
            return say(&mut out, WRONG);
        };
        // Un autre site, ouvert dans le même navigateur, ne doit pas pouvoir se servir ici :
        // ni en changeant l'adresse que son nom désigne, ni en envoyant un formulaire.
        let expected = |host: &str| self.hosts.iter().any(|known| known == host);
        let host = request.header("host").is_some_and(expected);
        let origin = request
            .header("origin")
            .is_none_or(|origin| origin.strip_prefix("http://").is_some_and(expected));
        if !host || !origin || !self.state().answers() {
            return say(&mut out, FORBIDDEN);
        }
        match (request.method.as_str(), request.path.as_str()) {
            ("GET", "/") => return reply(&mut out, "200 OK", HTML, PAGE),
            ("GET", "/page.css") => {
                return reply(&mut out, "200 OK", "text/css; charset=utf-8", STYLE);
            }
            ("GET", "/page.js") => {
                return reply(&mut out, "200 OK", "text/javascript; charset=utf-8", SCRIPT);
            }
            ("POST", "/code") => return self.check_code(&request, &mut reader, &mut out),
            _ => {}
        }
        let known = request.cookie("porte");
        if known.is_none_or(|token| token != self.state().token) {
            return say(&mut out, FORBIDDEN);
        }
        match (request.method.as_str(), request.path.as_str()) {
            ("GET", "/etat") => self.tell(&mut out),
            ("GET", "/fichier") => self.give(&request, &mut out),
            ("PUT", "/recu") => self.take(&request, &mut reader, &mut out),
            _ => say(&mut out, MISSING),
        }
    }

    fn check_code(
        &self,
        request: &Request,
        reader: &mut impl Read,
        out: &mut impl Write,
    ) -> io::Result<()> {
        let length = request.length().filter(|length| *length <= 16);
        let Some(length) = length else {
            return say(out, WRONG);
        };
        let mut typed = String::new();
        reader.take(length).read_to_string(&mut typed)?;
        let (right, tries, token) = {
            let mut state = self.state();
            if !state.open {
                (false, 0, String::new())
            } else if state.code == typed {
                (state.entered, state.tries) = (true, TRIES);
                (true, TRIES, state.token.clone())
            } else {
                state.tries = state.tries.saturating_sub(1);
                state.open = state.tries > 0;
                (false, state.tries, String::new())
            }
        };
        if right {
            let cookie = format!("porte={token}; Path=/; HttpOnly; SameSite=Strict");
            return head(out, "204 No Content", TEXT, 0, &[("Set-Cookie", &cookie)]);
        }
        let body = json!({ "essais": tries }).to_string();
        reply(out, "403 Forbidden", JSON, body.as_bytes())
    }

    fn tell(&self, out: &mut impl Write) -> io::Result<()> {
        let files: Vec<_> = self.shelf.all();
        let files = files
            .iter()
            .map(|item| json!({ "nom": item.name, "taille": item.size }));
        let body = json!({ "place": self.shelf.room(), "fichiers": files.collect::<Vec<_>>() });
        reply(out, "200 OK", JSON, body.to_string().as_bytes())
    }

    fn give(&self, request: &Request, out: &mut impl Write) -> io::Result<()> {
        let name = request.parameter("nom").unwrap_or_default();
        let Ok((mut file, size)) = self.shelf.open(name) else {
            return say(out, MISSING);
        };
        let named = format!("attachment; filename*=UTF-8''{}", encoded(name));
        let extra = [("Content-Disposition", named.as_str())];
        head(out, "200 OK", "application/octet-stream", size, &extra)?;
        let mut piece = vec![0; 64 << 10];
        let mut left = size;
        while left > 0 && !self.stop.load(Relaxed) {
            let most = usize::try_from(left).map_or(piece.len(), |left| left.min(piece.len()));
            let read = file.read(piece.get_mut(..most).unwrap_or_default())?;
            if read == 0 {
                break;
            }
            out.write_all(piece.get(..read).unwrap_or_default())?;
            left -= read as u64;
        }
        Ok(())
    }

    fn take(
        &self,
        request: &Request,
        reader: &mut impl Read,
        out: &mut impl Write,
    ) -> io::Result<()> {
        let number = |name| request.parameter(name)?.parse::<u32>().ok();
        let (Some(name), Some(rank), Some(total), Some(size)) = (
            request.parameter("nom"),
            number("rang"),
            number("total"),
            request.length(),
        ) else {
            return say(out, WRONG);
        };
        if rank == 0 || rank > total || total > MOST {
            return say(out, WRONG);
        }
        if size > self.shelf.room() {
            return say(out, FULL);
        }
        {
            let mut state = self.state();
            if state.batch.as_ref().is_some_and(|batch| batch.busy) {
                drop(state);
                return say(out, BUSY);
            }
            state.batch = Some(Batch {
                done: rank - 1,
                total,
                name: crate::shelf::tidy(name),
                bytes: 0,
                size,
                busy: true,
                touched: Instant::now(),
            });
        }
        if request.header("expect").is_some() {
            out.write_all(b"HTTP/1.1 100 Continue\r\n\r\n")?;
        }
        let kept = self.shelf.receive(name, size, reader, |bytes| {
            if let Some(batch) = &mut self.state().batch {
                batch.bytes = bytes;
            }
            !self.stop.load(Relaxed)
        });
        let mut state = self.state();
        if let Some(batch) = &mut state.batch {
            (batch.busy, batch.touched) = (false, Instant::now());
            batch.done = if kept.is_ok() { rank } else { batch.done };
        }
        if rank == total {
            state.batch = None;
        }
        match kept {
            Ok(name) => {
                let at = appli::clock::seconds();
                state.received.insert(0, Item { name, size, at });
                drop(state);
                reply(out, "201 Created", TEXT, b"")
            }
            Err(e) => {
                drop(state);
                eprintln!("fichier : {e}");
                say(out, FAILED)
            }
        }
    }
}

fn say(out: &mut impl Write, (status, words): Answer) -> io::Result<()> {
    reply(out, status, TEXT, words.as_bytes())
}

#[cfg(test)]
mod tests {
    use std::{env, fs, path::PathBuf, process};

    use super::*;

    struct Visit {
        door: Door,
        folder: PathBuf,
    }

    impl Visit {
        fn new(name: &str) -> io::Result<Self> {
            let folder = env::temp_dir().join(format!("rustine-porte-{name}-{}", process::id()));
            let _ = fs::remove_dir_all(&folder);
            fs::create_dir_all(&folder)?;
            let door = Door::open(Shelf::new(&folder), Ipv4Addr::LOCALHOST)?;
            Ok(Self { door, folder })
        }

        fn ask(&self, line: &str, headers: &str, body: &str) -> io::Result<String> {
            let mut stream = TcpStream::connect(self.door.address)?;
            let (host, length) = (self.door.address, body.len());
            write!(
                stream,
                "{line} HTTP/1.1\r\nHost: {host}\r\nContent-Length: {length}\r\n{headers}\r\n{body}"
            )?;
            let mut answer = String::new();
            stream.read_to_string(&mut answer)?;
            Ok(answer)
        }

        fn enter(&self) -> io::Result<String> {
            let answer = self.ask("POST /code", "", &self.door.state().code)?;
            let cookie = answer.split_once("Set-Cookie: ").map(|(_, rest)| rest);
            let cookie = cookie.and_then(|rest| rest.split(';').next());
            Ok(format!("Cookie: {}\r\n", cookie.unwrap_or_default()))
        }
    }

    #[test]
    fn the_right_code_opens_and_files_go_both_ways() -> io::Result<()> {
        let visit = Visit::new("code")?;
        assert!(visit.ask("GET /", "", "")?.starts_with("HTTP/1.1 200"));
        assert!(visit.ask("GET /etat", "", "")?.starts_with("HTTP/1.1 403"));
        let forged = "Cookie: porte=\r\n";
        assert!(
            visit
                .ask("GET /etat", forged, "")?
                .starts_with("HTTP/1.1 403")
        );
        let cookie = visit.enter()?;
        assert!(visit.door.state().entered);

        let sent = visit.ask(
            "PUT /recu?nom=..%2FQuai%207.mp3&rang=1&total=2",
            &cookie,
            "la la",
        )?;
        assert!(sent.starts_with("HTTP/1.1 201"), "{sent}");
        let state = visit.door.state();
        assert_eq!(
            state.batch.map(|batch| (batch.done, batch.total)),
            Some((1, 2))
        );
        visit.ask("PUT /recu?nom=b&rang=2&total=2", &cookie, "")?;
        let state = visit.door.state();
        assert_eq!((state.batch, state.received.len()), (None, 2));
        assert_eq!(fs::read(visit.folder.join("Quai 7.mp3"))?, b"la la");

        let list = visit.ask("GET /etat", &cookie, "")?;
        assert!(
            list.contains("\"nom\":\"Quai 7.mp3\",\"taille\":5"),
            "{list}"
        );
        let file = visit.ask("GET /fichier?nom=Quai%207.mp3", &cookie, "")?;
        assert!(file.contains("filename*=UTF-8''Quai%207.mp3") && file.ends_with("\r\n\r\nla la"));
        let away = visit.ask("GET /fichier?nom=..%2F..%2Fetc%2Fpasswd", &cookie, "")?;
        assert!(away.starts_with("HTTP/1.1 404"));
        for line in [
            "PUT /recu?nom=b&rang=3&total=2",
            "PUT /recu?nom=b&rang=0&total=0",
        ] {
            assert!(visit.ask(line, &cookie, "")?.starts_with("HTTP/1.1 400"));
        }

        // Fermée en douceur, elle ne répond plus à personne.
        visit.door.set_open(false);
        assert!(!visit.door.state().answers());
        assert!(
            visit
                .ask("GET /etat", &cookie, "")?
                .starts_with("HTTP/1.1 403")
        );
        fs::remove_dir_all(&visit.folder)
    }

    #[test]
    fn five_wrong_codes_close_it() -> io::Result<()> {
        let visit = Visit::new("essais")?;
        let code = visit.door.state().code;
        let wrong = if code == "0000" { "0001" } else { "0000" };
        for left in (0..TRIES).rev() {
            let answer = visit.ask("POST /code", "", wrong)?;
            assert!(
                answer.ends_with(&format!("{{\"essais\":{left}}}")),
                "{answer}"
            );
        }
        assert!(!visit.door.state().answers());
        assert!(
            visit
                .ask("POST /code", "", &code)?
                .starts_with("HTTP/1.1 403")
        );
        fs::remove_dir_all(&visit.folder)
    }

    #[test]
    fn other_sites_are_kept_out() -> io::Result<()> {
        let visit = Visit::new("sites")?;
        let code = visit.door.state().code;
        let answer = visit.ask("POST /code", "Origin: http://ailleurs.example\r\n", &code)?;
        assert!(answer.starts_with("HTTP/1.1 403"));
        let mut stream = TcpStream::connect(visit.door.address)?;
        stream.write_all(b"GET / HTTP/1.1\r\nHost: ailleurs.example\r\n\r\n")?;
        let mut answer = String::new();
        stream.read_to_string(&mut answer)?;
        assert!(answer.starts_with("HTTP/1.1 403"));
        assert!(!is_neighbour(IpAddr::V4(Ipv4Addr::new(203, 0, 113, 9))));
        fs::remove_dir_all(&visit.folder)
    }
}
