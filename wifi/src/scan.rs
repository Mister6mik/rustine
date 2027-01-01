//! Cherche les réseaux alentour, avec `nl80211`.

use std::{collections::BTreeMap, io, thread, time::Duration};

use nix::{net::if_::if_nametoindex, sys::socket::SockProtocol};

use crate::netlink::{Attributes, Link, attribute};

pub const INTERFACE: &str = "wlan0";

const CONTROL: u16 = 16;
const GET_FAMILY: u8 = 3;
const FAMILY_ID: u16 = 1;
const FAMILY_NAME: u16 = 2;

const GET_SCAN: u8 = 32;
const TRIGGER_SCAN: u8 = 33;
const ATTR_IFINDEX: u16 = 3;
const ATTR_SCAN_SSIDS: u16 = 45;
const ATTR_BSS: u16 = 47;
const BSS_ID: u16 = 1;
const BSS_FREQUENCY: u16 = 2;
const BSS_CAPABILITY: u16 = 5;
const BSS_ELEMENTS: u16 = 6;
const BSS_SIGNAL: u16 = 7;

const NEW_LINK: u16 = 16;
const IFF_UP: u32 = 1;
/// Une recherche complète, sur les deux bandes.
const SCAN_TIME: Duration = Duration::from_secs(5);

/// Protection d'un réseau.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Security {
    Open,
    /// WEP ou premier WPA : trop ancien pour Rustine.
    Old,
    Wpa2,
    Wpa3,
    /// Compte d'entreprise.
    Enterprise,
}

/// Un réseau trouvé.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Network {
    pub name: String,
    /// Fréquence, en mégahertz.
    pub frequency: u32,
    /// Force du signal, en dBm.
    pub signal: i32,
    pub security: Security,
}

/// Allume l'interface réseau.
pub fn bring_up() -> io::Result<()> {
    let index = if_nametoindex(INTERFACE)?;
    let mut body = vec![0; 4];
    body.extend(index.to_ne_bytes());
    body.extend(IFF_UP.to_ne_bytes());
    body.extend(IFF_UP.to_ne_bytes());
    Link::open(SockProtocol::NetlinkRoute)?.request(NEW_LINK, false, &body)?;
    Ok(())
}

fn command(number: u8, attributes: &Attributes) -> Vec<u8> {
    let mut body = vec![number, 1, 0, 0];
    body.extend(attributes.bytes());
    body
}

/// Cherche les réseaux, du plus proche au plus lointain.
pub fn scan() -> io::Result<Vec<Network>> {
    let index = if_nametoindex(INTERFACE)?;
    let mut link = Link::open(SockProtocol::NetlinkGeneric)?;
    let name = Attributes::default().with(FAMILY_NAME, b"nl80211\0");
    let family = link.request(CONTROL, false, &command(GET_FAMILY, &name))?;
    let family = family
        .iter()
        .find_map(|answer| attribute(answer.get(4..)?, FAMILY_ID)?.first_chunk())
        .map(|id| u16::from_ne_bytes(*id))
        .ok_or_else(|| io::Error::other("le noyau ne connaît pas nl80211"))?;

    let interface = Attributes::default().with(ATTR_IFINDEX, &index.to_ne_bytes());
    // Un nom vide demande à tous les réseaux de répondre.
    let everyone = Attributes::default().with(1, b"");
    let search = interface.clone().with_group(ATTR_SCAN_SSIDS, &everyone);
    match link.request(family, false, &command(TRIGGER_SCAN, &search)) {
        // Une recherche est déjà en cours : ses résultats conviennent.
        Err(e) if e.kind() == io::ErrorKind::ResourceBusy => {}
        result => drop(result?),
    }
    thread::sleep(SCAN_TIME);
    let answers = link.request(family, true, &command(GET_SCAN, &interface))?;
    Ok(sort(answers.iter().filter_map(|answer| {
        network(attribute(answer.get(4..)?, ATTR_BSS)?)
    })))
}

/// Garde la borne la plus proche de chaque réseau.
fn sort(found: impl Iterator<Item = Network>) -> Vec<Network> {
    let mut best: BTreeMap<String, Network> = BTreeMap::new();
    for network in found {
        let known = best.get(&network.name);
        if known.is_none_or(|known| known.signal < network.signal) {
            best.insert(network.name.clone(), network);
        }
    }
    let mut networks: Vec<_> = best.into_values().collect();
    networks.sort_by_key(|network| -network.signal);
    networks
}

/// Lit une borne. Renvoie `None` si elle cache son nom.
fn network(bss: &[u8]) -> Option<Network> {
    let number = |kind| Some(u32::from_ne_bytes(*attribute(bss, kind)?.first_chunk()?));
    attribute(bss, BSS_ID)?;
    let elements = attribute(bss, BSS_ELEMENTS)?;
    let name = element(elements, 0).filter(|name| name.iter().any(|byte| *byte != 0))?;
    let capability = attribute(bss, BSS_CAPABILITY)
        .and_then(|data| data.first_chunk())
        .map_or(0, |data| u16::from_ne_bytes(*data));
    Some(Network {
        name: String::from_utf8_lossy(name).into_owned(),
        frequency: number(BSS_FREQUENCY)?,
        // En centièmes de dBm.
        signal: number(BSS_SIGNAL).map_or(-100, |signal| signal.cast_signed() / 100),
        security: security(elements, capability),
    })
}

/// Un élément annoncé par une borne : numéro, longueur, contenu.
fn element(mut data: &[u8], wanted: u8) -> Option<&[u8]> {
    while let [kind, length, rest @ ..] = data {
        let (content, next) = rest.split_at_checked(usize::from(*length))?;
        if *kind == wanted {
            return Some(content);
        }
        data = next;
    }
    None
}

fn security(elements: &[u8], capability: u16) -> Security {
    const PRIVACY: u16 = 1 << 4;
    let Some(rsn) = element(elements, 48) else {
        return if capability & PRIVACY == 0 {
            Security::Open
        } else {
            Security::Old
        };
    };
    let kinds = key_managements(rsn).unwrap_or_default();
    // 2 et 6 : mot de passe WPA2. 8 et 24 : WPA3.
    if kinds.iter().any(|kind| matches!(kind, 2 | 6)) {
        Security::Wpa2
    } else if kinds.iter().any(|kind| matches!(kind, 8 | 24)) {
        Security::Wpa3
    } else {
        Security::Enterprise
    }
}

/// Façons d'ouvrir une session acceptées par la borne (élément RSN).
fn key_managements(rsn: &[u8]) -> Option<Vec<u8>> {
    let count = |at: usize| {
        let count = rsn.get(at..)?.first_chunk()?;
        Some(usize::from(u16::from_le_bytes(*count)))
    };
    // Version, chiffrement du groupe, puis liste des chiffrements.
    let at = 8 + count(6)? * 4;
    let suites = rsn.get(at + 2..at + 2 + count(at)? * 4)?;
    let standard = suites.as_chunks::<4>().0.iter();
    Some(
        standard
            .filter_map(|suite| match suite {
                [0x00, 0x0f, 0xac, kind] => Some(*kind),
                _ => None,
            })
            .collect(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rsn(kinds: &[u8]) -> Vec<u8> {
        let mut rsn = vec![1, 0, 0, 0x0f, 0xac, 4, 1, 0, 0, 0x0f, 0xac, 4];
        rsn.extend([u8::try_from(kinds.len()).unwrap_or(0), 0]);
        rsn.extend(kinds.iter().flat_map(|kind| [0, 0x0f, 0xac, *kind]));
        rsn.extend([0, 0]);
        let mut element = vec![48, u8::try_from(rsn.len()).unwrap_or(0)];
        element.extend(rsn);
        element
    }

    #[test]
    fn recognizes_the_protection() {
        assert_eq!(security(&[], 0), Security::Open);
        assert_eq!(security(&[], 0x10), Security::Old);
        assert_eq!(security(&rsn(&[2]), 0x10), Security::Wpa2);
        // Borne mixte : WPA2 suffit.
        assert_eq!(security(&rsn(&[2, 8]), 0x10), Security::Wpa2);
        assert_eq!(security(&rsn(&[8]), 0x10), Security::Wpa3);
        assert_eq!(security(&rsn(&[1]), 0x10), Security::Enterprise);
        assert_eq!(security(&[48, 3, 1, 0, 0], 0x10), Security::Enterprise);
    }

    #[test]
    fn keeps_the_nearest_station_of_each_network() {
        let bss = |name: &[u8], signal: i32| {
            let mut elements = vec![0, u8::try_from(name.len()).unwrap_or(0)];
            elements.extend(name);
            let attributes = Attributes::default()
                .with(BSS_ID, &[2; 6])
                .with(BSS_FREQUENCY, &2412_u32.to_ne_bytes())
                .with(BSS_ELEMENTS, &elements)
                .with(BSS_SIGNAL, &(signal * 100).to_ne_bytes());
            network(attributes.bytes())
        };
        assert_eq!(bss(&[0; 8], -40), None, "nom caché");
        let all = [bss(b"loin", -80), bss(b"maison", -70), bss(b"maison", -50)];
        let names: Vec<_> = sort(all.into_iter().flatten())
            .into_iter()
            .map(|network| (network.name, network.signal))
            .collect();
        assert_eq!(
            names,
            [("maison".to_owned(), -50), ("loin".to_owned(), -80)]
        );
    }
}
