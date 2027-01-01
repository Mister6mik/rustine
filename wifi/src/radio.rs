//! Commande la radio par `nl80211`, la façon normale de parler du Wi-Fi au noyau.

use std::{
    fs, io,
    os::fd::{AsFd, BorrowedFd},
    path::Path,
    thread,
    time::Duration,
};

use nix::{net::if_::if_nametoindex, sys::socket::SockProtocol};

use crate::{
    netlink::{Announcements, Attributes, Link, attribute, attributes, command},
    scan::{self, Borne},
    wpa::{CCMP, PSK},
};

pub const INTERFACE: &str = "wlan0";

/// Famille « générique » qui donne le numéro des autres.
const CONTROL: u16 = 16;
const GET_FAMILY: u8 = 3;
const FAMILY_ID: u16 = 1;
const FAMILY_NAME: u16 = 2;
const FAMILY_GROUPS: u16 = 7;
const GROUP_NAME: u16 = 1;
const GROUP_ID: u16 = 2;

const NEW_KEY: u8 = 11;
const SET_STATION: u8 = 18;
const GET_SCAN: u8 = 32;
const TRIGGER_SCAN: u8 = 33;
const CONNECT: u8 = 46;
const ROAM: u8 = 47;
const DISCONNECT: u8 = 48;

const ATTR_IFINDEX: u16 = 3;
const ATTR_MAC: u16 = 6;
const ATTR_KEY_DATA: u16 = 7;
const ATTR_KEY_INDEX: u16 = 8;
const ATTR_KEY_CIPHER: u16 = 9;
const ATTR_KEY_SEQUENCE: u16 = 10;
const ATTR_FREQUENCY: u16 = 38;
const ATTR_ELEMENTS: u16 = 42;
const ATTR_SCAN_SSIDS: u16 = 45;
const ATTR_BSS: u16 = 47;
const ATTR_SSID: u16 = 52;
const ATTR_AUTH_TYPE: u16 = 53;
const ATTR_REASON: u16 = 54;
const ATTR_STATION_FLAGS: u16 = 67;
const ATTR_CONTROL_PORT: u16 = 68;
const ATTR_PRIVACY: u16 = 70;
const ATTR_STATUS: u16 = 72;
const ATTR_CIPHERS: u16 = 73;
const ATTR_GROUP_CIPHER: u16 = 74;
const ATTR_WPA_VERSIONS: u16 = 75;
const ATTR_IDENTIFICATIONS: u16 = 76;

const NEW_LINK: u16 = 16;
const IFF_UP: u32 = 1;
/// Une recherche complète, sur les deux bandes.
const SCAN_TIME: Duration = Duration::from_secs(5);

/// Ce que la radio annonce.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    /// La borne nous accepte.
    Joined,
    /// La borne refuse, avec ce code.
    Refused(u16),
    /// La connexion est rompue, avec ce code.
    Left(u16),
    /// La puce a changé de borne d'elle-même.
    Roamed,
}

/// La radio allumée.
pub struct Radio {
    index: u32,
    family: u16,
    link: Link,
    events: Announcements,
    /// Notre adresse.
    pub address: [u8; 6],
}

/// Vrai si le noyau a créé l'interface.
pub fn exists() -> bool {
    Path::new("/sys/class/net").join(INTERFACE).exists()
}

/// Active ou désactive l'interface réseau.
fn set_up(index: u32, up: bool) -> io::Result<()> {
    let mut body = vec![0; 4];
    body.extend(index.to_ne_bytes());
    body.extend(if up { IFF_UP } else { 0 }.to_ne_bytes());
    body.extend(IFF_UP.to_ne_bytes());
    Link::open(SockProtocol::NetlinkRoute)?.request(NEW_LINK, false, &body)?;
    Ok(())
}

/// Suites du noyau : les quatre octets de la norme, lus comme un nombre.
fn suite(suite: [u8; 4]) -> [u8; 4] {
    u32::from_be_bytes(suite).to_ne_bytes()
}

fn number<const N: usize>(data: &[u8], kind: u16) -> Option<[u8; N]> {
    attribute(data, kind)?.first_chunk().copied()
}

fn read_address() -> Option<[u8; 6]> {
    let path = Path::new("/sys/class/net").join(INTERFACE).join("address");
    let text = fs::read_to_string(path).ok()?.trim().replace(':', "");
    commun::wifi::unhex(&text)?.try_into().ok()
}

impl Radio {
    pub fn open() -> io::Result<Self> {
        let index = if_nametoindex(INTERFACE)?;
        set_up(index, true)?;
        let mut link = Link::open(SockProtocol::NetlinkGeneric)?;
        let missing = || io::Error::other("le noyau ne connaît pas nl80211");
        let name = Attributes::default().with(FAMILY_NAME, b"nl80211\0");
        let answers = link.request(CONTROL, false, &command(GET_FAMILY, &name))?;
        let about = answers
            .first()
            .and_then(|answer| answer.get(4..))
            .ok_or_else(missing)?;
        let family = number(about, FAMILY_ID).ok_or_else(missing)?;
        let groups = attribute(about, FAMILY_GROUPS).unwrap_or_default();
        let group = attributes(groups)
            .find(|(_, group)| attribute(group, GROUP_NAME) == Some(b"mlme\0"))
            .and_then(|(_, group)| number(group, GROUP_ID))
            .ok_or_else(missing)?;
        Ok(Self {
            index,
            family: u16::from_ne_bytes(family),
            link,
            events: Announcements::open(u32::from_ne_bytes(group))?,
            address: read_address().ok_or_else(|| io::Error::other("adresse illisible"))?,
        })
    }

    /// Éteint l'interface.
    pub fn close(self) -> io::Result<()> {
        set_up(self.index, false)
    }

    pub fn index(&self) -> u32 {
        self.index
    }

    fn about_us(&self) -> Attributes {
        Attributes::default().with(ATTR_IFINDEX, &self.index.to_ne_bytes())
    }

    fn order(&mut self, number: u8, attributes: &Attributes) -> io::Result<()> {
        let body = command(number, attributes);
        self.link.request(self.family, false, &body).map(drop)
    }

    /// Cherche les réseaux, du plus proche au plus lointain. Dure cinq secondes.
    pub fn scan(&mut self) -> io::Result<Vec<Borne>> {
        // Un nom vide demande à tous les réseaux de répondre.
        let everyone = Attributes::default().with(1, b"");
        let search = self.about_us().with_group(ATTR_SCAN_SSIDS, &everyone);
        match self.order(TRIGGER_SCAN, &search) {
            // Une recherche est déjà en cours : ses résultats conviennent.
            Err(e) if e.kind() == io::ErrorKind::ResourceBusy => {}
            result => result?,
        }
        thread::sleep(SCAN_TIME);
        let body = command(GET_SCAN, &self.about_us());
        let answers = self.link.request(self.family, true, &body)?;
        let bornes = answers
            .iter()
            .filter_map(|answer| scan::read(attribute(answer.get(4..)?, ATTR_BSS)?));
        Ok(scan::nearest(bornes))
    }

    /// Demande à rejoindre une borne. La réponse est un `Event`.
    pub fn connect(&mut self, borne: &Borne) -> io::Result<()> {
        let mut request = self
            .about_us()
            .with(ATTR_MAC, &borne.address)
            .with(ATTR_FREQUENCY, &borne.frequency.to_ne_bytes())
            .with(ATTR_SSID, &borne.network.name.0)
            // « Système ouvert » : l'identification WPA2 vient après.
            .with(ATTR_AUTH_TYPE, &0_u32.to_ne_bytes());
        if let Some(terms) = &borne.terms {
            request = request
                .with(ATTR_PRIVACY, &[])
                // Rien d'autre que l'identification ne passe avant `authorize`.
                .with(ATTR_CONTROL_PORT, &[])
                .with(ATTR_WPA_VERSIONS, &2_u32.to_ne_bytes())
                .with(ATTR_CIPHERS, &suite(CCMP))
                .with(ATTR_GROUP_CIPHER, &suite(terms.group))
                .with(ATTR_IDENTIFICATIONS, &suite(PSK))
                .with(ATTR_ELEMENTS, &terms.ours());
        }
        self.order(CONNECT, &request)
    }

    /// Quitte la borne.
    pub fn disconnect(&mut self) -> io::Result<()> {
        // Code 3 : l'appareil s'en va.
        let request = self.about_us().with(ATTR_REASON, &3_u16.to_ne_bytes());
        self.order(DISCONNECT, &request)
    }

    /// Chiffre les échanges avec la borne.
    pub fn set_traffic_key(&mut self, borne: [u8; 6], key: &[u8; 16]) -> io::Result<()> {
        let request = self
            .about_us()
            .with(ATTR_MAC, &borne)
            .with(ATTR_KEY_INDEX, &[0])
            .with(ATTR_KEY_CIPHER, &suite(CCMP))
            .with(ATTR_KEY_DATA, key);
        self.order(NEW_KEY, &request)
    }

    /// Déchiffre ce que la borne envoie à tous.
    pub fn set_group_key(
        &mut self,
        cipher: [u8; 4],
        index: u8,
        key: &[u8],
        sequence: [u8; 6],
    ) -> io::Result<()> {
        let request = self
            .about_us()
            .with(ATTR_KEY_INDEX, &[index])
            .with(ATTR_KEY_CIPHER, &suite(cipher))
            .with(ATTR_KEY_SEQUENCE, &sequence)
            .with(ATTR_KEY_DATA, key);
        self.order(NEW_KEY, &request)
    }

    /// Ouvre la connexion au reste du trafic, une fois les clés en place.
    pub fn authorize(&mut self, borne: [u8; 6]) -> io::Result<()> {
        // « Autorisé » : deuxième bit, dans le masque puis dans la valeur.
        const AUTHORIZED: u32 = 1 << 1;
        let flags = [AUTHORIZED.to_ne_bytes(), AUTHORIZED.to_ne_bytes()].concat();
        let request = self
            .about_us()
            .with(ATTR_MAC, &borne)
            .with(ATTR_STATION_FLAGS, &flags);
        self.order(SET_STATION, &request)
    }

    /// Ce que la radio a annoncé depuis la dernière fois.
    pub fn read_events(&self) -> io::Result<Vec<Event>> {
        let events = self.events.read()?;
        let ours = events.iter().filter(|(family, _)| *family == self.family);
        Ok(ours
            .filter_map(|(_, body)| event(body, self.index))
            .collect())
    }
}

impl AsFd for Radio {
    fn as_fd(&self) -> BorrowedFd<'_> {
        self.events.as_fd()
    }
}

/// Lit une annonce. `None` si elle ne nous concerne pas.
fn event(body: &[u8], index: u32) -> Option<Event> {
    let (number_of, about) = (*body.first()?, body.get(4..)?);
    if number(about, ATTR_IFINDEX).map(u32::from_ne_bytes) != Some(index) {
        return None;
    }
    let code = |kind| number(about, kind).map_or(0, u16::from_ne_bytes);
    match number_of {
        CONNECT => Some(match code(ATTR_STATUS) {
            0 => Event::Joined,
            status => Event::Refused(status),
        }),
        ROAM => Some(Event::Roamed),
        DISCONNECT => Some(Event::Left(code(ATTR_REASON))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_only_our_events() {
        let about = |index: u32| Attributes::default().with(ATTR_IFINDEX, &index.to_ne_bytes());
        let refused = about(3).with(ATTR_STATUS, &17_u16.to_ne_bytes());
        assert_eq!(
            event(&command(CONNECT, &refused), 3),
            Some(Event::Refused(17))
        );
        assert_eq!(event(&command(CONNECT, &about(3)), 3), Some(Event::Joined));
        let left = about(3).with(ATTR_REASON, &15_u16.to_ne_bytes());
        assert_eq!(event(&command(DISCONNECT, &left), 3), Some(Event::Left(15)));
        assert_eq!(
            event(&command(DISCONNECT, &left), 4),
            None,
            "autre interface"
        );
        assert_eq!(event(&[], 3), None);
    }
}
