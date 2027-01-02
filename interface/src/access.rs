//! Accès à internet, aux fichiers reçus et au micro, donné ou refusé à chaque appli.
//!
//! Une appli sans accès ne peut pas ouvrir de prise réseau : le noyau refuse, grâce à un
//! filtre des appels système posé avant qu'elle démarre, et qu'elle ne peut pas retirer.

use std::{fs, io, mem::offset_of, path::Path};

use appli::{file, protocol::Access};
use nix::{
    errno::Errno,
    libc::{
        self, AF_UNIX, BPF_ABS, BPF_JEQ, BPF_JMP, BPF_K, BPF_LD, BPF_RET, BPF_W, EACCES,
        SECCOMP_RET_ALLOW, SECCOMP_RET_ERRNO, seccomp_data, sock_filter, sock_fprog,
    },
};

/// Ce qu'une appli ne peut pas faire sans accord.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Right {
    /// Aller sur internet.
    Internet,
    /// Lire les fichiers reçus.
    Files,
    /// Écouter le micro.
    Microphone,
}

impl Right {
    /// Tous.
    pub const ALL: [Self; 3] = [Self::Internet, Self::Files, Self::Microphone];

    /// Où les réponses sont gardées : une ligne `id oui Nom` par appli.
    pub const fn file(self) -> &'static str {
        match self {
            Self::Internet => "/data/autorisations",
            Self::Files => "/data/autorisations-fichiers",
            Self::Microphone => "/data/autorisations-micro",
        }
    }

    /// Son nom, dans le journal.
    pub const fn name(self) -> &'static str {
        match self {
            Self::Internet => "internet",
            Self::Files => "fichiers",
            Self::Microphone => "micro",
        }
    }
}

/// Ce qu'une appli a le droit de faire.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Rights {
    pub internet: Access,
    pub files: Access,
    /// Écrire aussi dans le dossier des fichiers reçus.
    pub writes: bool,
    pub microphone: Access,
    /// Lire les SMS, en envoyer, et tenir le carnet de contacts.
    pub messages: bool,
}

impl Rights {
    /// Ce que le noyau laisse faire à son programme.
    pub fn given(self) -> Given {
        let allowed = |access| access == Access::Allowed;
        Given {
            internet: allowed(self.internet),
            reads: allowed(self.files),
            writes: self.writes && allowed(self.files),
            microphone: allowed(self.microphone),
            messages: self.messages,
        }
    }
}

/// Ce que le noyau laisse faire à un programme.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[allow(clippy::struct_excessive_bools, reason = "droits sans lien entre eux")]
pub struct Given {
    pub internet: bool,
    pub reads: bool,
    pub writes: bool,
    /// Seulement lire le tuyau où arrive le son : la carte son reste à l'interface.
    pub microphone: bool,
    pub messages: bool,
}

/// Groupe qui a le droit d'ouvrir des prises réseau sur certains noyaux d'Android.
pub const INTERNET_GROUP: u32 = 3003;

/// La réponse donnée à une appli.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Grant {
    pub id: String,
    pub name: String,
    pub allowed: bool,
}

/// Toutes les réponses.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Grants(Vec<Grant>);

impl Grants {
    /// Lit le fichier. Une ligne abîmée est ignorée : l'appli redemandera.
    pub fn parse(text: &str) -> Self {
        let mut found = Self::default();
        for line in text.lines() {
            let mut words = line.splitn(3, ' ');
            if let (Some(id), Some(answer @ ("oui" | "non")), Some(name)) =
                (words.next(), words.next(), words.next())
            {
                found.set(id, name, answer == "oui");
            }
        }
        found
    }

    pub fn read(path: &Path) -> io::Result<Self> {
        fs::read_to_string(path).map(|text| Self::parse(&text))
    }

    pub fn save(&self, path: &Path) -> io::Result<()> {
        file::replace(path, self.to_text().as_bytes())
    }

    fn to_text(&self) -> String {
        let lines = self.0.iter().map(|grant| {
            let answer = if grant.allowed { "oui" } else { "non" };
            format!("{} {answer} {}\n", grant.id, grant.name)
        });
        lines.collect()
    }

    pub fn access(&self, id: &str) -> Access {
        match self.0.iter().find(|grant| grant.id == id) {
            None => Access::Unknown,
            Some(Grant { allowed: true, .. }) => Access::Allowed,
            Some(_) => Access::Refused,
        }
    }

    pub fn set(&mut self, id: &str, name: &str, allowed: bool) {
        if let Some(grant) = self.0.iter_mut().find(|grant| grant.id == id) {
            name.clone_into(&mut grant.name);
            grant.allowed = allowed;
        } else {
            self.0.push(Grant {
                id: id.to_owned(),
                name: name.to_owned(),
                allowed,
            });
        }
    }

    /// Oublie la réponse : l'appli redemandera.
    pub fn forget(&mut self, id: &str) {
        self.0.retain(|grant| grant.id != id);
    }

    pub fn all(&self) -> &[Grant] {
        &self.0
    }
}

/// Numéros qui changent selon le processeur.
#[cfg(target_arch = "arm")]
const MACHINE: u32 = 0x4000_0028;
#[cfg(target_arch = "x86_64")]
const MACHINE: u32 = 0xC000_003E;
#[cfg(target_arch = "aarch64")]
const MACHINE: u32 = 0xC000_00B7;

/// Une instruction du filtre. `yes` et `no` comptent les instructions à sauter.
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "petites constantes du noyau"
)]
const fn step(code: u32, k: u32, yes: u8, no: u8) -> sock_filter {
    sock_filter {
        code: code as u16,
        jt: yes,
        jf: no,
        k,
    }
}

const LOAD: u32 = BPF_LD | BPF_W | BPF_ABS;
const EQUAL: u32 = BPF_JMP | BPF_JEQ | BPF_K;
const END: u32 = BPF_RET | BPF_K;

#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "petites constantes du noyau"
)]
static FILTER: [sock_filter; 9] = [
    // Un appel fait pour un autre processeur aurait d'autres numéros : refusé.
    step(LOAD, offset_of!(seccomp_data, arch) as u32, 0, 0),
    step(EQUAL, MACHINE, 0, 5),
    step(LOAD, offset_of!(seccomp_data, nr) as u32, 0, 0),
    // io_uring sait ouvrir des prises sans passer par `socket`.
    step(EQUAL, libc::SYS_io_uring_setup as u32, 3, 0),
    step(EQUAL, libc::SYS_socket as u32, 0, 3),
    // Moitié basse du premier argument : ces processeurs sont petit-boutistes.
    step(LOAD, offset_of!(seccomp_data, args) as u32, 0, 0),
    step(EQUAL, AF_UNIX as u32, 1, 0),
    step(END, SECCOMP_RET_ERRNO | EACCES as u32, 0, 0),
    step(END, SECCOMP_RET_ALLOW, 0, 0),
];

/// Vrai si le noyau sait poser un filtre. Sinon, rien n'empêche une appli de se connecter.
pub fn is_enforced() -> bool {
    // SAFETY: sans filtre, prctl(2) ne fait que lire ses arguments : il échoue avec EFAULT
    // s'il connaît les filtres, et avec EINVAL sinon.
    let result = unsafe {
        libc::prctl(
            libc::PR_SET_SECCOMP,
            libc::SECCOMP_MODE_FILTER,
            std::ptr::null::<sock_fprog>(),
        )
    };
    result == -1 && Errno::last() == Errno::EFAULT
}

/// Interdit pour toujours à ce processus, et à ceux qu'il lancera, d'ouvrir une prise
/// réseau. Il faut avoir renoncé à tout nouveau privilège avant.
///
/// Peut être appelée entre fork et exec : elle n'alloue pas.
pub fn cut_network() -> io::Result<()> {
    let program = sock_fprog {
        // La taille du filtre, connue à la compilation, tient sur 16 bits.
        #[allow(clippy::cast_possible_truncation)]
        len: FILTER.len() as u16,
        filter: FILTER.as_ptr().cast_mut(),
    };
    // SAFETY: `program` et le filtre vivent pendant l'appel. Le noyau les recopie, et n'écrit
    // pas dans le filtre malgré son pointeur modifiable.
    let result = unsafe {
        libc::prctl(
            libc::PR_SET_SECCOMP,
            libc::SECCOMP_MODE_FILTER,
            &raw const program,
        )
    };
    Errno::result(result).map(drop).map_err(Into::into)
}

#[cfg(test)]
mod tests {
    use std::{
        io::ErrorKind,
        net::{TcpListener, UdpSocket},
        os::unix::net::UnixDatagram,
        thread,
    };

    use nix::sys::prctl::set_no_new_privs;

    use super::*;

    #[test]
    fn answers_survive_a_round_trip() {
        let mut grants = Grants::default();
        assert_eq!(grants.access("meteo"), Access::Unknown);
        grants.set("meteo", "Météo", true);
        grants.set("jeu", "Jeu à deux", false);
        assert_eq!(Grants::parse(&grants.to_text()), grants);
        grants.set("meteo", "Météo", false);
        assert_eq!(grants.access("meteo"), Access::Refused);
        assert_eq!(grants.all().len(), 2);
        grants.forget("meteo");
        assert_eq!(grants.access("meteo"), Access::Unknown);
        let damaged = Grants::parse("meteo\njeu peut-être Jeu\n\0\na oui\n");
        assert_eq!(damaged, Grants::default());
    }

    #[test]
    fn a_filtered_program_cannot_reach_the_network() -> io::Result<()> {
        if !is_enforced() {
            eprintln!("noyau sans filtre : essai sauté");
            return Ok(());
        }
        // Le filtre ne vaut que pour le fil qui le pose, et il part avec lui.
        let inside = thread::spawn(|| -> io::Result<_> {
            TcpListener::bind("127.0.0.1:0")?;
            set_no_new_privs()?;
            cut_network()?;
            UnixDatagram::pair()?;
            UnixDatagram::unbound()?;
            let tcp = TcpListener::bind("127.0.0.1:0").map_err(|e| e.kind());
            let udp = UdpSocket::bind("127.0.0.1:0").map_err(|e| e.kind());
            Ok((tcp.err(), udp.err()))
        });
        let refused = inside
            .join()
            .map_err(|_| io::Error::other("fil arrêté"))??;
        let denied = Some(ErrorKind::PermissionDenied);
        assert_eq!(refused, (denied, denied));
        TcpListener::bind("127.0.0.1:0").map(drop)
    }
}
