//! Lit ce qu'annoncent les bornes alentour.

use std::collections::BTreeMap;

use commun::wifi::{Name, Network, Security};

use crate::{
    netlink::attribute,
    wpa::{CCMP, TKIP, Terms},
};

const BSS_ID: u16 = 1;
const BSS_FREQUENCY: u16 = 2;
const BSS_CAPABILITY: u16 = 5;
const BSS_ELEMENTS: u16 = 6;
const BSS_SIGNAL: u16 = 7;

/// Une borne trouvée.
#[derive(Clone, Debug)]
pub struct Borne {
    /// Son réseau, tel qu'on le montre.
    pub network: Network,
    /// Son adresse.
    pub address: [u8; 6],
    /// Sa fréquence, en mégahertz.
    pub frequency: u32,
    /// Ce qu'elle demande pour WPA2. `None` si le réseau est ouvert ou n'est pas géré.
    pub terms: Option<Terms>,
}

/// Garde la borne la plus proche de chaque réseau, puis les range par distance.
pub fn nearest(found: impl Iterator<Item = Borne>) -> Vec<Borne> {
    let mut best: BTreeMap<Name, Borne> = BTreeMap::new();
    for borne in found {
        let known = best.get(&borne.network.name);
        if known.is_none_or(|known| known.network.signal < borne.network.signal) {
            best.insert(borne.network.name.clone(), borne);
        }
    }
    let mut bornes: Vec<_> = best.into_values().collect();
    bornes.sort_by_key(|borne| -borne.network.signal);
    bornes
}

/// Lit une borne. Renvoie `None` si elle cache son nom.
pub fn read(bss: &[u8]) -> Option<Borne> {
    let number = |kind| Some(u32::from_ne_bytes(*attribute(bss, kind)?.first_chunk()?));
    let elements = attribute(bss, BSS_ELEMENTS)?;
    let name = element(elements, 0)
        .filter(|name| name.len() <= 32 && name.iter().any(|byte| *byte != 0))?;
    let capability = attribute(bss, BSS_CAPABILITY)
        .and_then(|data| data.first_chunk())
        .map_or(0, |data| u16::from_ne_bytes(*data));
    let (security, terms) = security(elements, capability);
    Some(Borne {
        network: Network {
            name: Name(name.to_vec()),
            // En centièmes de dBm.
            signal: number(BSS_SIGNAL).map_or(-100, |signal| signal.cast_signed() / 100),
            security,
            known: false,
        },
        address: *attribute(bss, BSS_ID)?.first_chunk()?,
        frequency: number(BSS_FREQUENCY)?,
        terms,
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

/// Protection annoncée, et conditions de WPA2 si on peut s'y connecter.
fn security(elements: &[u8], capability: u16) -> (Security, Option<Terms>) {
    const PRIVACY: u16 = 1 << 4;
    const PSK: u8 = 2;
    const WPA3: [u8; 2] = [8, 24];
    /// « Trames de gestion protégées » exigées : surtout des bornes WPA3.
    const PROTECTED: u16 = 1 << 6;
    let Some(rsn) = element(elements, 48) else {
        let open = capability & PRIVACY == 0;
        return (if open { Security::Open } else { Security::Old }, None);
    };
    let Some((group, ciphers, kinds, flags)) = read_rsn(rsn) else {
        return (Security::Enterprise, None);
    };
    let has = |kind: u8| kinds.contains(&[0x00, 0x0f, 0xac, kind]);
    if has(PSK) && flags & PROTECTED == 0 {
        return if ciphers.contains(&CCMP) && matches!(group, CCMP | TKIP) {
            let theirs = rsn.to_vec();
            (Security::Wpa2, Some(Terms { theirs, group }))
        } else {
            (Security::Old, None)
        };
    }
    if WPA3.into_iter().any(has) || has(PSK) {
        (Security::Wpa3, None)
    } else {
        (Security::Enterprise, None)
    }
}

/// Une suite : les trois octets de son auteur, et son numéro.
type Suite = [u8; 4];

/// Lit un élément RSN : chiffrement du groupe, chiffrements, identifications et options.
fn read_rsn(rsn: &[u8]) -> Option<(Suite, &[Suite], &[Suite], u16)> {
    let number = |at: usize| Some(u16::from_le_bytes(*rsn.get(at..)?.first_chunk()?));
    let list = |at: usize| {
        let end = at + 2 + usize::from(number(at)?) * 4;
        Some((rsn.get(at + 2..end)?.as_chunks::<4>().0, end))
    };
    let group = *rsn.get(2..)?.first_chunk()?;
    let (ciphers, at) = list(6)?;
    let (kinds, at) = list(at)?;
    Some((group, ciphers, kinds, number(at).unwrap_or(0)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::netlink::Attributes;

    fn rsn(kinds: &[u8], cipher: u8, flags: u8) -> Vec<u8> {
        let mut rsn = vec![1, 0, 0, 0x0f, 0xac, 4, 1, 0, 0, 0x0f, 0xac, cipher];
        rsn.extend([u8::try_from(kinds.len()).unwrap_or(0), 0]);
        rsn.extend(kinds.iter().flat_map(|kind| [0, 0x0f, 0xac, *kind]));
        rsn.extend([flags, 0]);
        let mut element = vec![48, u8::try_from(rsn.len()).unwrap_or(0)];
        element.extend(rsn);
        element
    }

    #[test]
    fn recognizes_the_protection() {
        for (elements, capability, expected) in [
            (vec![], 0, Security::Open),
            (vec![], 0x10, Security::Old),
            (rsn(&[2], 4, 0), 0x10, Security::Wpa2),
            // Borne mixte : WPA2 suffit.
            (rsn(&[2, 8], 4, 0x80), 0x10, Security::Wpa2),
            (rsn(&[2, 8], 4, 0xc0), 0x10, Security::Wpa3),
            (rsn(&[8], 4, 0xc0), 0x10, Security::Wpa3),
            (rsn(&[2], 2, 0), 0x10, Security::Old),
            (rsn(&[1], 4, 0), 0x10, Security::Enterprise),
            (vec![48, 3, 1, 0, 0], 0x10, Security::Enterprise),
        ] {
            let (security, terms) = security(&elements, capability);
            assert_eq!(security, expected, "{elements:?}");
            assert_eq!(terms.is_some(), expected == Security::Wpa2);
        }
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
            read(attributes.bytes())
        };
        assert!(bss(&[0; 8], -40).is_none(), "nom caché");
        let all = [bss(b"loin", -80), bss(b"maison", -70), bss(b"maison", -50)];
        let names: Vec<_> = nearest(all.into_iter().flatten())
            .into_iter()
            .map(|borne| (borne.network.name.to_string(), borne.network.signal))
            .collect();
        assert_eq!(
            names,
            [("maison".to_owned(), -50), ("loin".to_owned(), -80)]
        );
    }
}
