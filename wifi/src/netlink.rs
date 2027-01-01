//! Messages `netlink`, la façon de parler du réseau avec le noyau.

use std::{
    io,
    os::fd::{AsFd, AsRawFd, BorrowedFd, OwnedFd},
};

use nix::{
    errno::Errno,
    libc,
    sys::{
        socket::{
            AddressFamily, MsgFlags, NetlinkAddr, SockFlag, SockProtocol, SockType, bind, recv,
            send, setsockopt, socket, sockopt::ReceiveTimeout,
        },
        time::{TimeVal, TimeValLike},
    },
};

const REQUEST: u16 = 0x1;
const ACK: u16 = 0x4;
const DUMP: u16 = 0x300;
const ERROR: u16 = 2;
const DONE: u16 = 3;
const HEADER: usize = 16;
/// Enlève les deux bits qui décrivent un attribut, et non son numéro.
const KIND: u16 = 0x3fff;

/// Attributs d'un message : chacun a un numéro et un contenu.
#[derive(Clone, Debug, Default)]
pub struct Attributes(Vec<u8>);

impl Attributes {
    /// Ajoute un attribut.
    #[must_use]
    pub fn with(mut self, kind: u16, data: &[u8]) -> Self {
        // Nos attributs sont courts. Un contenu trop long serait refusé par le noyau.
        let length = u16::try_from(data.len() + 4).unwrap_or(0);
        self.0.extend(length.to_ne_bytes());
        self.0.extend(kind.to_ne_bytes());
        self.0.extend(data);
        self.0.resize(self.0.len().next_multiple_of(4), 0);
        self
    }

    /// Les octets à envoyer.
    pub fn bytes(&self) -> &[u8] {
        &self.0
    }

    /// Ajoute un attribut qui en contient d'autres.
    #[must_use]
    pub fn with_group(self, kind: u16, inner: &Self) -> Self {
        self.with(kind | 0x8000, &inner.0)
    }
}

/// Parcourt les attributs reçus. Une fin abîmée arrête la lecture.
pub fn attributes(mut data: &[u8]) -> impl Iterator<Item = (u16, &[u8])> {
    std::iter::from_fn(move || {
        let (length, rest) = data.split_first_chunk()?;
        let length = usize::from(u16::from_ne_bytes(*length));
        let kind = u16::from_ne_bytes(*rest.first_chunk()?) & KIND;
        let content = data.get(4..length)?;
        data = data.get(length.next_multiple_of(4)..).unwrap_or_default();
        Some((kind, content))
    })
}

/// Contenu du premier attribut de ce numéro.
pub fn attribute(data: &[u8], kind: u16) -> Option<&[u8]> {
    attributes(data).find_map(|(found, content)| (found == kind).then_some(content))
}

/// Une demande ou une réponse de la famille « générique » : numéro, version, attributs.
pub fn command(number: u8, attributes: &Attributes) -> Vec<u8> {
    let mut body = vec![number, 1, 0, 0];
    body.extend(attributes.bytes());
    body
}

/// Une conversation avec le noyau.
pub struct Link {
    socket: OwnedFd,
    sequence: u32,
}

impl Link {
    /// Ouvre une conversation : `NetlinkRoute` pour les interfaces, `NetlinkGeneric` pour le Wi-Fi.
    pub fn open(protocol: SockProtocol) -> io::Result<Self> {
        let socket = socket(
            AddressFamily::Netlink,
            SockType::Raw,
            SockFlag::SOCK_CLOEXEC,
            protocol,
        )?;
        bind(socket.as_raw_fd(), &NetlinkAddr::new(0, 0))?;
        // Le noyau répond aussitôt : au-delà, quelque chose est cassé.
        setsockopt(&socket, ReceiveTimeout, &TimeVal::seconds(10))?;
        Ok(Self {
            socket,
            sequence: 0,
        })
    }

    /// Envoie une demande et attend sa confirmation. Renvoie le contenu des réponses.
    pub fn request(&mut self, kind: u16, list: bool, body: &[u8]) -> io::Result<Vec<Vec<u8>>> {
        self.sequence += 1;
        let flags = REQUEST | if list { DUMP } else { ACK };
        let length = u32::try_from(HEADER + body.len()).map_err(io::Error::other)?;
        let mut message = length.to_ne_bytes().to_vec();
        message.extend(kind.to_ne_bytes());
        message.extend(flags.to_ne_bytes());
        message.extend(self.sequence.to_ne_bytes());
        message.extend([0; 4]);
        message.extend(body);
        send(self.socket.as_raw_fd(), &message, MsgFlags::empty())?;

        let (mut answers, mut buffer) = (Vec::new(), vec![0; 64 << 10]);
        loop {
            let length = recv(self.socket.as_raw_fd(), &mut buffer, MsgFlags::empty())?;
            let received = buffer.get(..length).unwrap_or_default();
            if read(received, self.sequence, &mut answers)? {
                return Ok(answers);
            }
        }
    }
}

/// Ce que le noyau annonce de lui-même.
pub struct Announcements(OwnedFd);

impl Announcements {
    /// S'abonne à un groupe d'annonces de la famille « générique ».
    pub fn open(group: u32) -> io::Result<Self> {
        let socket = socket(
            AddressFamily::Netlink,
            SockType::Raw,
            SockFlag::SOCK_CLOEXEC | SockFlag::SOCK_NONBLOCK,
            SockProtocol::NetlinkGeneric,
        )?;
        bind(socket.as_raw_fd(), &NetlinkAddr::new(0, 0))?;
        let length = libc::socklen_t::try_from(size_of::<u32>()).map_err(io::Error::other)?;
        // SAFETY: la prise est ouverte, et le noyau lit `length` octets de `group`.
        let result = unsafe {
            libc::setsockopt(
                socket.as_raw_fd(),
                libc::SOL_NETLINK,
                libc::NETLINK_ADD_MEMBERSHIP,
                (&raw const group).cast(),
                length,
            )
        };
        Errno::result(result)?;
        Ok(Self(socket))
    }

    /// Annonces arrivées depuis la dernière lecture : leur famille et leur contenu.
    pub fn read(&self) -> io::Result<Vec<(u16, Vec<u8>)>> {
        let (mut found, mut buffer) = (Vec::new(), vec![0; 64 << 10]);
        loop {
            match recv(self.0.as_raw_fd(), &mut buffer, MsgFlags::empty()) {
                Ok(length) => {
                    let mut data = buffer.get(..length).unwrap_or_default();
                    while let Some((kind, _, body, rest)) = next(data)? {
                        found.push((kind, body.to_vec()));
                        data = rest;
                    }
                }
                Err(Errno::EAGAIN) => return Ok(found),
                // Trop d'annonces d'un coup : certaines sont perdues, la suite reste lisible.
                Err(Errno::ENOBUFS | Errno::EINTR) => {}
                Err(e) => return Err(e.into()),
            }
        }
    }
}

impl AsFd for Announcements {
    fn as_fd(&self) -> BorrowedFd<'_> {
        self.0.as_fd()
    }
}

/// Un message : son type, son numéro, son contenu, puis les messages suivants.
type Part<'a> = (u16, u32, &'a [u8], &'a [u8]);

/// Découpe le premier message. `None` s'il n'y en a plus.
fn next(data: &[u8]) -> io::Result<Option<Part<'_>>> {
    let Some((header, _)) = data.split_first_chunk::<HEADER>() else {
        return Ok(None);
    };
    let [l0, l1, l2, l3, k0, k1, _, _, s0, s1, s2, s3, ..] = *header;
    let length = u32::from_ne_bytes([l0, l1, l2, l3]);
    let length = usize::try_from(length).map_err(io::Error::other)?;
    let body = data
        .get(HEADER..length)
        .ok_or_else(|| io::Error::other("message du noyau incomplet"))?;
    let rest = data.get(length.next_multiple_of(4)..).unwrap_or_default();
    let (kind, sequence) = (
        u16::from_ne_bytes([k0, k1]),
        u32::from_ne_bytes([s0, s1, s2, s3]),
    );
    Ok(Some((kind, sequence, body, rest)))
}

/// Range les réponses reçues. Renvoie `true` quand le noyau a tout dit.
fn read(mut data: &[u8], sequence: u32, answers: &mut Vec<Vec<u8>>) -> io::Result<bool> {
    while let Some((kind, number, body, rest)) = next(data)? {
        if number == sequence {
            match kind {
                DONE => return Ok(true),
                ERROR => {
                    let code = body.first_chunk().map_or(0, |c| i32::from_ne_bytes(*c));
                    return match code {
                        0 => Ok(true),
                        code => Err(io::Error::from_raw_os_error(code.saturating_neg())),
                    };
                }
                _ => answers.push(body.to_vec()),
            }
        }
        data = rest;
    }
    Ok(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn attributes_survive_a_round_trip() {
        let inner = Attributes::default().with(1, b"abc");
        let all = Attributes::default()
            .with(7, b"12345")
            .with_group(9, &inner);
        assert_eq!(attribute(&all.0, 7), Some(b"12345".as_slice()));
        let group = attribute(&all.0, 9).unwrap_or_default();
        assert_eq!(attribute(group, 1), Some(b"abc".as_slice()));
        assert_eq!(attribute(&all.0, 8), None);
        for length in 0..all.0.len() {
            // Un message coupé ne doit ni planter ni tourner sans fin.
            assert!(attributes(all.0.get(..length).unwrap_or_default()).count() < 3);
        }
    }

    #[test]
    fn stops_at_the_end_or_at_an_error() {
        let message = |kind: u16, body: &[u8]| {
            let mut data = u32::try_from(16 + body.len())
                .unwrap_or(0)
                .to_ne_bytes()
                .to_vec();
            data.extend(kind.to_ne_bytes());
            data.extend([0; 2]);
            data.extend(5_u32.to_ne_bytes());
            data.extend([0; 4]);
            data.extend(body);
            data
        };
        let mut answers = Vec::new();
        let both = [message(20, b"bssx"), message(DONE, &[0; 4])].concat();
        assert!(read(&both, 5, &mut answers).is_ok_and(|done| done));
        assert_eq!(answers, [b"bssx"]);
        let busy = message(ERROR, &(-16_i32).to_ne_bytes());
        let error = read(&busy, 5, &mut answers).err();
        assert_eq!(error.and_then(|e| e.raw_os_error()), Some(16));
        // La réponse à une autre demande est ignorée.
        assert!(read(&busy, 6, &mut answers).is_ok_and(|done| !done));
    }
}
