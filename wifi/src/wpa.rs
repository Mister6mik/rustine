//! WPA2 avec mot de passe : prouve à la borne qu'on connaît le mot de passe, sans l'envoyer,
//! et reçoit les clés qui chiffrent la radio (IEEE 802.11, « four-way handshake »).
//!
//! Tout vient de la radio, donc de n'importe qui : rien n'est cru avant d'être vérifié.

use std::{fs::File, io, io::Read};

use aes_kw::KekAes128;
use hmac::{Hmac, Mac};
use sha1::Sha1;
use subtle::ConstantTimeEq;

/// Suites de chiffrement : AES (CCMP), et TKIP pour les messages de groupe de vieilles bornes.
pub const CCMP: [u8; 4] = [0x00, 0x0f, 0xac, 4];
pub const TKIP: [u8; 4] = [0x00, 0x0f, 0xac, 2];
/// Identification par mot de passe.
pub const PSK: [u8; 4] = [0x00, 0x0f, 0xac, 2];

/// Champ « informations » d'une trame.
const AES_VERSION: u16 = 2;
const VERSION_MASK: u16 = 7;
const PAIRWISE: u16 = 1 << 3;
const INSTALL: u16 = 1 << 6;
const ACK: u16 = 1 << 7;
const MIC: u16 = 1 << 8;
const SECURE: u16 = 1 << 9;
const ENCRYPTED: u16 = 1 << 12;

/// Taille d'une trame sans ses données, et place de sa signature.
const FIXED: usize = 99;
const MIC_AT: usize = 81;

type Nonce = [u8; 32];
/// Clé tirée du mot de passe. Elle suffit pour se connecter.
pub type Master = [u8; 32];

/// Calcule la clé d'un réseau. Le mot de passe fait de 8 à 63 caractères ASCII.
pub fn master(password: &str, name: &[u8]) -> Option<Master> {
    let valid = (8..=63).contains(&password.len())
        && password.bytes().all(|byte| (b' '..=b'~').contains(&byte));
    valid.then(|| pbkdf2::pbkdf2_hmac_array::<Sha1, 32>(password.as_bytes(), name, 4096))
}

/// Un message signé avec `key`. Une clé HMAC peut avoir n'importe quelle longueur.
fn sign(key: &[u8], parts: &[&[u8]]) -> [u8; 20] {
    let Ok(mut mac) = Hmac::<Sha1>::new_from_slice(key) else {
        return [0; 20];
    };
    for part in parts {
        mac.update(part);
    }
    mac.finalize().into_bytes().into()
}

/// Clés d'une session.
#[derive(Clone, PartialEq, Eq)]
struct Keys {
    /// Signe les trames.
    confirm: [u8; 16],
    /// Chiffre les clés de groupe.
    encrypt: [u8; 16],
    /// Chiffre la radio.
    traffic: [u8; 16],
}

impl Keys {
    fn new(master: &Master, addresses: [[u8; 6]; 2], nonces: [&Nonce; 2]) -> Self {
        let [a, b] = addresses;
        let [n, m] = nonces;
        let seed = [a.min(b).as_slice(), a.max(b).as_slice(), n.min(m), n.max(m)].concat();
        let block = |count: u8| sign(master, &[b"Pairwise key expansion\0", &seed, &[count]]);
        let all = [block(0), block(1), block(2)].concat();
        let part = |n: usize| all.as_chunks().0.get(n).copied().unwrap_or_default();
        Self {
            confirm: part(0),
            encrypt: part(1),
            traffic: part(2),
        }
    }
}

/// Ce qu'il faut faire après avoir reçu une trame, dans l'ordre.
#[derive(Debug, PartialEq, Eq)]
pub enum Step {
    /// Envoyer une trame à la borne.
    Send(Vec<u8>),
    /// Chiffrer désormais avec cette clé.
    Traffic([u8; 16]),
    /// Clé des messages envoyés à tous.
    Group {
        index: u8,
        key: Vec<u8>,
        /// Numéro du dernier message, pour refuser les anciens.
        sequence: [u8; 6],
    },
}

/// Une trame découpée.
struct Frame<'a> {
    information: u16,
    replay: u64,
    nonce: Nonce,
    sequence: [u8; 6],
    mic: [u8; 16],
    data: &'a [u8],
    /// La trame entière, sans ce qui dépasse.
    whole: &'a [u8],
}

fn array<const N: usize>(data: &[u8], at: usize) -> Option<[u8; N]> {
    data.get(at..)?.first_chunk().copied()
}

impl<'a> Frame<'a> {
    fn parse(data: &'a [u8]) -> Option<Self> {
        // Type 3 : clé. Descripteur 2 : WPA2.
        let [_, 3, high, low, 2, ..] = *data else {
            return None;
        };
        let length = 4 + usize::from(u16::from_be_bytes([high, low]));
        let whole = data.get(..length)?;
        let size = usize::from(u16::from_be_bytes(array(whole, 97)?));
        Some(Self {
            information: u16::from_be_bytes(array(whole, 5)?),
            replay: u64::from_be_bytes(array(whole, 9)?),
            nonce: array(whole, 17)?,
            sequence: array(whole, 65)?,
            mic: array(whole, MIC_AT)?,
            data: whole.get(FIXED..FIXED.checked_add(size)?)?,
            whole,
        })
    }

    fn is_signed_with(&self, keys: &Keys) -> bool {
        let (Some(before), Some(after)) = (self.whole.get(..MIC_AT), self.whole.get(MIC_AT + 16..))
        else {
            return false;
        };
        let wanted = sign(&keys.confirm, &[before, &[0; 16], after]);
        wanted
            .first_chunk::<16>()
            .is_some_and(|wanted| bool::from(wanted.ct_eq(&self.mic)))
    }
}

/// Construit une réponse signée.
fn reply(keys: &Keys, information: u16, replay: u64, nonce: &Nonce, data: &[u8]) -> Vec<u8> {
    let mut frame = vec![1, 3];
    // Nos données sont le seul élément RSN : 22 octets au plus.
    let size = u16::try_from(data.len()).unwrap_or(0);
    frame.extend((95 + size).to_be_bytes());
    frame.push(2);
    frame.extend((information | MIC | AES_VERSION).to_be_bytes());
    frame.extend([0; 2]);
    frame.extend(replay.to_be_bytes());
    frame.extend(nonce);
    // Vecteur, séquence et identifiant, sans usage ici.
    frame.extend([0; 32]);
    let signature = sign(
        &keys.confirm,
        &[&frame, &[0; 16], &size.to_be_bytes(), data],
    );
    frame.extend(signature.iter().take(16));
    frame.extend(size.to_be_bytes());
    frame.extend(data);
    frame
}

/// Ce que la borne annonce, et ce qu'on lui a répondu.
#[derive(Clone, Debug)]
pub struct Terms {
    /// Élément RSN de la borne, sans son en-tête.
    pub theirs: Vec<u8>,
    /// Chiffrement des messages de groupe.
    pub group: [u8; 4],
}

impl Terms {
    /// Notre élément RSN complet : même chiffrement de groupe, AES et mot de passe.
    pub fn ours(&self) -> Vec<u8> {
        let mut element = vec![48, 20, 1, 0];
        element.extend(self.group);
        element.extend([1, 0]);
        element.extend(CCMP);
        element.extend([1, 0]);
        element.extend(PSK);
        element.extend([0, 0]);
        element
    }
}

/// La conversation avec une borne.
pub struct Handshake {
    master: Master,
    /// Adresses de la borne et du téléphone.
    addresses: [[u8; 6]; 2],
    terms: Terms,
    /// Nombres tirés au sort par la borne puis par nous, et les clés qui en découlent.
    offer: Option<(Nonce, Nonce, Keys)>,
    /// Clés prouvées par la borne et installées.
    keys: Option<Keys>,
    group: Option<(u8, Vec<u8>)>,
    /// Compteur de la dernière trame vérifiée : il doit toujours monter.
    replay: Option<u64>,
}

impl Handshake {
    pub fn new(master: Master, borne: [u8; 6], phone: [u8; 6], terms: Terms) -> Self {
        Self {
            master,
            addresses: [borne, phone],
            terms,
            offer: None,
            keys: None,
            group: None,
            replay: None,
        }
    }

    /// Vrai si la borne a prouvé qu'elle connaît aussi le mot de passe.
    pub fn is_done(&self) -> bool {
        self.keys.is_some()
    }

    /// Traite une trame. Une trame fausse ou rejouée est ignorée.
    pub fn receive(&mut self, data: &[u8]) -> io::Result<Vec<Step>> {
        let Some(frame) = Frame::parse(data) else {
            return Ok(Vec::new());
        };
        if frame.information & ACK == 0 || frame.information & VERSION_MASK != AES_VERSION {
            return Ok(Vec::new());
        }
        if frame.information & MIC == 0 {
            return if frame.information & PAIRWISE == 0 {
                Ok(Vec::new())
            } else {
                self.first(&frame)
            };
        }
        // Une trame déjà vérifiée ne compte pas deux fois.
        if self.replay.is_some_and(|last| frame.replay <= last) {
            return Ok(Vec::new());
        }
        if frame.information & PAIRWISE == 0 {
            Ok(self.new_group(&frame).unwrap_or_default())
        } else {
            self.third(&frame)
        }
    }

    /// Message 1 : la borne envoie son nombre, on répond avec le nôtre.
    fn first(&mut self, frame: &Frame<'_>) -> io::Result<Vec<Step>> {
        // Répété, ce message garde le même nombre : en changer changerait les clés.
        let (ours, keys) = match &self.offer {
            Some((theirs, ours, keys)) if *theirs == frame.nonce => (*ours, keys.clone()),
            _ => {
                let mut ours = [0; 32];
                File::open("/dev/urandom")?.read_exact(&mut ours)?;
                let keys = Keys::new(&self.master, self.addresses, [&frame.nonce, &ours]);
                self.offer = Some((frame.nonce, ours, keys.clone()));
                (ours, keys)
            }
        };
        let information = PAIRWISE | (frame.information & SECURE);
        let answer = reply(&keys, information, frame.replay, &ours, &self.terms.ours());
        Ok(vec![Step::Send(answer)])
    }

    /// Message 3 : la borne prouve qu'elle a les mêmes clés, et donne celle du groupe.
    fn third(&mut self, frame: &Frame<'_>) -> io::Result<Vec<Step>> {
        let Some((theirs, _, keys)) = &self.offer else {
            return Ok(Vec::new());
        };
        if frame.information & INSTALL == 0
            || frame.information & ENCRYPTED == 0
            || *theirs != frame.nonce
            || !frame.is_signed_with(keys)
        {
            return Ok(Vec::new());
        }
        let keys = keys.clone();
        let Some(data) = unwrap(&keys, frame.data) else {
            return Ok(Vec::new());
        };
        // L'annonce reçue par radio n'était pas signée : celle-ci l'est. Une différence
        // trahit quelqu'un qui voudrait affaiblir la connexion.
        if element(&data, |kind, _| kind == 48) != Some(self.terms.theirs.as_slice()) {
            return Err(io::Error::other("la borne n'est pas celle qui s'annonce"));
        }
        let Some(group) = read_group(&data, self.terms.group) else {
            return Err(io::Error::other("clé de groupe absente"));
        };
        self.replay = Some(frame.replay);
        let information = PAIRWISE | SECURE;
        let answer = reply(&keys, information, frame.replay, &[0; 32], &[]);
        let mut steps = vec![Step::Send(answer)];
        // Une clé déjà installée ne l'est jamais deux fois : ses compteurs repartiraient de
        // zéro, et le chiffrement avec (attaque « KRACK »).
        if self.keys.as_ref() != Some(&keys) {
            steps.push(Step::Traffic(keys.traffic));
            self.keys = Some(keys);
        }
        steps.extend(self.install_group(group, frame.sequence));
        Ok(steps)
    }

    /// La borne change la clé du groupe, en général toutes les heures.
    fn new_group(&mut self, frame: &Frame<'_>) -> Option<Vec<Step>> {
        let keys = self.keys.clone()?;
        if frame.information & ENCRYPTED == 0 || !frame.is_signed_with(&keys) {
            return None;
        }
        let group = read_group(&unwrap(&keys, frame.data)?, self.terms.group)?;
        self.replay = Some(frame.replay);
        let answer = reply(&keys, SECURE, frame.replay, &[0; 32], &[]);
        let mut steps = vec![Step::Send(answer)];
        steps.extend(self.install_group(group, frame.sequence));
        Some(steps)
    }

    fn install_group(&mut self, group: (u8, Vec<u8>), sequence: [u8; 6]) -> Option<Step> {
        if self.group.as_ref() == Some(&group) {
            return None;
        }
        self.group = Some(group.clone());
        let (index, key) = group;
        Some(Step::Group {
            index,
            key,
            sequence,
        })
    }
}

/// Déchiffre les données d'une trame.
fn unwrap(keys: &Keys, data: &[u8]) -> Option<Vec<u8>> {
    let mut clear = vec![0; data.len().checked_sub(8)?];
    KekAes128::from(keys.encrypt)
        .unwrap(data, &mut clear)
        .ok()?;
    Some(clear)
}

/// Contenu du premier élément accepté par `wanted`.
fn element(mut data: &[u8], wanted: impl Fn(u8, &[u8]) -> bool) -> Option<&[u8]> {
    while let [kind, length, rest @ ..] = data {
        let (content, next) = rest.split_at_checked(usize::from(*length))?;
        if wanted(*kind, content) {
            return Some(content);
        }
        data = next;
    }
    None
}

/// Numéro et valeur de la clé de groupe.
fn read_group(data: &[u8], cipher: [u8; 4]) -> Option<(u8, Vec<u8>)> {
    const GROUP_KEY: [u8; 4] = [0x00, 0x0f, 0xac, 1];
    let content = element(data, |kind, content| {
        kind == 221 && content.starts_with(&GROUP_KEY)
    })?;
    let [index, _, key @ ..] = content.get(4..)? else {
        return None;
    };
    let mut key = key.to_vec();
    match (cipher, key.as_mut_slice()) {
        (CCMP, key) if key.len() == 16 => {}
        (TKIP, key) if key.len() == 32 => {
            // Le noyau range les deux clés de signature dans l'autre ordre.
            let (_, signatures) = key.split_at_mut(16);
            signatures.rotate_left(8);
        }
        _ => return None,
    }
    Some((index & 3, key))
}

#[cfg(test)]
mod tests {
    use super::*;

    const BORNE: [u8; 6] = [2, 0, 0, 0, 1, 0];
    const PHONE: [u8; 6] = [2, 0, 0, 0, 0, 0];

    #[test]
    fn the_password_gives_the_key_of_the_standard() {
        // Exemples d'IEEE 802.11, annexe J.4.2.
        let key = |password, name: &str| {
            master(password, name.as_bytes()).map(|key| commun::wifi::hex(&key))
        };
        assert_eq!(
            key("password", "IEEE").as_deref(),
            Some("f42c6fc52df0ebef9ebb4b90b38a5f902e83fe1b135a70e23aed762e9710a12e")
        );
        assert_eq!(
            key("ThisIsAPassword", "ThisIsASSID").as_deref(),
            Some("0dc0d6eb90555ed6419756b9a15ec3e3209b63df707dd508d14581f8982721af")
        );
        assert_eq!(key("court", "IEEE"), None);
        assert_eq!(key("mot de passé", "IEEE"), None);
    }

    /// Une borne de poche, pour converser avec `Handshake`.
    struct Station {
        master: Master,
        nonce: Nonce,
        keys: Option<Keys>,
        terms: Terms,
    }

    impl Station {
        fn new() -> Self {
            Self {
                master: [7; 32],
                nonce: [9; 32],
                keys: None,
                terms: Terms {
                    theirs: vec![1, 0, 0, 0x0f, 0xac, 4],
                    group: CCMP,
                },
            }
        }

        fn phone(&self) -> Handshake {
            Handshake::new(self.master, BORNE, PHONE, self.terms.clone())
        }

        fn frame(&self, information: u16, replay: u64, clear: &[u8]) -> Vec<u8> {
            let none = Keys::new(&[0; 32], [BORNE; 2], [&[0; 32]; 2]);
            let keys = self.keys.as_ref().unwrap_or(&none);
            let mut data = vec![0; if clear.is_empty() { 0 } else { clear.len() + 8 }];
            if !clear.is_empty() {
                let wrapped = KekAes128::from(keys.encrypt).wrap(clear, &mut data);
                assert!(wrapped.is_ok());
            }
            // `reply` signe toujours ; le premier message ne l'est pas.
            let mut frame = reply(keys, information | ACK, replay, &self.nonce, &data);
            if information & INSTALL == 0 && information & PAIRWISE != 0 {
                let unsigned = (information | ACK | AES_VERSION).to_be_bytes();
                frame.splice(5..7, unsigned);
            }
            frame
        }

        fn first(&self, replay: u64) -> Vec<u8> {
            self.frame(PAIRWISE, replay, &[])
        }

        fn third(&self, replay: u64, key: u8) -> Vec<u8> {
            let mut data = vec![48, 6];
            data.extend(&self.terms.theirs);
            data.extend([221, 22, 0, 0x0f, 0xac, 1, 1, 0]);
            data.extend([key; 16]);
            data.extend([0xdd, 0]);
            data.resize(data.len().next_multiple_of(8), 0);
            let information = PAIRWISE | INSTALL | SECURE | ENCRYPTED;
            self.frame(information, replay, &data)
        }

        /// Lit le message 2, et en tire les clés.
        fn learn(&mut self, steps: &[Step]) {
            let [Step::Send(answer)] = steps else {
                panic!("une seule réponse attendue");
            };
            let frame = Frame::parse(answer);
            let nonce = frame.as_ref().map_or_default(|frame| frame.nonce);
            let keys = Keys::new(&self.master, [BORNE, PHONE], [&nonce, &self.nonce]);
            assert!(frame.is_some_and(
                |frame| frame.is_signed_with(&keys) && frame.data == self.terms.ours()
            ));
            self.keys = Some(keys);
        }
    }

    #[test]
    fn installs_each_key_once() -> io::Result<()> {
        let mut station = Station::new();
        let mut phone = station.phone();
        let steps = phone.receive(&station.first(1))?;
        station.learn(&steps);
        // Le message 1 répété garde les mêmes clés.
        assert_eq!(
            phone.receive(&station.first(2))?,
            steps_with_replay(&steps, &station, 2)
        );
        let steps = phone.receive(&station.third(3, 5))?;
        let traffic = station.keys.as_ref().map(|keys| keys.traffic);
        assert!(matches!(steps.as_slice(), [
            Step::Send(_),
            Step::Traffic(key),
            Step::Group { index: 1, key: group, .. },
        ] if Some(*key) == traffic && *group == [5; 16]));
        assert!(phone.is_done());
        // Répété avec un nouveau compteur, le message 3 a une réponse mais pas de clé.
        let again = phone.receive(&station.third(4, 5))?;
        assert!(matches!(again.as_slice(), [Step::Send(_)]), "{again:?}");
        assert_eq!(phone.receive(&station.third(4, 5))?, [], "déjà vu");
        Ok(())
    }

    /// La même réponse, pour un autre compteur.
    fn steps_with_replay(steps: &[Step], station: &Station, replay: u64) -> Vec<Step> {
        let nonce = match steps {
            [Step::Send(answer)] => Frame::parse(answer).map(|frame| frame.nonce),
            _ => None,
        };
        let (Some(nonce), Some(keys)) = (nonce, &station.keys) else {
            return Vec::new();
        };
        vec![Step::Send(reply(
            keys,
            PAIRWISE,
            replay,
            &nonce,
            &station.terms.ours(),
        ))]
    }

    #[test]
    fn refuses_a_wrong_or_damaged_message() -> io::Result<()> {
        let mut station = Station::new();
        let mut phone = station.phone();
        station.learn(&phone.receive(&station.first(1))?);
        let good = station.third(2, 5);
        for at in 0..good.len() {
            let mut bad = good.clone();
            if let Some(byte) = bad.get_mut(at) {
                *byte ^= 1;
            }
            // Sans sa signature, il passe pour un message 1 : y répondre est sans danger.
            let steps = phone.receive(&bad).unwrap_or_default();
            let harmless = steps.iter().all(|step| matches!(step, Step::Send(_)));
            assert!(harmless, "octet {at}");
            let cut = good.get(..at).unwrap_or_default();
            assert_eq!(phone.receive(cut)?, [], "coupé à {at}");
        }
        assert!(!phone.is_done());
        // Borne qui connaît le mot de passe, mais dont l'annonce a été changée en route.
        station.terms.theirs = vec![1, 0, 0, 0x0f, 0xac, 2];
        assert!(phone.receive(&station.third(3, 5)).is_err());
        assert!(!phone.is_done());
        Ok(())
    }
}
