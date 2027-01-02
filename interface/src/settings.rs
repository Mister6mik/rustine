//! Réglages : ce qui se lit, batterie et place libre, puis ce qui se règle.

use std::{path::Path, time::Instant};

use commun::wifi::{self, Name};
use nix::sys::statvfs::statvfs;
use son::{LOUDEST, Sound};

use crate::{
    access::{Right, is_enforced},
    app::{App, Place, TOP},
    code_panel::CodePanel,
    packages::data_is_mounted,
    page::{Button, End, Gauge, Hit, Item, Lead, Page, Row},
    phone::{Errand, Phone, Stop, battery_state},
    preferences::{Colors, Preferences, Sleep},
    shade::{brightness_percent, volume_percent},
    version_page::{self, Exit, VersionPage},
    wifi::Panel,
};
use appli::{
    canvas::Canvas,
    icons::{self, Icon},
    protocol::{Header, Needs},
    theme::{self, Size},
    widgets::{Kind, Touch},
};

/// Ce que fait un appui.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Action {
    OpenVersion,
    OpenWifi,
    OpenDisplay,
    OpenSleep,
    OpenCode,
    OpenAccess(Right),
    /// Donner ou retirer ce droit à l'appli de ce rang.
    Access(Right, usize),
    Sleep(Sleep),
    OpenSound,
    ToggleVibration,
    Listen,
    Stop(Stop),
    Colors(Colors),
    Size(Size),
}

/// Écran ouvert depuis les réglages.
#[derive(Default)]
enum Inner {
    #[default]
    Nothing,
    Version(Box<VersionPage>),
    Wifi(Box<Panel>),
    Display,
    Sleep,
    Code(Box<CodePanel>),
    Access(Right),
    Sound,
}

/// L'écran des réglages.
#[derive(Default)]
pub struct Settings {
    page: Page<Action>,
    inner: Inner,
    height: f32,
    /// Octets utilisés et total de `/data`, s'il existe.
    storage: Option<(u64, u64)>,
    /// L'écran a été demandé d'ailleurs : la flèche y ramène.
    direct: bool,
    /// Le Wi-Fi a été ouvert depuis l'écran de la version : la flèche y ramène.
    for_version: bool,
    /// Un écran vient de s'ouvrir ou de se fermer.
    redraw: bool,
}

impl Settings {
    fn show(&mut self, inner: Inner) {
        self.inner = inner;
        self.page = Page::default();
        self.redraw = true;
    }

    fn act(&mut self, action: Action, phone: &mut Phone) {
        let preferences = phone.preferences();
        match action {
            Action::OpenVersion => {
                phone.updates.forget_problem();
                self.show(Inner::Version(Box::default()));
            }
            Action::OpenWifi => self.show(Inner::Wifi(Box::default())),
            Action::OpenDisplay => self.show(Inner::Display),
            Action::OpenSleep => self.show(Inner::Sleep),
            Action::OpenCode => self.show(Inner::Code(Box::default())),
            Action::OpenSound => self.show(Inner::Sound),
            Action::Listen => phone.play(Sound::Ring),
            Action::OpenAccess(right) => self.show(Inner::Access(right)),
            Action::Access(right, index) => {
                if let Some(grant) = phone.grants(right).all().get(index).cloned() {
                    phone.grant(right, &grant.id, &grant.name, !grant.allowed);
                }
            }
            Action::Sleep(sleep) => phone.set_preferences(Preferences {
                sleep,
                ..preferences
            }),
            Action::Stop(stop) => phone.errand = Some(Errand::Stop(stop)),
            Action::ToggleVibration => {
                phone.set_preferences(Preferences {
                    vibration: !preferences.vibration,
                    ..preferences
                });
                // Un petit rappel de ce qui vient d'être rendu.
                phone.vibrate(60);
            }
            Action::Colors(colors) => phone.set_preferences(Preferences {
                colors,
                ..preferences
            }),
            Action::Size(size) => phone.set_preferences(Preferences {
                size,
                ..preferences
            }),
        }
    }
}

impl App for Settings {
    fn name(&self) -> &'static str {
        "Réglages"
    }

    fn icon(&self) -> Icon {
        icons::SETTINGS
    }

    fn header(&self) -> Header {
        match &self.inner {
            Inner::Nothing => Header::new(self.name()),
            Inner::Version(page) => page.header(),
            Inner::Wifi(panel) => panel.header(),
            Inner::Code(_) => CodePanel::header(),
            Inner::Display => Header {
                back: true,
                ..Header::new("Affichage")
            },
            Inner::Access(right) => Header {
                back: true,
                ..Header::new(access_title(*right))
            },
            Inner::Sound => Header {
                back: true,
                ..Header::new("Son et vibration")
            },
            Inner::Sleep => Header {
                back: true,
                ..Header::new("Mise en veille")
            },
        }
    }

    fn back(&mut self) -> bool {
        let stays = match &mut self.inner {
            Inner::Nothing => return false,
            Inner::Wifi(panel) => {
                let stays = panel.back();
                if !stays && std::mem::take(&mut self.for_version) {
                    self.show(Inner::Version(Box::default()));
                    return true;
                }
                stays
            }
            Inner::Code(panel) => panel.back(),
            Inner::Version(_) | Inner::Display | Inner::Sleep | Inner::Access(_) | Inner::Sound => {
                false
            }
        };
        if !stays && self.direct {
            return false;
        }
        if !stays {
            self.show(Inner::Nothing);
        }
        true
    }

    fn go_to(&mut self, place: Place) {
        self.direct = true;
        self.show(match place {
            Place::Wifi => Inner::Wifi(Box::default()),
            Place::Display => Inner::Display,
            Place::Version => Inner::Version(Box::default()),
        });
    }

    fn needs(&self) -> Needs {
        Needs {
            keyboard: matches!(&self.inner, Inner::Wifi(panel) if panel.is_typing()),
            ..Needs::default()
        }
    }

    fn action(&mut self) {
        if let Inner::Wifi(panel) = &mut self.inner {
            panel.action();
        }
    }

    fn sleep(&mut self) {
        self.page.release();
        match &mut self.inner {
            Inner::Version(page) => page.release(),
            Inner::Wifi(panel) => panel.release(),
            Inner::Code(panel) => panel.release(),
            _ => {}
        }
    }

    fn deadline(&self) -> Option<Instant> {
        match &self.inner {
            Inner::Wifi(panel) => Some(panel.deadline()),
            _ => None,
        }
    }

    fn tick(&mut self) {
        if let Inner::Wifi(panel) = &mut self.inner {
            panel.tick();
        }
    }

    fn open(&mut self) {
        self.storage = storage();
    }

    fn close(&mut self) {
        self.direct = false;
        self.for_version = false;
        self.show(Inner::Nothing);
    }

    fn touch(&mut self, touch: Touch, phone: &mut Phone) {
        match &mut self.inner {
            Inner::Version(page) => {
                match page.touch(touch, phone) {
                    Some(Exit::Settings) => {
                        self.direct = false;
                        self.show(Inner::Nothing);
                    }
                    Some(Exit::Wifi) => {
                        self.show(Inner::Wifi(Box::default()));
                        self.for_version = true;
                    }
                    None => {}
                }
                return;
            }
            Inner::Wifi(panel) => {
                panel.touch(touch, self.height);
                return;
            }
            Inner::Code(panel) => {
                panel.touch(touch, phone);
                return;
            }
            _ => {}
        }
        match self.page.touch(touch) {
            Some(Hit::Chosen(action)) => self.act(action, phone),
            Some(Hit::Slid(gauge, level)) => slide(phone, gauge, level),
            Some(Hit::Released(gauge)) => release(phone, gauge),
            None => {}
        }
    }

    fn draw(&mut self, canvas: &mut Canvas, phone: &Phone, full: bool) {
        self.height = canvas.height();
        let full = std::mem::take(&mut self.redraw) || full;
        let items = match &mut self.inner {
            Inner::Version(page) => {
                page.draw(canvas, phone, full);
                return;
            }
            Inner::Wifi(panel) => {
                panel.draw(canvas, full);
                return;
            }
            Inner::Code(panel) => {
                panel.draw(canvas, phone, full);
                return;
            }
            Inner::Nothing => main_items(phone, self.storage),
            Inner::Display => display_items(phone),
            Inner::Sleep => sleep_items(phone),
            Inner::Access(right) => access_items(phone, *right),
            Inner::Sound => sound_items(phone),
        };
        self.page.set(items);
        self.page.draw(canvas, (TOP, self.height), full);
    }
}

/// Le doigt fait glisser un curseur.
pub fn slide(phone: &mut Phone, gauge: Gauge, position: f32) {
    match gauge {
        Gauge::Brightness => phone.set_brightness(brightness_level(position)),
        Gauge::Volume => {
            // Entre 0 et 10 : la conversion est exacte.
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            let volume = (position * f32::from(LOUDEST)).round() as u8;
            phone.set_volume(volume);
        }
    }
}

/// Le doigt quitte un curseur.
pub fn release(phone: &mut Phone, gauge: Gauge) {
    if gauge == Gauge::Volume {
        phone.keep_volume();
    }
}

fn sound_items(phone: &Phone) -> Vec<Item<Action>> {
    let vibration = phone.preferences().vibration;
    let state = if vibration {
        "Activée"
    } else {
        "Désactivée, l'écran s'allume à la place"
    };
    let row = Row::new("Vibration", state, Action::ToggleVibration);
    vec![
        Item::Slider(Gauge::Volume, volume_percent(phone)),
        Item::Text(
            "Pour le minuteur et les alertes. Les boutons sur le côté le règlent aussi. À zéro, \
             le téléphone reste muet, même quand le minuteur est terminé."
                .to_owned(),
            theme::TEXT_SOFT,
        ),
        Item::Rows(vec![row.icon(icons::VIBRATION).end(End::Switch(vibration))]),
        Item::Buttons(vec![Button {
            label: "Écouter la sonnerie",
            icon: Some(icons::SOUND),
            kind: Kind::Secondary,
            action: Action::Listen,
        }]),
    ]
}

/// Luminosité de l'écran pour cette position du curseur.
fn brightness_level(position: f32) -> u8 {
    // Entre 0 et 255 : la conversion est exacte à l'arrondi près.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let level = (position * 255.0) as u8;
    level
}

fn sleep_items(phone: &Phone) -> Vec<Item<Action>> {
    let chosen = phone.preferences().sleep;
    let rows = Sleep::ALL.map(|sleep| Row {
        lead: Lead::Choice(sleep == chosen),
        ..Row::new(sleep.name(), "", Action::Sleep(sleep))
    });
    let explanation = if chosen == Sleep::Never {
        "L'écran reste allumé jusqu'à un appui sur Power. La batterie se vide plus vite."
    } else {
        "L'écran s'assombrit 10 secondes avant. Touche-le pour le garder allumé."
    };
    vec![
        Item::Rows(rows.into()),
        Item::Text(explanation.to_owned(), theme::TEXT_SOFT),
    ]
}

fn access_title(right: Right) -> &'static str {
    match right {
        Right::Internet => "Accès à internet",
        Right::Files => "Accès aux fichiers",
        Right::Microphone => "Accès au micro",
    }
}

fn access_items(phone: &Phone, right: Right) -> Vec<Item<Action>> {
    let soft = theme::TEXT_SOFT;
    let grants = phone.grants(right).all();
    let mut items = Vec::new();
    if grants.is_empty() {
        items.push(Item::Text(
            "Aucune appli ne l'a demandé.".to_owned(),
            theme::TEXT,
        ));
    } else {
        let rows = grants.iter().enumerate().map(|(index, grant)| {
            let state = if grant.allowed {
                "Autorisé"
            } else {
                "Refusé"
            };
            Row::new(&grant.name, state, Action::Access(right, index))
                .end(End::Switch(grant.allowed))
        });
        items.push(Item::Rows(rows.collect()));
    }
    let explanation = if right == Right::Microphone {
        "Une appli demande la première fois. Sans ton accord, elle n'entend rien. Un micro orange \
         reste en haut de l'écran tant que l'une d'elles écoute."
    } else if right == Right::Files {
        "Ce sont les fichiers reçus avec Dépôt. Une appli demande la première fois. Sans ton \
         accord, elle ne voit pas leurs noms."
    } else if is_enforced() {
        "Une appli demande la première fois qu'elle en a besoin. Sans ton accord, elle ne peut \
         pas se connecter. Changer d'avis la relance si elle est ouverte."
    } else {
        "Le noyau de ce téléphone ne sait pas bloquer internet pour une seule appli. Une appli \
         qui n'attend pas ton accord pourrait se connecter."
    };
    items.push(Item::Text(explanation.to_owned(), soft));
    items
}

/// Qui a ce droit, en une phrase.
fn access_state(phone: &Phone, right: Right) -> String {
    let mut allowed = phone
        .grants(right)
        .all()
        .iter()
        .filter(|grant| grant.allowed);
    match (allowed.next(), allowed.count()) {
        (None, _) => "Aucune appli".to_owned(),
        (Some(only), 0) => only.name.clone(),
        (Some(_), others) => format!("{} applis", others + 1),
    }
}

fn sound_state(phone: &Phone) -> String {
    let preferences = phone.preferences();
    match (preferences.volume, preferences.vibration) {
        (0, true) => "Silencieux, avec vibration".to_owned(),
        (0, false) => "Silencieux, sans vibration".to_owned(),
        _ => format!("Volume {} %", volume_percent(phone)),
    }
}

fn main_items(phone: &Phone, storage: Option<(u64, u64)>) -> Vec<Item<Action>> {
    let soft = theme::TEXT_SOFT;
    let battery = phone.status.battery.as_ref().map_or_else(
        || Item::Level("Batterie", "absente".to_owned(), soft, 0),
        |battery| {
            let state = battery_state(battery);
            let word = state.map_or(String::new(), |(word, _)| format!(", {word}"));
            let color = state.map_or(soft, |(_, color)| color);
            let level = percent(battery.percent.into(), 100);
            Item::Level("Batterie", battery.label() + &word, color, level)
        },
    );
    let storage = storage.map_or_else(
        || Item::Level("Stockage", "absent, rien n'est gardé".to_owned(), soft, 0),
        |(used, total)| {
            let state = format!("{} sur {}", amount(used), amount(total));
            Item::Level("Stockage", state, soft, percent(used, total))
        },
    );
    let preferences = phone.preferences();
    let code = if phone.code().is_some() {
        "Activé"
    } else {
        "Désactivé"
    };
    let colors = match preferences.colors {
        Colors::Automatic => "Automatique",
        Colors::Night => "Nuit",
        Colors::Day => "Jour",
    };
    let display = format!(
        "{colors}, texte {}",
        size_name(preferences.size).to_lowercase()
    );
    let (version, waiting) = version_page::summary(&phone.updates);
    let name = (phone.updates.running()).map_or_else(
        || "Rustine".to_owned(),
        |number| format!("Rustine {number}"),
    );
    let button = |label, icon, stop| Button {
        label,
        icon: Some(icon),
        kind: Kind::Secondary,
        action: Action::Stop(stop),
    };
    let access = |right, icon| {
        let action = Action::OpenAccess(right);
        Row::new(access_title(right), access_state(phone, right), action)
            .icon(icon)
            .end(End::Open)
    };
    // Une ligne de plus seulement si une appli s'en sert.
    let asked = |(right, _): &(Right, _)| !phone.grants(*right).all().is_empty();
    let others = [
        (Right::Files, icons::INBOX),
        (Right::Microphone, icons::MICROPHONE),
    ];
    let others = others.into_iter().filter(asked);
    let others = others.map(|(right, icon)| access(right, icon));
    let rows = [
        Row::new(name, version, Action::OpenVersion)
            .icon(icons::RUSTINE)
            .dot(waiting)
            .end(End::Open),
        Row::new("Wi-Fi", wifi_state(phone.wifi.as_ref()), Action::OpenWifi)
            .icon(icons::WIFI)
            .end(End::Open),
        Row::new("Affichage", display, Action::OpenDisplay)
            .icon(icons::SUN)
            .end(End::Open),
        Row::new(
            "Mise en veille",
            preferences.sleep.name(),
            Action::OpenSleep,
        )
        .icon(icons::MOON)
        .end(End::Open),
        Row::new("Code de verrouillage", code, Action::OpenCode)
            .icon(icons::LOCK)
            .end(End::Open),
        access(Right::Internet, icons::GLOBE),
        Row::new("Son et vibration", sound_state(phone), Action::OpenSound)
            .icon(if preferences.volume > 0 {
                icons::SOUND
            } else {
                icons::MUTE
            })
            .end(End::Open),
    ];
    vec![
        battery,
        storage,
        Item::Rows(rows.into_iter().chain(others).collect()),
        Item::Buttons(vec![
            button("Redémarrer", icons::REBOOT, Stop::Reboot),
            button("Éteindre", icons::POWER_OFF, Stop::PowerOff),
        ]),
    ]
}

fn display_items(phone: &Phone) -> Vec<Item<Action>> {
    let preferences = phone.preferences();
    let colors = [
        (Colors::Automatic, "Automatique", "Jour de 7 h à 20 h"),
        (Colors::Night, "Nuit", ""),
        (Colors::Day, "Jour", "Plus lisible au soleil"),
    ];
    let colors = colors.map(|(colors, name, detail)| Row {
        lead: Lead::Choice(colors == preferences.colors),
        ..Row::new(name, detail, Action::Colors(colors))
    });
    let sizes = Size::ALL.map(|size| Row {
        lead: Lead::Choice(size == preferences.size),
        exactly: Some(size.factor()),
        ..Row::new(size_name(size), "", Action::Size(size))
    });
    let level = brightness_percent(phone);
    vec![
        Item::Heading("Couleurs".to_owned()),
        Item::Rows(colors.into()),
        Item::Heading("Taille du texte".to_owned()),
        Item::Rows(sizes.into()),
        Item::Slider(Gauge::Brightness, level),
    ]
}

fn size_name(size: Size) -> &'static str {
    match size {
        Size::Normal => "Normal",
        Size::Large => "Grand",
        Size::Largest => "Très grand",
    }
}

/// Le Wi-Fi en une phrase.
pub fn wifi_state(state: Option<&wifi::State>) -> String {
    let Some(state) = state else {
        return "Indisponible".to_owned();
    };
    let name = state
        .current
        .as_ref()
        .map_or(String::new(), Name::to_string);
    match state.phase {
        wifi::Phase::Off => "Désactivé".to_owned(),
        wifi::Phase::Starting => "Allumage".to_owned(),
        wifi::Phase::On => "Activé, non connecté".to_owned(),
        wifi::Phase::Connecting => format!("Connexion à {name}"),
        wifi::Phase::Connected => format!("Connecté à {name}"),
    }
}

fn percent(part: u64, whole: u64) -> u8 {
    let percent = part.saturating_mul(100).checked_div(whole).unwrap_or(0);
    u8::try_from(percent.min(100)).unwrap_or(100)
}

/// Une taille en Mo, ou en Go au-delà de mille.
fn amount(bytes: u64) -> String {
    const MEGA: u64 = 1_000_000;
    let (unit, name) = if bytes < 1000 * MEGA {
        (MEGA, "Mo")
    } else {
        (1000 * MEGA, "Go")
    };
    let tenths = bytes / (unit / 10);
    format!("{},{} {name}", tenths / 10, tenths % 10)
}

/// Octets utilisés et total de `/data`, si une partition y est montée.
fn storage() -> Option<(u64, u64)> {
    if !data_is_mounted() {
        return None;
    }
    let info = statvfs(Path::new("/data")).ok()?;
    // Ces types changent selon l'architecture.
    #[allow(clippy::useless_conversion)]
    let (size, total, free) = (
        u64::from(info.fragment_size()),
        u64::from(info.blocks()),
        u64::from(info.blocks_free()),
    );
    Some((total.saturating_sub(free) * size, total * size))
}

#[cfg(test)]
impl Settings {
    /// Réglages ouverts sur l'écran Wi-Fi, avec un état inventé.
    pub fn with_wifi(panel: Panel) -> Self {
        Self {
            inner: Inner::Wifi(Box::new(panel)),
            ..Self::default()
        }
    }

    /// Réglages d'un téléphone dont la mémoire est utilisée à un dixième.
    pub fn with_storage() -> Self {
        Self {
            storage: Some((1_243_000_000, 11_420_000_000)),
            ..Self::default()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{amount, percent};

    #[test]
    fn numbers_are_readable_and_bounded() {
        assert_eq!(amount(62_412_800), "62,4 Mo");
        assert_eq!(amount(0), "0,0 Mo");
        assert_eq!(amount(999_999_999), "999,9 Mo");
        assert_eq!(amount(11_420_000_000), "11,4 Go");
        assert_eq!((percent(1, 3), percent(5, 0), percent(9, 3)), (33, 0, 100));
    }
}
