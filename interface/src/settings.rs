//! Réglages, rangés selon quatre questions : se connecter, voir et entendre, protéger, et ce
//! téléphone. Chaque tuile dit son état.

use std::{path::Path, time::Instant};

use commun::wifi::{self, Name, Order};
use nix::sys::statvfs::statvfs;
use son::{LOUDEST, Sound};

use crate::{
    access::{Right, is_enforced},
    app::{App, Place, TOP},
    code_panel::CodePanel,
    family::{BLUE, PINK, WHITE, YELLOW},
    log::log,
    mobile::{self, Copied},
    packages::data_is_mounted,
    page::{Button, Choice, End, Gauge, Hit, Item, Lead, Page, Row, Sample, Tile},
    phone::{Errand, Phone, Stop, battery_state},
    preferences::{Colors, Preferences, Sleep},
    shade::{brightness_percent, volume_percent},
    sim_panel::{self, SimPanel},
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
    /// Allumer ou couper le Wi-Fi sur place.
    ToggleWifi,
    OpenMobile,
    ToggleMobile,
    CopyReport,
    OpenSim,
    OpenDisplay,
    OpenSleep,
    OpenCode,
    OpenAccess,
    OpenBattery,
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
    Mobile(Copied),
    /// Le code de la carte SIM.
    Sim(Box<SimPanel>),
    Display,
    Sleep,
    Code(Box<CodePanel>),
    Access,
    Sound,
    Battery,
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
            Action::ToggleWifi => toggle_wifi(phone),
            Action::OpenMobile => self.show(Inner::Mobile(Copied::No)),
            Action::ToggleMobile => {
                mobile::toggle(phone.modem.as_ref());
                self.show(Inner::Mobile(Copied::No));
            }
            Action::OpenSim => self.show(Inner::Sim(Box::default())),
            Action::CopyReport => self.inner = Inner::Mobile(copy_report()),
            Action::OpenWifi => self.show(Inner::Wifi(Box::default())),
            Action::OpenDisplay => self.show(Inner::Display),
            Action::OpenSleep => self.show(Inner::Sleep),
            Action::OpenCode => self.show(Inner::Code(Box::default())),
            Action::OpenSound => self.show(Inner::Sound),
            Action::Listen => phone.play(Sound::Ring),
            Action::OpenAccess => self.show(Inner::Access),
            Action::OpenBattery => self.show(Inner::Battery),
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
        let title = match &self.inner {
            Inner::Nothing => return Header::new(self.name()),
            Inner::Version(page) => return page.header(),
            Inner::Wifi(panel) => return panel.header(),
            Inner::Code(_) => return CodePanel::header(),
            Inner::Mobile(_) => "Réseau mobile",
            Inner::Sim(_) => "Carte SIM",
            Inner::Display => "Écran",
            Inner::Access => "Accès des applis",
            Inner::Sound => "Son et vibration",
            Inner::Sleep => "Mise en veille",
            Inner::Battery => "Batterie",
        };
        Header {
            back: true,
            ..Header::new(title)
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
            Inner::Sim(_) if !self.direct => {
                self.show(Inner::Mobile(Copied::No));
                return true;
            }
            Inner::Sleep if !self.direct => {
                self.show(Inner::Display);
                return true;
            }
            _ => false,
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
            Place::Mobile => Inner::Mobile(Copied::No),
            Place::Sim => Inner::Sim(Box::default()),
            Place::Display => Inner::Display,
            Place::Version => Inner::Version(Box::default()),
            Place::Sound => Inner::Sound,
            Place::Sleep => Inner::Sleep,
            Place::Code => Inner::Code(Box::default()),
            Place::Access => Inner::Access,
            Place::Battery => Inner::Battery,
            Place::Arrange => return,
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
            Inner::Sim(panel) => panel.release(),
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
                    Some(Exit::Journal) => phone.errand = Some(Errand::Journal),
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
            Inner::Sim(panel) => {
                if panel.touch(touch) {
                    self.show(Inner::Mobile(Copied::No));
                }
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
        // La carte a accepté son code, ou la puce s'est arrêtée.
        let open = matches!(&self.inner, Inner::Sim(_));
        if open && !sim_panel::is_wanted(phone.modem.as_ref()) {
            self.show(Inner::Mobile(Copied::No));
        }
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
            Inner::Sim(panel) => {
                if let Some(state) = &phone.modem {
                    panel.draw(canvas, state, full);
                }
                return;
            }
            Inner::Nothing => main_items(phone, self.storage),
            Inner::Mobile(copied) => {
                let modem = phone.modem.as_ref();
                mobile::items(
                    modem,
                    *copied,
                    mobile::Actions {
                        toggle: Action::ToggleMobile,
                        code: Action::OpenSim,
                        copy: Action::CopyReport,
                    },
                )
            }
            Inner::Display => display_items(phone),
            Inner::Sleep => sleep_items(phone),
            Inner::Access => access_items(phone),
            Inner::Battery => battery_items(phone, self.storage),
            Inner::Sound => sound_items(phone),
        };
        self.page.set(items);
        self.page.draw(canvas, (TOP, self.height), full);
    }
}

fn copy_report() -> Copied {
    match mobile::copy_report() {
        Ok(()) => Copied::Done,
        Err(e) => {
            log(&format!("compte rendu : {e}"));
            Copied::Failed
        }
    }
}

/// Allume ou coupe le Wi-Fi.
pub fn toggle_wifi(phone: &Phone) {
    let off = phone.wifi.as_ref().map(|state| state.phase) == Some(wifi::Phase::Off);
    let order = if off { Order::TurnOn } else { Order::TurnOff };
    // Un service absent se voit déjà à son état.
    let _ = order.send();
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

/// Ce que chaque droit permet, le plus sensible en premier.
const RIGHTS: [(Right, &str); 3] = [
    (Right::Microphone, "Écouter avec le micro"),
    (Right::Internet, "Aller sur internet"),
    (Right::Files, "Lire les fichiers reçus"),
];

/// Qui a le droit de faire quoi. Une partie que personne n'a demandée n'apparaît pas.
fn access_items(phone: &Phone) -> Vec<Item<Action>> {
    let mut items = Vec::new();
    for (right, title) in RIGHTS {
        let grants = phone.grants(right).all();
        if grants.is_empty() {
            continue;
        }
        let rows = grants.iter().enumerate().map(|(index, grant)| {
            let row = Row::new(&grant.name, "", Action::Access(right, index));
            let row = row.end(End::Switch(grant.allowed));
            // Une appli retirée a pu laisser sa réponse.
            match phone.desk.find(&grant.id) {
                Some(entry) => row.tile(entry.icon.clone(), entry.family.paper(), 40.0),
                None => row,
            }
        });
        items.push(Item::Heading(title.to_owned()));
        items.push(Item::Rows(rows.collect()));
    }
    let explanation = if items.is_empty() {
        "Aucune appli n'a demandé le micro, internet ou tes fichiers."
    } else if is_enforced() {
        "Une appli demande la première fois. Sans ton accord, elle n'entend, ne lit et n'envoie \
         rien."
    } else {
        "Le noyau de ce téléphone ne sait pas bloquer internet pour une seule appli. Une appli \
         qui n'attend pas ton accord pourrait se connecter."
    };
    items.push(Item::Text(explanation.to_owned(), theme::TEXT_SOFT));
    items
}

/// Combien d'applis ont au moins un droit.
fn access_state(phone: &Phone) -> String {
    let all = RIGHTS
        .iter()
        .flat_map(|(right, _)| phone.grants(*right).all());
    let mut allowed: Vec<_> = all.filter(|g| g.allowed).map(|g| g.id.as_str()).collect();
    allowed.sort_unstable();
    allowed.dedup();
    match allowed.len() {
        0 => "Aucune appli".to_owned(),
        1 => "1 appli autorisée".to_owned(),
        count => format!("{count} applis autorisées"),
    }
}

fn sound_state(phone: &Phone) -> String {
    if phone.preferences().volume == 0 {
        "Silencieux".to_owned()
    } else {
        format!("Volume {} %", volume_percent(phone))
    }
}

fn display_state(preferences: Preferences) -> String {
    let colors = match preferences.colors {
        Colors::Automatic => "Auto",
        Colors::Night => "Nuit",
        Colors::Day => "Jour",
    };
    let size = size_name(preferences.size).to_lowercase();
    format!("{colors}, texte {size}")
}

/// Les deux niveaux : la charge et la place.
fn battery_items(phone: &Phone, storage: Option<(u64, u64)>) -> Vec<Item<Action>> {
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
    vec![battery, storage]
}

fn battery_summary(phone: &Phone, storage: Option<(u64, u64)>) -> String {
    let charge = phone.status.battery.as_ref();
    let charge = charge.map_or_else(|| "Absente".to_owned(), commun::Reading::label);
    match storage {
        Some((used, total)) => {
            let free = total.saturating_sub(used) / 1_000_000;
            let free = if free < 1000 {
                format!("{free} Mo")
            } else {
                format!("{} Go", free / 1000)
            };
            format!("{charge}, {free} libres")
        }
        None => charge,
    }
}

/// Quatre questions : se connecter, voir et entendre, protéger, ce téléphone. Un réglage nouveau
/// va dans l'une d'elles.
fn main_items(phone: &Phone, storage: Option<(u64, u64)>) -> Vec<Item<Action>> {
    let preferences = phone.preferences();
    let code = if phone.code().is_some() {
        "Activé"
    } else {
        "Désactivé"
    };
    let (version, waiting) = version_page::summary(&phone.updates);
    let name = (phone.updates.running()).map_or_else(
        || "Rustine".to_owned(),
        |number| format!("Rustine {number}"),
    );
    let sound = if preferences.volume > 0 {
        icons::SOUND
    } else {
        icons::MUTE
    };
    let tile = |icon, paper, name: &str, detail: String, action| Tile {
        icon,
        paper,
        name: name.to_owned(),
        detail,
        dot: false,
        action,
    };
    let display = display_state(preferences);
    let (access, charge) = (access_state(phone), battery_summary(phone, storage));
    let groups = [
        (
            "Voir et entendre",
            [
                tile(icons::SUN, YELLOW, "Écran", display, Action::OpenDisplay),
                tile(sound, YELLOW, "Son", sound_state(phone), Action::OpenSound),
            ],
        ),
        (
            "Protéger",
            [
                tile(icons::LOCK, PINK, "Code", code.to_owned(), Action::OpenCode),
                tile(icons::PERSON, PINK, "Accès", access, Action::OpenAccess),
            ],
        ),
        (
            "Ce téléphone",
            [
                Tile {
                    dot: waiting,
                    ..tile(icons::RUSTINE, WHITE, &name, version, Action::OpenVersion)
                },
                tile(
                    icons::BATTERY,
                    WHITE,
                    "Batterie",
                    charge,
                    Action::OpenBattery,
                ),
            ],
        ),
    ];
    let wifi = phone.wifi.as_ref();
    let on = wifi.is_some_and(|state| state.phase != wifi::Phase::Off);
    let wifi = Row {
        switch: wifi.map(|_| Action::ToggleWifi),
        ..Row::new("Wi-Fi", wifi_state(wifi), Action::OpenWifi)
            .tile(icons::WIFI, BLUE, 36.0)
            .end(End::Switch(on))
    };
    let mobile = mobile::summary(phone.modem.as_ref());
    let mobile = Row::new("Réseau mobile", mobile, Action::OpenMobile)
        .tile(icons::SIM, BLUE, 36.0)
        .end(End::Open);
    let mut items = vec![
        Item::Heading("Se connecter".to_owned()),
        Item::Rows(vec![wifi, mobile]),
    ];
    // Un texte très grand ne tient pas dans des tuiles : elles deviennent des lignes.
    let wide = preferences.size == Size::Largest;
    for (title, tiles) in groups {
        items.push(Item::Heading(title.to_owned()));
        items.push(if wide {
            let row = |tile: Tile<Action>| {
                Row::new(tile.name, tile.detail, tile.action)
                    .tile(tile.icon, tile.paper, 48.0)
                    .dot(tile.dot)
                    .end(End::Open)
            };
            Item::Rows(tiles.into_iter().map(row).collect())
        } else {
            Item::Tiles(tiles.into())
        });
    }
    let button = |label, icon, stop| Button {
        label,
        icon: Some(icon),
        kind: Kind::Secondary,
        action: Action::Stop(stop),
    };
    items.push(Item::Buttons(vec![
        button("Redémarrer", icons::REBOOT, Stop::Reboot),
        button("Éteindre", icons::POWER_OFF, Stop::PowerOff),
    ]));
    items
}

/// Les choix se montrent, et agissent tout de suite.
fn display_items(phone: &Phone) -> Vec<Item<Action>> {
    let preferences = phone.preferences();
    let colors = [
        (Colors::Automatic, "Auto", Sample::Both),
        (Colors::Night, "Nuit", Sample::Night),
        (Colors::Day, "Jour", Sample::Day),
    ];
    let colors = colors.map(|(colors, name, sample)| Choice {
        sample,
        name,
        chosen: colors == preferences.colors,
        action: Action::Colors(colors),
    });
    let sizes = Size::ALL.map(|size| Choice {
        sample: Sample::Letters(size.factor()),
        name: size_name(size),
        chosen: size == preferences.size,
        action: Action::Size(size),
    });
    let sleep = match preferences.sleep {
        Sleep::Never => "Jamais".to_owned(),
        sleep => format!("Après {}", sleep.name()),
    };
    let sleep = Row::new("Mise en veille", sleep, Action::OpenSleep);
    vec![
        Item::Slider(Gauge::Brightness, brightness_percent(phone)),
        Item::Heading("Couleurs".to_owned()),
        Item::Choices(colors.into()),
        Item::Heading("Taille du texte".to_owned()),
        Item::Choices(sizes.into()),
        Item::Rows(vec![sleep.icon(icons::MOON).end(End::Open)]),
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
