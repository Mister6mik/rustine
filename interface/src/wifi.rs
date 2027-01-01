//! Écran Wi-Fi des réglages : réseaux alentour, mot de passe et état de la connexion.
//!
//! Le service `wifi` fait le travail. Cet écran lit l'état qu'il publie et lui donne des
//! ordres, sans jamais l'attendre.

use std::time::{Duration, Instant};

use appli::{
    canvas::{Canvas, Rect, WIDTH, at},
    keyboard::{self, Keyboard},
    protocol::Header,
    text,
    theme::{self, MARGIN},
    widgets::{self, Kind, Phase as Touching, Press, TOUCH, Touch},
};
use commun::wifi::{Name, Network, Order, Phase, Secret, State};

use crate::app::TOP;

const ROW: f32 = 60.0;
/// Haut de la liste, sous les deux lignes d'état.
const LIST: f32 = TOP + 68.0;
/// Le doigt peut trembler d'autant sans faire défiler.
const SLACK: f32 = 8.0;
/// Temps entre deux lectures de l'état.
const REFRESH: Duration = Duration::from_millis(400);
/// Temps entre deux recherches, tant que la liste est affichée sans connexion.
const SEARCH: Duration = Duration::from_secs(20);

/// Doigt posé sur la liste.
#[derive(Clone, Copy, Debug)]
struct Drag {
    finger: usize,
    /// Hauteur du doigt et défilement au départ.
    start: f32,
    offset: f32,
    row: Option<usize>,
    moved: bool,
}

/// Ce que l'écran montre.
#[derive(Debug, Default, PartialEq, Eq)]
enum View {
    #[default]
    List,
    /// Mot de passe d'un réseau, en train d'être tapé.
    Password {
        name: Name,
        secret: Secret,
        visible: bool,
    },
    /// Un réseau connu.
    Detail(Name),
}

/// L'écran Wi-Fi.
pub struct Panel {
    /// Dernier état lu. `None` si le service ne répond pas.
    state: Option<State>,
    view: View,
    offset: f32,
    drag: Option<Drag>,
    press: Press,
    /// Boutons affichés, dans l'ordre de `view`.
    buttons: Vec<Rect>,
    keyboard: Keyboard,
    read_at: Instant,
    search_at: Instant,
    changed: bool,
}

impl Panel {
    pub fn new() -> Self {
        Self::with_state(State::read())
    }

    fn with_state(state: Option<State>) -> Self {
        Self {
            state,
            view: View::List,
            offset: 0.0,
            drag: None,
            press: Press::default(),
            buttons: Vec::new(),
            keyboard: Keyboard::default(),
            read_at: Instant::now() + REFRESH,
            search_at: Instant::now(),
            changed: true,
        }
    }

    pub fn header(&self) -> Header {
        let title = match self.view {
            View::List => "Wi-Fi",
            View::Password { .. } => "Mot de passe",
            View::Detail(_) => "Réseau",
        };
        Header {
            back: true,
            ..Header::new(title)
        }
    }

    /// Flèche retour. Renvoie `false` s'il faut quitter cet écran.
    pub fn back(&mut self) -> bool {
        if self.view == View::List {
            return false;
        }
        self.show(View::List);
        true
    }

    /// Oublie les doigts posés.
    pub fn release(&mut self) {
        self.drag = None;
        self.press = Press::default();
        self.keyboard.release();
        self.changed = true;
    }

    fn show(&mut self, view: View) {
        self.view = view;
        self.release();
    }

    pub fn deadline(&self) -> Instant {
        let repeat = self.keyboard.deadline();
        repeat.map_or(self.read_at, |repeat| repeat.min(self.read_at))
    }

    pub fn tick(&mut self) {
        let typed = self.keyboard.tick();
        self.type_bytes(&typed);
        if self.read_at > Instant::now() {
            return;
        }
        self.read_at = Instant::now() + REFRESH;
        let state = State::read();
        if state != self.state {
            self.state = state;
            self.changed = true;
        }
        let idle = self.view == View::List
            && self.drag.is_none()
            && self.phase() == Phase::On
            && self.state.as_ref().is_some_and(|state| !state.searching);
        if idle && self.search_at <= Instant::now() {
            self.order(&Order::Search);
        }
    }

    fn order(&mut self, order: &Order) {
        if matches!(order, Order::Search | Order::TurnOn) {
            self.search_at = Instant::now() + SEARCH;
        }
        // Un service absent se voit déjà à son état.
        let _ = order.send();
        self.changed = true;
    }

    fn phase(&self) -> Phase {
        self.state.as_ref().map_or(Phase::Off, |state| state.phase)
    }

    fn networks(&self) -> &[Network] {
        self.state.as_ref().map_or(&[], |state| &state.networks)
    }

    fn is_current(&self, name: &Name) -> bool {
        let current = self.state.as_ref().and_then(|state| state.current.as_ref());
        current == Some(name)
    }

    pub fn touch(&mut self, touch: Touch, height: f32) {
        self.changed = true;
        let chosen = self.press.handle(touch, &self.buttons);
        if matches!(self.view, View::Password { .. }) {
            let typed = self.keyboard.handle(touch, height - keyboard::HEIGHT);
            self.type_bytes(&typed);
        }
        if let Some(button) = chosen {
            self.activate(button);
        } else if self.view == View::List {
            self.drag(touch);
        }
    }

    fn activate(&mut self, button: usize) {
        let off = self.phase() == Phase::Off;
        match (&mut self.view, button) {
            (View::List, 0) if off => self.order(&Order::TurnOn),
            (View::List, 0) => self.order(&Order::TurnOff),
            (View::List, _) => self.order(&Order::Search),
            (View::Password { visible, .. }, 0) => *visible = !*visible,
            (View::Password { .. }, _) => self.submit(),
            (View::Detail(name), 0) => {
                let order = Order::Forget(name.clone());
                self.order(&order);
                self.show(View::List);
            }
            (View::Detail(name), _) => {
                let order = Order::Connect(name.clone(), None);
                self.order(&order);
                self.show(View::List);
            }
        }
    }

    fn submit(&mut self) {
        let View::Password { name, secret, .. } = &self.view else {
            return;
        };
        if is_ready(secret) {
            let order = Order::Connect(name.clone(), Some(secret.clone()));
            self.order(&order);
            self.show(View::List);
        }
    }

    fn type_bytes(&mut self, bytes: &[u8]) {
        let View::Password { secret, .. } = &mut self.view else {
            return;
        };
        match bytes {
            [] => {}
            [0x7f] => {
                secret.0.pop();
            }
            b"\r" => self.submit(),
            // Un mot de passe WPA2 n'a pas d'accent. Le reste est une flèche ou un raccourci.
            [byte @ b' '..=b'~'] if secret.0.len() < 63 => secret.0.push(char::from(*byte)),
            _ => {}
        }
        self.changed = true;
    }

    /// Bas de la partie qui défile.
    fn bottom(&self) -> f32 {
        self.buttons.first().map_or(LIST, |button| button.y) - MARGIN
    }

    fn rows_height(&self) -> f32 {
        self.networks().iter().map(|_| ROW).sum()
    }

    fn row_at(&self, y: f32) -> Option<usize> {
        let mut bottom = LIST - self.offset;
        self.networks().iter().position(|_| {
            bottom += ROW;
            (bottom - ROW..bottom).contains(&y)
        })
    }

    fn drag(&mut self, touch: Touch) {
        match (touch.phase, self.drag) {
            (Touching::Down, None) if (LIST..self.bottom()).contains(&touch.at.y) => {
                self.drag = Some(Drag {
                    finger: touch.finger,
                    start: touch.at.y,
                    offset: self.offset,
                    row: self.row_at(touch.at.y),
                    moved: false,
                });
            }
            (Touching::Move, Some(mut drag)) if drag.finger == touch.finger => {
                let distance = touch.at.y - drag.start;
                drag.moved |= distance.abs() > SLACK;
                self.drag = Some(drag);
                if drag.moved {
                    self.offset = (drag.offset - distance).clamp(0.0, self.most());
                }
            }
            (Touching::Up, Some(drag)) if drag.finger == touch.finger => {
                self.drag = None;
                let row = drag.row.filter(|_| !drag.moved);
                if let Some(network) = row.and_then(|row| self.networks().get(row)) {
                    self.choose(&network.clone());
                }
            }
            _ => {}
        }
    }

    /// Défilement le plus grand.
    fn most(&self) -> f32 {
        (self.rows_height() + LIST - self.bottom()).max(0.0)
    }

    fn choose(&mut self, network: &Network) {
        let name = network.name.clone();
        if network.known || self.is_current(&name) {
            self.show(View::Detail(name));
        } else if network.security == commun::wifi::Security::Open {
            self.order(&Order::Connect(name, None));
        } else if network.security.is_supported() {
            self.show(View::Password {
                name,
                secret: Secret::default(),
                visible: false,
            });
        }
    }

    pub fn draw(&mut self, canvas: &mut Canvas, full: bool) {
        if !std::mem::take(&mut self.changed) && !full {
            return;
        }
        let height = canvas.height();
        canvas.fill(Rect::new(0.0, TOP, WIDTH, height - TOP), theme::BACKGROUND);
        match &self.view {
            View::List => self.draw_list(canvas),
            View::Password {
                name,
                secret,
                visible,
            } => {
                let top = TOP + 124.0;
                self.buttons = widgets::pair(top).to_vec();
                draw_password(canvas, name, secret, *visible);
                let pressed = self.press.current();
                let eye = if *visible { "Cacher" } else { "Montrer" };
                let kind = if is_ready(secret) {
                    Kind::Main
                } else {
                    Kind::Secondary
                };
                let labels = [(eye, Kind::Secondary), ("Se connecter", kind)];
                for (index, (place, (label, kind))) in self.buttons.iter().zip(labels).enumerate() {
                    widgets::button(canvas, *place, kind, None, label, pressed == Some(index));
                }
                self.keyboard.draw(canvas, height - keyboard::HEIGHT);
            }
            View::Detail(name) => {
                let name = name.clone();
                self.draw_detail(canvas, &name);
            }
        }
    }

    fn draw_list(&mut self, canvas: &mut Canvas) {
        let (title, detail) = self.summary();
        let title = fit(canvas, text::LABEL, &title, WIDTH - 2.0 * MARGIN);
        canvas.text(at(MARGIN, TOP + 8.0), text::LABEL, theme::TEXT, &title);
        let problem = self.state.as_ref().is_some_and(|s| s.problem.is_some());
        let color = if problem {
            theme::GLUE
        } else {
            theme::TEXT_SOFT
        };
        canvas.text(at(MARGIN, TOP + 34.0), text::DETAIL, color, &detail);

        let place = canvas.height() - MARGIN - TOUCH;
        let pressed = self.press.current();
        let off = self.phase() == Phase::Off;
        let labels: &[(&str, Kind)] = if self.state.is_none() {
            self.buttons.clear();
            return;
        } else if off {
            self.buttons = vec![Rect::new(MARGIN, place, WIDTH - 2.0 * MARGIN, TOUCH)];
            &[("Allumer", Kind::Main)]
        } else {
            self.buttons = widgets::pair(place).to_vec();
            &[("Éteindre", Kind::Secondary), ("Chercher", Kind::Secondary)]
        };
        for (index, (place, (label, kind))) in self.buttons.iter().zip(labels).enumerate() {
            widgets::button(canvas, *place, *kind, None, label, pressed == Some(index));
        }
        if !off {
            self.offset = self.offset.min(self.most());
            let bottom = self.bottom();
            canvas.clipped(LIST, bottom, |canvas| self.draw_rows(canvas));
        }
    }

    /// Deux lignes : où en est le Wi-Fi, et une précision.
    fn summary(&self) -> (String, String) {
        let Some(state) = &self.state else {
            return (
                "Indisponible".to_owned(),
                "Le service Wi-Fi ne répond pas.".to_owned(),
            );
        };
        let name = state.current.as_ref().map(Name::to_string);
        let name = name.unwrap_or_default();
        let (title, detail) = match state.phase {
            Phase::Off => ("Éteint".to_owned(), ""),
            Phase::Starting => ("Allumage de la radio…".to_owned(), "Quelques secondes."),
            Phase::On if state.searching => ("Recherche des réseaux…".to_owned(), ""),
            Phase::On => ("Allumé".to_owned(), "Choisis un réseau."),
            Phase::Connecting => (format!("Connexion à {name}…"), ""),
            Phase::Connected => (format!("Connecté à {name}"), ""),
        };
        let detail = match (&state.problem, &state.address) {
            (Some(problem), _) => problem.clone(),
            (None, Some(address)) => format!("Adresse {address}"),
            (None, None) => detail.to_owned(),
        };
        (title, detail)
    }

    fn draw_rows(&self, canvas: &mut Canvas) {
        let top = LIST - self.offset;
        let paper = Rect::new(MARGIN, top, WIDTH - 2.0 * MARGIN, self.rows_height());
        canvas.rounded(paper, theme::RADIUS, theme::SURFACE);
        let pressed = self.drag.filter(|drag| !drag.moved).and_then(|d| d.row);
        let mut y = top;
        for (index, network) in self.networks().iter().enumerate() {
            let usable = network.security.is_supported();
            let (ink, soft) = if pressed == Some(index) && usable {
                let row = Rect::new(MARGIN, y, paper.w, ROW);
                canvas.rounded(row, theme::RADIUS, theme::TEXT);
                (theme::BACKGROUND, theme::BACKGROUND)
            } else {
                if index > 0 {
                    canvas.fill(Rect::new(MARGIN, y, paper.w, 1.0), theme::LINE);
                }
                let ink = if usable {
                    theme::TEXT
                } else {
                    theme::TEXT_SOFT
                };
                (ink, theme::TEXT_SOFT)
            };
            let strength = strength(network.signal);
            let width = canvas.measure(text::DETAIL, strength);
            let right = MARGIN + paper.w - 16.0;
            canvas.text(at(right - width, y + 20.0), text::DETAIL, soft, strength);
            let mut left = MARGIN + 16.0;
            if self.is_current(&network.name) && self.phase() == Phase::Connected {
                canvas.disc(at(left + 5.0, y + 20.0), 5.0, theme::PATCH);
                left += 18.0;
            }
            let room = right - width - 12.0 - left;
            let name = fit(canvas, text::LABEL, &network.name.to_string(), room);
            canvas.text(at(left, y + 8.0), text::LABEL, ink, &name);
            canvas.text(
                at(MARGIN + 16.0, y + 32.0),
                text::DETAIL,
                soft,
                &kind(network),
            );
            y += ROW;
        }
    }

    fn draw_detail(&mut self, canvas: &mut Canvas, name: &Name) {
        let room = WIDTH - 2.0 * MARGIN;
        let title = fit(canvas, text::TITLE, &name.to_string(), room);
        canvas.text(at(MARGIN, TOP + 16.0), text::TITLE, theme::TEXT, &title);
        let here = self.is_current(name) && self.phase() == Phase::Connected;
        let mut lines = Vec::new();
        if here {
            lines.push("Connecté".to_owned());
            let address = self.state.as_ref().and_then(|s| s.address.as_ref());
            lines.extend(address.map(|address| format!("Adresse {address}")));
        }
        match self.networks().iter().find(|n| n.name == *name) {
            Some(network) => lines.push(format!(
                "Protection {}, signal {}",
                network.security.label(),
                strength(network.signal).to_lowercase()
            )),
            None => lines.push("Hors de portée".to_owned()),
        }
        let mut y = TOP + 60.0;
        for line in lines {
            canvas.text(at(MARGIN, y), text::BODY, theme::TEXT_SOFT, &line);
            y += 28.0;
        }
        let place = canvas.height() - MARGIN - TOUCH;
        let mut labels = vec![("Oublier", Kind::Danger)];
        self.buttons = if here {
            vec![Rect::new(MARGIN, place, room, TOUCH)]
        } else {
            labels.push(("Se connecter", Kind::Main));
            widgets::pair(place).to_vec()
        };
        let pressed = self.press.current();
        for (index, (place, (label, kind))) in self.buttons.iter().zip(labels).enumerate() {
            widgets::button(canvas, *place, kind, None, label, pressed == Some(index));
        }
    }
}

/// Longueurs permises par WPA2.
fn is_ready(secret: &Secret) -> bool {
    secret.0.len() >= 8
}

fn draw_password(canvas: &mut Canvas, name: &Name, secret: &Secret, visible: bool) {
    let room = WIDTH - 2.0 * MARGIN;
    let title = fit(canvas, text::LABEL, &name.to_string(), room);
    canvas.text(at(MARGIN, TOP + 12.0), text::LABEL, theme::TEXT, &title);
    let field = Rect::new(MARGIN, TOP + 48.0, room, 56.0);
    canvas.rounded(field, theme::RADIUS, theme::SURFACE);
    let shown: String = if visible {
        secret.0.clone()
    } else {
        // Le dernier caractère reste visible, pour repérer une faute de frappe.
        let hidden = secret.0.len().saturating_sub(1);
        let last = secret.0.get(hidden..).unwrap_or_default();
        "*".repeat(hidden) + last
    };
    // La fin compte : c'est là qu'on écrit.
    let mut shown = shown.as_str();
    while canvas.measure(text::KEY, shown) > room - 40.0 {
        shown = shown.get(1..).unwrap_or_default();
    }
    let left = MARGIN + 16.0;
    let end = left + canvas.text(at(left, field.y + 16.0), text::KEY, theme::TEXT, shown);
    canvas.fill(
        Rect::new(end + 2.0, field.y + 14.0, 2.0, 28.0),
        theme::PATCH,
    );
    let hint = match secret.0.len() {
        0 => "De 8 à 63 caractères.".to_owned(),
        count @ ..8 => format!("Encore {} au moins.", 8 - count),
        count => format!("{count} caractères."),
    };
    let under = at(MARGIN, TOP + 188.0);
    canvas.text(under, text::DETAIL, theme::TEXT_SOFT, &hint);
}

/// Raccourcit un texte pour qu'il tienne dans `room`.
fn fit(canvas: &mut Canvas, style: text::Style, text: &str, room: f32) -> String {
    if canvas.measure(style, text) <= room {
        return text.to_owned();
    }
    let mut short = text.to_owned();
    while short.pop().is_some() {
        let candidate = format!("{}…", short.trim_end());
        if canvas.measure(style, &candidate) <= room {
            return candidate;
        }
    }
    String::new()
}

fn strength(signal: i32) -> &'static str {
    match signal {
        -60.. => "Fort",
        -75.. => "Moyen",
        _ => "Faible",
    }
}

fn kind(network: &Network) -> String {
    use commun::wifi::Security;
    let kind = match network.security {
        Security::Open => "Ouvert, sans protection",
        Security::Wpa2 => "WPA2",
        Security::Old => "Trop ancien, pas géré",
        Security::Wpa3 => "WPA3, pas encore géré",
        Security::Enterprise => "Entreprise, pas géré",
    };
    if network.known {
        format!("Connu, {kind}")
    } else {
        kind.to_owned()
    }
}

#[cfg(test)]
pub mod tests {
    use appli::canvas::Point;
    use commun::wifi::Security;

    use super::*;

    const HEIGHT: f32 = 780.0;

    /// Un état inventé, pour dessiner l'écran.
    pub fn example(phase: Phase) -> State {
        let network = |name: &str, signal, security, known| Network {
            name: Name(name.as_bytes().to_vec()),
            signal,
            security,
            known,
        };
        let mut networks = vec![
            network("Chez Ferris", -42, Security::Wpa2, true),
            network("Le crabe du troisième étage", -58, Security::Wpa2, false),
            network("Café du port", -66, Security::Open, false),
            network("Atelier", -71, Security::Wpa3, false),
            network("Bureau", -79, Security::Enterprise, false),
        ];
        networks.extend(
            (1..7).map(|n| network(&format!("Voisin {n}"), -80 - n, Security::Wpa2, false)),
        );
        let connected = phase == Phase::Connected;
        State {
            phase,
            current: connected.then(|| Name(b"Chez Ferris".to_vec())),
            address: connected.then(|| "192.168.1.23".to_owned()),
            networks,
            ..State::default()
        }
    }

    pub fn panel(phase: Phase) -> Panel {
        let mut panel = Panel::with_state(Some(example(phase)));
        // Les essais ne lisent pas le vrai service.
        panel.read_at = Instant::now() + Duration::from_secs(3600);
        panel
    }

    fn slide(panel: &mut Panel, from: Point, to: Point) {
        for (phase, at) in [
            (Touching::Down, from),
            (Touching::Move, to),
            (Touching::Up, to),
        ] {
            let touch = Touch {
                finger: 0,
                phase,
                at,
            };
            panel.touch(touch, HEIGHT);
        }
    }

    fn tap(panel: &mut Panel, x: f32, y: f32) {
        slide(panel, at(x, y), at(x, y));
    }

    fn drawn(phase: Phase) -> Result<(Panel, Canvas), &'static str> {
        let (mut panel, mut canvas) = (panel(phase), Canvas::new(720, 1560)?);
        panel.draw(&mut canvas, true);
        Ok((panel, canvas))
    }

    #[test]
    fn a_new_network_asks_for_its_password() -> Result<(), &'static str> {
        let (mut panel, mut canvas) = drawn(Phase::On)?;
        tap(&mut panel, 100.0, LIST + ROW * 1.5);
        panel.draw(&mut canvas, false);
        assert!(matches!(panel.view, View::Password { .. }));
        // Trop court : « Entrée » ne fait rien.
        for key in [b"m", b"o", b"t", b"x", b"\x7f", b"\r"] {
            panel.type_bytes(key);
        }
        panel.type_bytes(b"\x1b[D");
        let View::Password { secret, .. } = &panel.view else {
            return Err("écran quitté trop tôt");
        };
        assert_eq!(secret.0, "mot");
        for _ in 0..5 {
            panel.type_bytes(b"1");
        }
        panel.type_bytes(b"\r");
        assert_eq!(panel.view, View::List);
        Ok(())
    }

    #[test]
    fn known_and_unsupported_networks_do_not_ask() -> Result<(), &'static str> {
        let (mut panel, _) = drawn(Phase::Connected)?;
        tap(&mut panel, 100.0, LIST + ROW * 3.5);
        assert_eq!(panel.view, View::List, "WPA3");
        tap(&mut panel, 100.0, LIST + ROW * 0.5);
        assert!(matches!(panel.view, View::Detail(_)));
        assert!(panel.back() && !panel.back());
        Ok(())
    }

    #[test]
    fn the_list_scrolls_to_its_end_and_no_further() -> Result<(), &'static str> {
        let (mut panel, _) = drawn(Phase::On)?;
        slide(&mut panel, at(100.0, 500.0), at(100.0, -900.0));
        assert!((panel.offset - panel.most()).abs() < 0.01 && panel.offset > 0.0);
        assert_eq!(panel.view, View::List, "glisser ne choisit rien");
        slide(&mut panel, at(100.0, 300.0), at(100.0, 2000.0));
        assert!(panel.offset.abs() < 0.01);
        Ok(())
    }
}
