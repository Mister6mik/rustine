//! Trames brutes échangées avec la borne avant d'avoir une adresse IP.

use std::{
    io,
    os::fd::{AsFd, AsRawFd, BorrowedFd, FromRawFd, OwnedFd},
};

use nix::{errno::Errno, libc};

/// Trames d'identification (« EAPOL »).
const IDENTIFICATION: u16 = 0x888e;

/// Une prise qui ne reçoit que les trames d'identification.
pub struct Packets {
    socket: OwnedFd,
    interface: i32,
}

/// Petit numéro, qui tient dans le type de l'adresse.
#[allow(clippy::cast_possible_truncation)]
const FAMILY: libc::sa_family_t = libc::AF_PACKET as libc::sa_family_t;

fn place(interface: i32, to: [u8; 6]) -> libc::sockaddr_ll {
    let mut address = [0; 8];
    for (place, byte) in address.iter_mut().zip(to) {
        *place = byte;
    }
    libc::sockaddr_ll {
        sll_family: FAMILY,
        sll_protocol: IDENTIFICATION.to_be(),
        sll_ifindex: interface,
        sll_hatype: 0,
        sll_pkttype: 0,
        sll_halen: 6,
        sll_addr: address,
    }
}

/// Taille de `sockaddr_ll`, qui tient largement dans ce type.
#[allow(clippy::cast_possible_truncation)]
const PLACE: libc::socklen_t = size_of::<libc::sockaddr_ll>() as libc::socklen_t;

impl Packets {
    pub fn open(interface: u32) -> io::Result<Self> {
        let interface = i32::try_from(interface).map_err(io::Error::other)?;
        let kind = libc::SOCK_DGRAM | libc::SOCK_CLOEXEC | libc::SOCK_NONBLOCK;
        // SAFETY: cet appel ne prend que des entiers.
        let socket = unsafe { libc::socket(libc::AF_PACKET, kind, IDENTIFICATION.to_be().into()) };
        let socket = Errno::result(socket)?;
        // SAFETY: le descripteur vient d'être créé et n'appartient à personne d'autre.
        let socket = unsafe { OwnedFd::from_raw_fd(socket) };
        let here = place(interface, [0; 6]);
        // SAFETY: la prise est ouverte, et `here` est une adresse complète de `PLACE` octets.
        let bound = unsafe { libc::bind(socket.as_raw_fd(), (&raw const here).cast(), PLACE) };
        Errno::result(bound)?;
        Ok(Self { socket, interface })
    }

    /// Trame suivante et son expéditeur, s'il y en a une.
    pub fn read(&self) -> io::Result<Option<([u8; 6], Vec<u8>)>> {
        let mut data = vec![0_u8; 2048];
        let (mut from, mut length) = (place(0, [0; 6]), PLACE);
        // SAFETY: le noyau écrit au plus `data.len()` octets dans `data`, et au plus
        // `length` octets dans `from`, qui accepte n'importe quelle valeur.
        let received = unsafe {
            libc::recvfrom(
                self.socket.as_raw_fd(),
                data.as_mut_ptr().cast(),
                data.len(),
                0,
                (&raw mut from).cast(),
                &raw mut length,
            )
        };
        match Errno::result(received) {
            Ok(received) => {
                data.truncate(usize::try_from(received).map_err(io::Error::other)?);
                let from = from.sll_addr.first_chunk().copied().unwrap_or_default();
                Ok(Some((from, data)))
            }
            Err(Errno::EAGAIN | Errno::EINTR) => Ok(None),
            Err(e) => Err(e.into()),
        }
    }

    pub fn send(&self, to: [u8; 6], data: &[u8]) -> io::Result<()> {
        let to = place(self.interface, to);
        // SAFETY: le noyau ne fait que lire `data` et `to`, avec leurs vraies longueurs.
        let sent = unsafe {
            libc::sendto(
                self.socket.as_raw_fd(),
                data.as_ptr().cast(),
                data.len(),
                0,
                (&raw const to).cast(),
                PLACE,
            )
        };
        Errno::result(sent)?;
        Ok(())
    }
}

impl AsFd for Packets {
    fn as_fd(&self) -> BorrowedFd<'_> {
        self.socket.as_fd()
    }
}
