//! Messages échangés entre l'interface et une appli.
//!
//! Ils passent par une prise `SOCK_SEQPACKET`, qui garde les limites de chaque message :
//! c'est l'entrée standard de l'appli. L'image passe par un fichier en mémoire, qui est sa
//! sortie standard : 3 octets par pixel, sans espace entre les lignes.
//!
//! L'appli écrit les lignes changées, puis envoie [`FromApp::Frame`]. Elle n'y touche plus
//! jusqu'à [`ToApp::Shown`].

use std::{
    io,
    ops::Range,
    os::fd::{AsRawFd, BorrowedFd},
};

use nix::{
    errno::Errno,
    sys::socket::{MsgFlags, recv, send},
};

use crate::{
    alarm::Alarm,
    canvas::at,
    icons::{self, Icon},
    theme::{Look, Size},
    widgets::{Phase, Touch},
};

/// Variable d'environnement qui donne la taille de l'image, par exemple `720x1384`.
pub const SIZE: &str = "RUSTINE_ECRAN";
/// Taille maximale d'un message, en octets.
const LIMIT: usize = 256;
/// Variable d'environnement qui dit si l'appli peut aller sur internet : `oui` ou `non`.
/// Absente, la question n'a pas encore été posée.
pub const INTERNET: &str = "RUSTINE_INTERNET";

/// Variable d'environnement qui donne le numéro du descripteur où l'appli écrit ce qu'elle
/// joue. Absente avant Rustine 23. Voir [`audio`](crate::audio).
pub const SOUND: &str = "RUSTINE_SON";

/// Variable d'environnement qui dit si l'appli peut ouvrir le dossier [`RECEIVED`] : `oui` ou
/// `non`. Absente, la question n'a pas encore été posée.
pub const FILES: &str = "RUSTINE_FICHIERS";
/// Variable d'environnement qui dit si l'appli peut écouter le micro : `oui`, `non`, ou `demander`
/// si la question n'a pas encore été posée. Absente avant Rustine 25.
pub const MICROPHONE: &str = "RUSTINE_MICRO";
/// Variable d'environnement qui donne le numéro du descripteur où l'appli lit ce qu'entend le
/// micro. Absente sans accord. Voir [`audio::Input`](crate::audio::Input).
pub const VOICE: &str = "RUSTINE_VOIX";

/// Dossier des fichiers reçus, partagé entre les applis autorisées.
pub const RECEIVED: &str = "/data/fichiers/recus";

/// Fichier où le magasin laisse, dans son dossier, le paquet à installer.
pub const DOWNLOADED: &str = "paquet.rustine";
/// Origine des applis du magasin. Les autres viennent d'une adresse, qui commence par `https`.
pub const STORE: &str = "magasin";
/// Identifiant de l'appli Réveil, la seule qui peut faire sonner le système.
pub const ALARMS: &str = "reveil";
/// Identifiant de l'appli Dépôt, la seule qui écrit dans [`RECEIVED`], et que toutes peuvent
/// ouvrir.
pub const DEPOT: &str = "depot";
/// Identifiant de l'appli Messages, la seule qui lit les SMS et le carnet de contacts.
pub const MESSAGES: &str = "messages";
/// Longueur maximale d'une origine, en octets : elle doit tenir dans un message.
pub const LONGEST_ORIGIN: usize = 200;

/// Une appli de la liste du magasin, que l'utilisateur veut installer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Wanted {
    /// Son identifiant.
    pub id: String,
    /// Son nom.
    pub name: String,
    /// Taille du téléchargement, en octets.
    pub size: u64,
    /// Vrai si elle demandera internet.
    pub internet: bool,
}

/// Ce que le téléphone sait d'une appli installée.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct About {
    /// Place prise par ses fichiers, en octets.
    pub files: u64,
    /// Réponse donnée à sa demande d'internet.
    pub access: Access,
}

/// Où en est une installation ou un retrait demandé par le magasin.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// L'utilisateur est d'accord : le téléchargement peut commencer.
    Agreed,
    /// C'est fait.
    Done,
    /// L'utilisateur a dit non.
    Declined,
    /// Le paquet est refusé, ou l'écriture a échoué. Le journal dit pourquoi.
    Failed,
}

/// Ce que l'utilisateur a répondu à une appli qui veut aller sur internet, ou lire les fichiers
/// reçus.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Access {
    /// La question n'a pas été posée, ou reste sans réponse.
    #[default]
    Unknown,
    /// Non. La réponse se change dans les Réglages.
    Refused,
    /// Oui.
    Allowed,
}

/// Ce qu'une appli fait entendre.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Media {
    /// Rien.
    #[default]
    Off,
    /// De quoi reprendre : l'écran verrouillé montre son activité, et un bouton pour jouer.
    Paused,
    /// Elle joue, et l'écran verrouillé montre un bouton pause. Une appli qui jouait avant elle
    /// se met en pause.
    Playing,
}

/// Ce que l'interface dit à une appli.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ToApp {
    /// Couleurs et taille du texte, avant le premier [`ToApp::Show`] et à chaque changement.
    Look(Look),
    /// L'appli est affichée : elle doit tout dessiner.
    Show,
    /// L'appli est cachée, ou l'écran est éteint. Elle répond [`FromApp::Hidden`].
    Hide,
    /// La dernière image est lue : la suivante peut être écrite.
    Shown,
    /// Flèche retour, si l'en-tête la demande.
    Back,
    /// Action de l'en-tête.
    Action,
    /// Un doigt.
    Touch(Touch),
    /// L'utilisateur ferme l'appli : ce qui est en cours est perdu, et elle s'arrête.
    Close,
    /// Réponse à [`FromApp::AskNetwork`]. Un accès accordé relance l'appli.
    Network(bool),
    /// Réponse à [`FromApp::AskFiles`]. Un accès accordé relance l'appli.
    Files(bool),
    /// Réponse à [`FromApp::AskMicrophone`]. Un accès accordé relance l'appli.
    Microphone(bool),
    /// Le micro s'est tu : la carte a refusé, ou une autre appli l'écoute déjà.
    Deaf,
    /// Réponse à [`FromApp::Ask`], à [`FromApp::Install`] ou à [`FromApp::Remove`].
    Packages(Outcome),
    /// Réponse à [`FromApp::About`].
    About(About),
    /// Réponse à [`FromApp::Alarms`] : moment où un réveil repoussé sonnera de nouveau, en
    /// secondes depuis 1970.
    Snoozed(Option<i64>),
    /// Jouer, ou se mettre en pause : le bouton de l'écran verrouillé, ou une autre appli qui
    /// joue.
    Play(bool),
    /// Volume du téléphone, de 0 à 10. Il est déjà appliqué au son de l'appli.
    Volume(u8),
}

/// Ce qu'une appli dit à l'interface.
#[derive(Clone, Debug, PartialEq)]
pub enum FromApp {
    /// Nouvel en-tête.
    Header(Header),
    /// Ces lignes de l'image ont changé.
    Frame(Range<u32>),
    /// Réponse à [`ToApp::Hide`] : ce qui devait être enregistré l'est.
    Hidden,
    /// Ce que l'appli fait même cachée, ou rien.
    Activity(Option<Activity>),
    /// Ce que l'appli demande à l'écran.
    Needs(Needs),
    /// Ce qui est enregistré, en une phrase. Elle rassure si l'appli plante.
    Kept(String),
    /// Vibrer pendant ce nombre de millisecondes.
    Vibrate(u16),
    /// Jouer la sonnerie, une fois.
    Ring,
    /// Passer au premier plan, et rallumer l'écran.
    Forward,
    /// Revenir à l'accueil.
    Home,
    /// Demander l'accès à internet, avec sa raison en une phrase.
    AskNetwork(String),
    /// Demander à lire les fichiers reçus, avec sa raison en une phrase.
    AskFiles(String),
    /// Demander à écouter le micro, avec sa raison en une phrase.
    AskMicrophone(String),
    /// Écouter le micro, ou plus. L'écran le montre tant que c'est vrai.
    Listen(bool),
    /// Le micro n'entend rien : essayer un autre branchement.
    Rewire,
    /// Demander à l'utilisateur s'il veut cette appli de la liste, avant de la télécharger.
    /// Ce message et les suivants sont réservés au magasin de Rustine.
    Ask(Wanted),
    /// Installer le paquet [`DOWNLOADED`], qui vient de là. Une appli de la liste doit être
    /// celle que l'utilisateur a acceptée.
    Install(String),
    /// Retirer l'appli de cet identifiant.
    Remove(String),
    /// Ouvrir l'appli de cet identifiant. Seul [`DEPOT`] n'est pas réservé au magasin.
    Open(String),
    /// Ouvrir les réglages du Wi-Fi. Toutes les applis le peuvent.
    Wifi,
    /// Ce que le téléphone sait de l'appli de cet identifiant.
    About(String),
    /// Les réveils qui doivent sonner. Ils remplacent les précédents. Réservé à l'appli
    /// [`ALARMS`], comme le suivant.
    Alarms(Vec<Alarm>),
    /// Oublier le réveil repoussé.
    Unsnooze,
    /// Ce que l'appli fait entendre.
    Media(Media),
    /// Changer le volume du téléphone, de 0 à 10. Vrai quand le doigt se lève : il est alors
    /// gardé. Sans effet si l'appli est cachée.
    Volume(u8, bool),
}

/// Un travail qui continue même si l'appli est cachée. Sa tuile porte alors une pastille.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Activity {
    /// Son nom, par exemple « Minuteur ».
    pub name: String,
    /// Où il en est, par exemple « Encore 4 minutes ».
    pub detail: String,
    /// Ce que fermer l'appli fait perdre, en une phrase. Vide s'il n'y a rien à perdre.
    pub loss: String,
}

/// Ce que l'appli affichée demande à l'écran.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "quatre demandes sans lien entre elles"
)]
pub struct Needs {
    /// Le doigt glisse partout : pas de gestes depuis les bords, et les alertes attendent.
    pub whole_screen: bool,
    /// L'écran reste allumé sans qu'on le touche, dix minutes au plus.
    pub awake: bool,
    /// Le clavier est ouvert, en bas.
    pub keyboard: bool,
    /// Une alerte programmée par l'utilisateur : la barre et l'en-tête prennent la couleur de
    /// la pastille.
    pub alarm: bool,
}

/// Icône d'une action.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sign {
    /// Supprimer.
    Trash,
    /// Mettre en pause.
    Pause,
    /// Aucune : le mot suffit.
    Word,
}

impl Sign {
    /// L'icône à dessiner.
    #[must_use]
    pub fn icon(self) -> Option<Icon> {
        match self {
            Self::Trash => Some(icons::TRASH),
            Self::Pause => Some(icons::PAUSE),
            Self::Word => None,
        }
    }
}

/// Action à droite de l'en-tête.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Action {
    /// Son icône.
    pub sign: Sign,
    /// Son nom : un mot.
    pub label: String,
}

/// En-tête d'une appli, dessiné par l'interface.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Header {
    /// Nom de l'appli ou de l'écran.
    pub title: String,
    /// Action, s'il y en a une.
    pub action: Option<Action>,
    /// Vrai si la flèche remonte dans l'appli, au lieu de ramener à l'accueil.
    pub back: bool,
}

impl Header {
    /// En-tête simple : un nom, et une flèche vers l'accueil.
    #[must_use]
    pub fn new(title: &str) -> Self {
        Self {
            title: title.to_owned(),
            ..Self::default()
        }
    }
}

/// Un message qui peut traverser la prise.
pub trait Message: Sized {
    /// Écrit le message en octets.
    fn encode(&self) -> Vec<u8>;

    /// Relit un message. `None` s'il est mal formé : l'autre bout n'est pas sûr.
    fn decode(bytes: &[u8]) -> Option<Self>;
}

impl Message for ToApp {
    fn encode(&self) -> Vec<u8> {
        match self {
            Self::Show => vec![0],
            Self::Hide => vec![1],
            Self::Shown => vec![2],
            Self::Back => vec![3],
            Self::Action => vec![4],
            Self::Close => vec![7],
            Self::Network(allowed) => vec![8, (*allowed).into()],
            Self::Files(allowed) => vec![14, (*allowed).into()],
            Self::Microphone(allowed) => vec![15, (*allowed).into()],
            Self::Deaf => vec![16],
            Self::Packages(outcome) => {
                let number = match outcome {
                    Outcome::Done => 0,
                    Outcome::Declined => 1,
                    Outcome::Failed => 2,
                    Outcome::Agreed => 3,
                };
                vec![9, number]
            }
            Self::About(about) => {
                let access = match about.access {
                    Access::Unknown => 0,
                    Access::Refused => 1,
                    Access::Allowed => 2,
                };
                let mut bytes = vec![10, access];
                bytes.extend(about.files.to_le_bytes());
                bytes
            }
            Self::Snoozed(at) => {
                let mut bytes = vec![11];
                bytes.extend(at.unwrap_or(0).to_le_bytes());
                bytes
            }
            Self::Play(play) => vec![12, (*play).into()],
            Self::Volume(volume) => vec![13, *volume],
            Self::Look(look) => {
                let size = Size::ALL.iter().position(|size| *size == look.size);
                let size = size.and_then(|size| u8::try_from(size).ok()).unwrap_or(0);
                vec![6, look.day.into(), size]
            }
            Self::Touch(touch) => {
                let phase = match touch.phase {
                    Phase::Down => 0,
                    Phase::Move => 1,
                    Phase::Up => 2,
                };
                let finger = u8::try_from(touch.finger).unwrap_or(u8::MAX);
                let mut bytes = vec![5, finger, phase];
                bytes.extend(touch.at.x.to_le_bytes());
                bytes.extend(touch.at.y.to_le_bytes());
                bytes
            }
        }
    }

    fn decode(bytes: &[u8]) -> Option<Self> {
        Some(match bytes {
            [0] => Self::Show,
            [1] => Self::Hide,
            [2] => Self::Shown,
            [3] => Self::Back,
            [4] => Self::Action,
            [7] => Self::Close,
            [8, allowed] => Self::Network(*allowed != 0),
            [14, allowed] => Self::Files(*allowed != 0),
            [15, allowed] => Self::Microphone(*allowed != 0),
            [16] => Self::Deaf,
            [9, 0] => Self::Packages(Outcome::Done),
            [9, 1] => Self::Packages(Outcome::Declined),
            [9, 2] => Self::Packages(Outcome::Failed),
            [9, 3] => Self::Packages(Outcome::Agreed),
            [10, access, files @ ..] => Self::About(About {
                files: u64::from_le_bytes(files.try_into().ok()?),
                access: match access {
                    0 => Access::Unknown,
                    1 => Access::Refused,
                    2 => Access::Allowed,
                    _ => return None,
                },
            }),
            [11, at @ ..] => {
                let at = i64::from_le_bytes(at.try_into().ok()?);
                Self::Snoozed(Some(at).filter(|at| *at != 0))
            }
            [12, play] => Self::Play(*play != 0),
            [13, volume] => Self::Volume(*volume),
            [6, day, size] => Self::Look(Look {
                day: *day != 0,
                size: *Size::ALL.get(usize::from(*size))?,
            }),
            [5, finger, phase, place @ ..] => {
                let (x, y) = place.split_first_chunk()?;
                Self::Touch(Touch {
                    finger: (*finger).into(),
                    phase: match phase {
                        0 => Phase::Down,
                        1 => Phase::Move,
                        2 => Phase::Up,
                        _ => return None,
                    },
                    at: at(
                        f32::from_le_bytes(*x),
                        f32::from_le_bytes(y.try_into().ok()?),
                    ),
                })
            }
            _ => return None,
        })
    }
}

impl Message for FromApp {
    fn encode(&self) -> Vec<u8> {
        match self {
            Self::Header(header) => {
                let sign = match header.action.as_ref().map(|action| action.sign) {
                    None => 0,
                    Some(Sign::Trash) => 1,
                    Some(Sign::Pause) => 2,
                    Some(Sign::Word) => 3,
                };
                let label = header.action.as_ref().map_or("", |action| &action.label);
                let mut bytes = vec![0, sign, header.back.into()];
                bytes.extend(label.bytes().filter(|byte| *byte != 0));
                bytes.push(0);
                bytes.extend(header.title.bytes());
                bytes
            }
            Self::Frame(rows) => {
                let mut bytes = vec![1];
                bytes.extend(rows.start.to_le_bytes());
                bytes.extend(rows.end.to_le_bytes());
                bytes
            }
            Self::Hidden => vec![2],
            Self::Activity(None) => vec![3],
            Self::Activity(Some(activity)) => {
                let mut bytes = vec![3];
                for text in [&activity.name, &activity.detail, &activity.loss] {
                    bytes.extend(text.bytes().filter(|byte| *byte != 0));
                    bytes.push(0);
                }
                bytes
            }
            Self::Needs(needs) => {
                let Needs {
                    whole_screen,
                    awake,
                    keyboard,
                    alarm,
                } = *needs;
                let all = [whole_screen, awake, keyboard, alarm];
                let mut bytes = vec![7];
                bytes.extend(all.map(u8::from));
                bytes
            }
            Self::Kept(text) => tagged(8, text),
            Self::Vibrate(time) => {
                let [low, high] = time.to_le_bytes();
                vec![4, low, high]
            }
            Self::Forward => vec![5],
            Self::Home => vec![6],
            Self::Ring => vec![10],
            Self::AskNetwork(text) => tagged(9, text),
            Self::AskFiles(text) => tagged(21, text),
            Self::AskMicrophone(text) => tagged(22, text),
            Self::Listen(on) => vec![23, (*on).into()],
            Self::Rewire => vec![24],
            Self::Install(text) => tagged(11, text),
            Self::Remove(text) => tagged(12, text),
            Self::Ask(wanted) => {
                let mut bytes = vec![13, wanted.internet.into()];
                bytes.extend(wanted.size.to_le_bytes());
                bytes.extend(wanted.id.bytes().filter(|byte| *byte != 0));
                bytes.push(0);
                bytes.extend(wanted.name.bytes());
                bytes
            }
            Self::Open(text) => tagged(14, text),
            Self::Wifi => vec![15],
            Self::About(text) => tagged(16, text),
            Self::Alarms(alarms) => {
                let mut bytes = vec![17];
                bytes.extend(alarms.iter().flat_map(Alarm::encode));
                bytes
            }
            Self::Unsnooze => vec![18],
            Self::Media(media) => {
                let number = match media {
                    Media::Off => 0,
                    Media::Paused => 1,
                    Media::Playing => 2,
                };
                vec![19, number]
            }
            Self::Volume(volume, kept) => vec![20, *volume, (*kept).into()],
        }
    }

    fn decode(bytes: &[u8]) -> Option<Self> {
        Some(match bytes {
            [0, sign, back, texts @ ..] => {
                let (label, title) = str::from_utf8(texts).ok()?.split_once('\0')?;
                let sign = match sign {
                    0 => None,
                    1 => Some(Sign::Trash),
                    2 => Some(Sign::Pause),
                    3 => Some(Sign::Word),
                    _ => return None,
                };
                Self::Header(Header {
                    title: title.to_owned(),
                    action: sign.map(|sign| Action {
                        sign,
                        label: label.to_owned(),
                    }),
                    back: *back != 0,
                })
            }
            [1, rows @ ..] => {
                let (start, end) = rows.split_first_chunk()?;
                let (start, end) = (
                    u32::from_le_bytes(*start),
                    u32::from_le_bytes(end.try_into().ok()?),
                );
                (start <= end).then_some(Self::Frame(start..end))?
            }
            [2] => Self::Hidden,
            [3] => Self::Activity(None),
            [3, texts @ .., 0] => {
                let mut texts = str::from_utf8(texts).ok()?.split('\0').map(str::to_owned);
                let activity = Activity {
                    name: texts.next()?,
                    detail: texts.next()?,
                    loss: texts.next()?,
                };
                texts
                    .next()
                    .is_none()
                    .then_some(Self::Activity(Some(activity)))?
            }
            [7, whole_screen, awake, keyboard, alarm] => Self::Needs(Needs {
                whole_screen: *whole_screen != 0,
                awake: *awake != 0,
                keyboard: *keyboard != 0,
                alarm: *alarm != 0,
            }),
            [8, text @ ..] => Self::Kept(str::from_utf8(text).ok()?.to_owned()),
            [10] => Self::Ring,
            [4, low, high] => Self::Vibrate(u16::from_le_bytes([*low, *high])),
            [5] => Self::Forward,
            [6] => Self::Home,
            [21, reason @ ..] => Self::AskFiles(str::from_utf8(reason).ok()?.to_owned()),
            [22, reason @ ..] => Self::AskMicrophone(str::from_utf8(reason).ok()?.to_owned()),
            [23, on] => Self::Listen(*on != 0),
            [24] => Self::Rewire,
            [9, reason @ ..] => Self::AskNetwork(str::from_utf8(reason).ok()?.to_owned()),
            [11, origin @ ..] => Self::Install(str::from_utf8(origin).ok()?.to_owned()),
            [12, id @ ..] => Self::Remove(str::from_utf8(id).ok()?.to_owned()),
            [13, internet, rest @ ..] => {
                let (size, texts) = rest.split_first_chunk()?;
                let (id, name) = str::from_utf8(texts).ok()?.split_once('\0')?;
                Self::Ask(Wanted {
                    id: id.to_owned(),
                    name: name.to_owned(),
                    size: u64::from_le_bytes(*size),
                    internet: *internet != 0,
                })
            }
            [14, id @ ..] => Self::Open(str::from_utf8(id).ok()?.to_owned()),
            [15] => Self::Wifi,
            [16, id @ ..] => Self::About(str::from_utf8(id).ok()?.to_owned()),
            [17, alarms @ ..] => Self::Alarms(Alarm::decode_all(alarms)?),
            [18] => Self::Unsnooze,
            [19, 0] => Self::Media(Media::Off),
            [19, 1] => Self::Media(Media::Paused),
            [19, 2] => Self::Media(Media::Playing),
            [20, volume, kept] => Self::Volume(*volume, *kept != 0),
            _ => return None,
        })
    }
}

/// Un message qui n'est qu'un texte, après son numéro.
fn tagged(number: u8, text: &str) -> Vec<u8> {
    let mut bytes = vec![number];
    bytes.extend(text.bytes());
    bytes
}

/// Envoie un message sans jamais attendre.
///
/// # Errors
///
/// Si l'autre bout est fermé, ne lit plus ses messages, ou si le message est trop long.
pub fn post(socket: BorrowedFd<'_>, message: &impl Message) -> io::Result<()> {
    let bytes = message.encode();
    if bytes.len() > LIMIT {
        return Err(io::Error::other("message trop long"));
    }
    let flags = MsgFlags::MSG_DONTWAIT | MsgFlags::MSG_NOSIGNAL;
    loop {
        match send(socket.as_raw_fd(), &bytes, flags) {
            Err(Errno::EINTR) => {}
            sent => return Ok(sent.map(drop)?),
        }
    }
}

/// Lit le message suivant, s'il y en a un. Un message mal formé est ignoré.
///
/// # Errors
///
/// Si l'autre bout est fermé.
pub fn receive<M: Message>(socket: BorrowedFd<'_>) -> io::Result<Option<M>> {
    let mut buffer = [0; LIMIT];
    loop {
        match recv(socket.as_raw_fd(), &mut buffer, MsgFlags::MSG_DONTWAIT) {
            Ok(0) => return Err(io::ErrorKind::UnexpectedEof.into()),
            Ok(length) => {
                let message = buffer.get(..length).and_then(M::decode);
                if message.is_some() {
                    return Ok(message);
                }
            }
            Err(Errno::EINTR) => {}
            Err(Errno::EAGAIN) => return Ok(None),
            Err(e) => return Err(e.into()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::alarm::MOST;

    #[test]
    fn messages_survive_the_trip() {
        let touch = Touch {
            finger: 1,
            phase: Phase::Up,
            at: at(12.5, -3.0),
        };
        for message in [
            ToApp::Show,
            ToApp::Hide,
            ToApp::Shown,
            ToApp::Back,
            ToApp::Action,
            ToApp::Close,
            ToApp::Network(true),
            ToApp::Files(false),
            ToApp::Microphone(true),
            ToApp::Deaf,
            ToApp::Packages(Outcome::Done),
            ToApp::Packages(Outcome::Declined),
            ToApp::Packages(Outcome::Failed),
            ToApp::Packages(Outcome::Agreed),
            ToApp::About(About {
                files: 1 << 40,
                access: Access::Refused,
            }),
            ToApp::Look(Look {
                day: true,
                size: Size::Largest,
            }),
            ToApp::Snoozed(None),
            ToApp::Play(true),
            ToApp::Volume(7),
            ToApp::Snoozed(Some(1_798_830_779)),
            ToApp::Touch(touch),
        ] {
            assert_eq!(ToApp::decode(&message.encode()), Some(message));
        }
        let alarm = Alarm {
            minute: 435,
            days: 0b001_1111,
            once: 1_798_830_779,
        };
        let header = Header {
            title: "Éditer".into(),
            action: Some(Action {
                sign: Sign::Trash,
                label: "Effacer".into(),
            }),
            back: true,
        };
        for message in [
            FromApp::Header(header),
            FromApp::Header(Header::new("")),
            FromApp::Frame(3..1384),
            FromApp::Hidden,
            FromApp::Activity(None),
            FromApp::Activity(Some(Activity {
                name: "Minuteur".into(),
                detail: "Encore 4 minutes".into(),
                loss: String::new(),
            })),
            FromApp::Needs(Needs {
                awake: true,
                ..Needs::default()
            }),
            FromApp::Kept("Tes notes sont gardées.".into()),
            FromApp::Vibrate(500),
            FromApp::Alarms(vec![alarm; MOST]),
            FromApp::Alarms(Vec::new()),
            FromApp::Unsnooze,
            FromApp::Media(Media::Off),
            FromApp::Media(Media::Paused),
            FromApp::Media(Media::Playing),
            FromApp::Volume(4, true),
            FromApp::Ring,
            FromApp::Forward,
            FromApp::Home,
            FromApp::Install("https://exemple.org/jeu.rustine".into()),
            FromApp::Remove("jeu".into()),
            FromApp::Ask(Wanted {
                id: "jeu".into(),
                name: "Jeu à deux".into(),
                size: 1 << 40,
                internet: true,
            }),
            FromApp::Open("jeu".into()),
            FromApp::Wifi,
            FromApp::About("jeu".into()),
            FromApp::AskNetwork("Pour recevoir la météo.".into()),
            FromApp::AskFiles("Pour jouer ta musique.".into()),
            FromApp::AskMicrophone("Pour enregistrer ta voix.".into()),
            FromApp::Listen(true),
            FromApp::Rewire,
        ] {
            assert_eq!(FromApp::decode(&message.encode()), Some(message));
        }
    }

    #[test]
    fn malformed_messages_are_rejected() {
        for bytes in [
            &[][..],
            &[19],
            &[17, 0],
            &[13, 0, 1, 2],
            &[11, 0xff],
            &[9, 0xff],
            &[0],
            &[0, 1, 0, b'a'],
            &[0, 7, 0, 0],
            &[0, 1, 0, 0xff, 0],
            &[1, 1, 0, 0, 0],
            &[1, 2, 0, 0, 0, 1, 0, 0, 0],
            &[4, 1],
            &[3, 1],
            &[3, 0],
            &[3, 0, 0, 0, 0],
            &[7, 1],
            &[8, 0xff],
        ] {
            assert_eq!(FromApp::decode(bytes), None, "{bytes:?}");
        }
        assert_eq!(ToApp::decode(&[5, 0, 3, 0, 0, 0, 0, 0, 0, 0, 0]), None);
        assert_eq!(ToApp::decode(&[5, 0, 0, 0, 0]), None);
        assert_eq!(ToApp::decode(&[6, 0, 3]), None);
        assert_eq!(ToApp::decode(&[9, 4]), None);
        assert_eq!(ToApp::decode(&[10, 0, 1]), None);
    }
}
