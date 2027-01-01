//! Écran Wi-Fi des réglages : réseaux alentour, mot de passe et suivi de la connexion.
//!
//! Le service `wifi` fait le travail. Cet écran lit l'état qu'il publie et lui donne des
//! ordres, sans jamais l'attendre.

use std::time::{Duration, Instant};

use appli::{
    canvas::{Canvas, Rect, WIDTH, at},
    dialog::{Answer, Dialog},
    icons,
    keyboard::{self, Keyboard},
    protocol::{self, Header, Sign},
    text,
    theme::{self, MARGIN},
    widgets::{self, Kind, Press, TOUCH, Touch},
};
use commun::wifi::{Name, Network, Order, Phase, Secret, Security, State, Step};

use crate::{
    app::TOP,
    page::{Button, End, Hit, Item, Lead, Page, Row},
};

/// Temps entre deux lectures de l'état.
const REFRESH: Duration = Duration::from_millis(400);
/// Temps entre deux recherches, tant que la liste est affichée sans connexion.
const SEARCH: Duration = Duration::from_secs(20);
/// Temps laissé au service pour commencer une connexion demandée.
const GRACE: Duration = Duration::from_secs(3);
/// Une étape plus longue mérite une explication.
const SLOW: Duration = Duration::from_secs(10);
/// Longueurs permises par WPA2.
const SHORTEST: usize = 8;
const LONGEST: usize = 63;

/// Ce que fait un appui.
#[derive(Clone, Debug, PartialEq)]
enum Action {
    Toggle,
    /// Rejoindre ce réseau.
    Join(Network),
    /// Montrer le réseau connecté.
    Details(Name),
    /// Suivre la connexion en cours.
    Follow(Name),
    Forget,
    Cancel,
    Retry,
}

/// Une connexion demandée, suivie étape par étape.
#[derive(Debug)]
struct Joining {
    name: Name,
    /// Gardé pour réessayer, jusqu'à la connexion ou la sortie de l'écran.
    secret: Option<Secret>,
    asked_at: Instant,
    /// Le service s'en occupe, ou s'en est occupé.
    seen: bool,
    step: Step,
    step_at: Instant,
    slow: bool,
    /// Pourquoi elle a échoué.
    failure: Option<String>,
}

impl Joining {
    fn new(name: Name, secret: Option<Secret>) -> Self {
        Self {
            name,
            secret,
            asked_at: Instant::now(),
            seen: false,
            step: Step::default(),
            step_at: Instant::now(),
            slow: false,
            failure: None,
        }
    }
}

/// Mot de passe en train d'être tapé.
#[derive(Debug)]
struct Password {
    name: Name,
    secret: Secret,
    visible: bool,
    /// La borne vient de le refuser.
    refused: bool,
}

/// Ce que l'écran montre.
#[derive(Debug, Default)]
enum View {
    #[default]
    List,
    Password(Password),
    Joining(Joining),
    /// Le réseau connecté.
    Details(Name),
}

/// L'écran Wi-Fi.
pub struct Panel {
    /// Dernier état lu. `None` si le service ne répond pas.
    state: Option<State>,
    view: View,
    page: Page<Action>,
    /// « Oublier ce réseau ? »
    question: Option<Dialog>,
    press: Press,
    /// « Montrer », puis « Se connecter », sur l'écran du mot de passe.
    buttons: [Rect; 2],
    keyboard: Keyboard,
    read_at: Instant,
    search_at: Instant,
    changed: bool,
    /// Tout est à redessiner.
    redraw: bool,
}

impl Default for Panel {
    fn default() -> Self {
        Self::with_state(State::read())
    }
}

impl Panel {
    fn with_state(state: Option<State>) -> Self {
        Self {
            state,
            view: View::List,
            page: Page::default(),
            question: None,
            press: Press::default(),
            buttons: [Rect::default(); 2],
            keyboard: Keyboard::password(),
            read_at: Instant::now() + REFRESH,
            search_at: Instant::now(),
            changed: true,
            redraw: true,
        }
    }

    /// Vrai si le clavier est ouvert.
    pub fn is_typing(&self) -> bool {
        matches!(self.view, View::Password(_))
    }

    pub fn header(&self) -> Header {
        let title = match self.view {
            View::List => "Wi-Fi",
            View::Password(_) => "Mot de passe",
            View::Joining(_) => "Connexion",
            View::Details(_) => "Réseau",
        };
        let ready = !matches!(self.phase(), Phase::Off | Phase::Starting);
        let search = matches!(self.view, View::List) && ready;
        Header {
            back: true,
            action: search.then(|| protocol::Action {
                sign: Sign::Word,
                label: "Chercher".to_owned(),
            }),
            ..Header::new(title)
        }
    }

    /// Flèche retour. Renvoie `false` s'il faut quitter cet écran.
    pub fn back(&mut self) -> bool {
        if self.question.take().is_some() {
            self.redraw = true;
            return true;
        }
        if matches!(self.view, View::List) {
            return false;
        }
        self.show(View::List);
        true
    }

    /// « Chercher », dans l'en-tête.
    pub fn action(&mut self) {
        self.order(&Order::Search);
    }

    /// Oublie les doigts posés.
    pub fn release(&mut self) {
        self.page.release();
        self.press = Press::default();
        self.keyboard.release();
        self.changed = true;
    }

    fn show(&mut self, view: View) {
        if matches!(view, View::Password(_)) {
            self.keyboard = Keyboard::password();
        }
        self.view = view;
        self.page = Page::default();
        self.press = Press::default();
        self.question = None;
        self.redraw = true;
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
        self.receive(State::read());
        let idle = matches!(self.view, View::List)
            && self.question.is_none()
            && self.phase() == Phase::On
            && self.state.as_ref().is_some_and(|state| !state.searching);
        if idle && self.search_at <= Instant::now() {
            self.order(&Order::Search);
        }
    }

    /// Prend en compte un nouvel état du service.
    pub fn receive(&mut self, state: Option<State>) {
        if state != self.state {
            self.state = state;
            self.changed = true;
        }
        let (View::Joining(joining), Some(state)) = (&mut self.view, &self.state) else {
            return;
        };
        let here = state.current.as_ref() == Some(&joining.name);
        match state.phase {
            Phase::Connected if here => self.show(View::List),
            Phase::Connecting if here => {
                joining.seen = true;
                if joining.step != state.step || joining.failure.take().is_some() {
                    (joining.step, joining.step_at) = (state.step, Instant::now());
                }
                let slow = joining.step_at.elapsed() >= SLOW;
                self.changed |= slow != joining.slow;
                joining.slow = slow;
            }
            // L'ordre n'est peut-être pas encore lu : ce problème serait alors un ancien.
            _ if !joining.seen && joining.asked_at.elapsed() < GRACE => {}
            _ if state.refused => {
                let (name, secret) = (joining.name.clone(), joining.secret.take());
                self.show(View::Password(Password {
                    name,
                    secret: secret.unwrap_or_default(),
                    visible: true,
                    refused: true,
                }));
            }
            _ => {
                let problem = state.problem.as_deref();
                let problem = problem.unwrap_or("La connexion n'a pas abouti.");
                if joining.failure.as_deref() != Some(problem) {
                    joining.failure = Some(problem.to_owned());
                    self.changed = true;
                }
            }
        }
    }

    fn order(&mut self, order: &Order) {
        if matches!(order, Order::Search | Order::TurnOn) {
            self.search_at = Instant::now() + SEARCH;
        }
        // Un service absent se voit déjà à son état.
        let _ = order.send();
        // La réponse vient vite : inutile d'attendre la prochaine lecture prévue.
        self.read_at = Instant::now() + REFRESH / 4;
        self.changed = true;
    }

    fn join(&mut self, name: Name, secret: Option<Secret>) {
        self.order(&Order::Connect(name.clone(), secret.clone()));
        self.show(View::Joining(Joining::new(name, secret)));
    }

    fn phase(&self) -> Phase {
        self.state.as_ref().map_or(Phase::Off, |state| state.phase)
    }

    fn networks(&self) -> &[Network] {
        self.state.as_ref().map_or(&[], |state| &state.networks)
    }

    pub fn touch(&mut self, touch: Touch, height: f32) {
        if let Some(dialog) = &mut self.question {
            self.changed = true;
            let answer = dialog.touch(touch);
            if answer == Some(1)
                && let View::Details(name) = &self.view
            {
                let order = Order::Forget(name.clone());
                self.order(&order);
                self.show(View::List);
            } else if answer.is_some() {
                self.question = None;
                self.redraw = true;
            }
            return;
        }
        if let View::Password(password) = &mut self.view {
            self.changed = true;
            let chosen = self.press.handle(touch, &self.buttons);
            let typed = self.keyboard.handle(touch, height - keyboard::HEIGHT);
            match chosen {
                Some(0) => password.visible = !password.visible,
                Some(_) => self.submit(),
                None => self.type_bytes(&typed),
            }
            return;
        }
        if let Some(Hit::Chosen(action)) = self.page.touch(touch) {
            self.act(action);
        }
    }

    fn act(&mut self, action: Action) {
        match action {
            Action::Toggle if self.phase() == Phase::Off => self.order(&Order::TurnOn),
            Action::Toggle => self.order(&Order::TurnOff),
            Action::Join(network) => {
                if network.known || network.security == Security::Open {
                    self.join(network.name, None);
                } else {
                    self.show(View::Password(Password {
                        name: network.name,
                        secret: Secret::default(),
                        visible: false,
                        refused: false,
                    }));
                }
            }
            Action::Details(name) => self.show(View::Details(name)),
            Action::Follow(name) => self.show(View::Joining(Joining::new(name, None))),
            Action::Forget => {
                let erase = Answer::new("Oublier").kind(Kind::Danger);
                self.question = Some(Dialog::new(
                    "Oublier ce réseau ?",
                    "Il faudra retaper son mot de passe.",
                    [Answer::new("Annuler"), erase],
                ));
                self.redraw = true;
            }
            Action::Cancel => {
                self.order(&Order::Cancel);
                self.show(View::List);
            }
            Action::Retry => {
                if let View::Joining(joining) = &mut self.view {
                    let (name, secret) = (joining.name.clone(), joining.secret.take());
                    let network = self.networks().iter().find(|n| n.name == name);
                    match network.filter(|_| secret.is_none()).cloned() {
                        // L'écran a été quitté entre-temps : le mot de passe est oublié.
                        Some(network) => self.act(Action::Join(network)),
                        None => self.join(name, secret),
                    }
                }
            }
        }
    }

    fn submit(&mut self) {
        if let View::Password(password) = &mut self.view
            && is_ready(&password.secret)
        {
            let secret = std::mem::take(&mut password.secret);
            let name = password.name.clone();
            self.join(name, Some(secret));
        }
    }

    fn type_bytes(&mut self, bytes: &[u8]) {
        let View::Password(password) = &mut self.view else {
            return;
        };
        let secret = &mut password.secret.0;
        match bytes {
            [0x7f] => drop(secret.pop()),
            b"\r" => return self.submit(),
            // Un mot de passe WPA2 n'a pas d'accent. Le reste est un raccourci.
            [byte @ b' '..=b'~'] if secret.len() < LONGEST => secret.push(char::from(*byte)),
            _ => return,
        }
        password.refused = false;
        self.changed = true;
    }

    pub fn draw(&mut self, canvas: &mut Canvas, full: bool) {
        let full = std::mem::take(&mut self.redraw) || full;
        if !std::mem::take(&mut self.changed) && !full && !self.page.has_changed() {
            return;
        }
        let height = canvas.height();
        if let View::Password(password) = &self.view {
            let keyboard = height - keyboard::HEIGHT;
            let area = Rect::new(0.0, TOP, WIDTH, keyboard - TOP);
            canvas.fill(area, theme::BACKGROUND);
            self.buttons = draw_password(canvas, password, self.press.current(), keyboard);
            self.keyboard.draw(canvas, keyboard);
            return;
        }
        // La page ne doit pas repasser sur la question.
        if self.question.is_none() || full {
            self.page.set(self.items());
            self.page.draw(canvas, (TOP, height), full);
        }
        if let Some(dialog) = &mut self.question {
            dialog.draw(canvas, full);
        }
    }

    fn items(&self) -> Vec<Item<Action>> {
        match &self.view {
            View::Joining(joining) => self.joining_items(joining),
            View::Details(name) => self.detail_items(name),
            View::List | View::Password(_) => self.list_items(),
        }
    }

    fn list_items(&self) -> Vec<Item<Action>> {
        let soft = |text: &str| Item::Text(text.to_owned(), theme::TEXT_SOFT);
        let Some(state) = &self.state else {
            return vec![soft("Le service Wi-Fi ne répond pas.")];
        };
        let on = state.phase != Phase::Off;
        let word = match state.phase {
            Phase::Off => "Désactivé",
            Phase::Starting => "Allumage, quelques secondes",
            _ => "Activé",
        };
        let switch = Row::new("Wi-Fi", word, Action::Toggle).end(End::Switch(on));
        let mut items = vec![Item::Rows(vec![switch])];
        if let Some(problem) = &state.problem {
            items.push(Item::Text(problem.clone(), theme::GLUE));
        }
        if !on {
            items.push(soft("Active le Wi-Fi pour voir les réseaux à portée."));
            return items;
        }
        let mut group = |title: &str, rows: Vec<Row<Action>>| {
            if !rows.is_empty() {
                items.push(Item::Heading(title.to_owned()));
                items.push(Item::Rows(rows));
            }
        };
        if let Some(name) = &state.current {
            let network = state.networks.iter().find(|n| n.name == *name);
            let word = network.map_or("", |network| strength(network.signal));
            let connected = state.phase == Phase::Connected;
            let (title, detail, action) = if connected {
                let address = state.address.as_deref().unwrap_or("inconnue");
                let detail = format!("Adresse {address}");
                ("Connecté", detail, Action::Details(name.clone()))
            } else {
                let step = steps(network).get(step_index(network, state.step)).copied();
                let detail = step.unwrap_or_default().to_owned();
                ("Connexion en cours", detail, Action::Follow(name.clone()))
            };
            let row = Row {
                lead: Lead::Choice(connected),
                word,
                ..Row::new(name.to_string(), detail, action)
            };
            group(title, vec![row.end(End::Open)]);
        }
        let mut others: Vec<_> = state.networks.iter().collect();
        others.retain(|network| state.current.as_ref() != Some(&network.name));
        others.sort_by_key(|network| std::cmp::Reverse(network.signal));
        let (ready, strange): (Vec<_>, Vec<_>) = others
            .into_iter()
            .partition(|network| network.security.is_supported());
        let row = |network: &Network| Row {
            word: strength(network.signal),
            dim: !network.security.is_supported(),
            action: (network.security.is_supported()).then(|| Action::Join(network.clone())),
            ..Row::new(network.name.to_string(), kind(network), Action::Toggle)
        };
        let title = if state.searching {
            "À portée, recherche en cours"
        } else {
            "À portée"
        };
        let none = ready.is_empty() && strange.is_empty() && state.current.is_none();
        group(title, ready.into_iter().map(row).collect());
        group(
            "Pas encore compatibles",
            strange.into_iter().map(row).collect(),
        );
        if none && state.phase == Phase::On {
            items.push(soft(if state.searching {
                "Recherche des réseaux."
            } else {
                "Aucun réseau à portée."
            }));
        }
        items
    }

    fn joining_items(&self, joining: &Joining) -> Vec<Item<Action>> {
        let network = self.networks().iter().find(|n| n.name == joining.name);
        let current = step_index(network, joining.step);
        let (text, color) = match &joining.failure {
            Some(problem) => (problem.as_str(), theme::GLUE),
            None if joining.slow => (slow_step(joining.step), theme::GLUE),
            None => (
                "Tu peux quitter cet écran, la connexion continue.",
                theme::TEXT_SOFT,
            ),
        };
        let button = |label, kind, action| Button {
            label,
            icon: None,
            kind,
            action,
        };
        let mut buttons = vec![button("Annuler", Kind::Secondary, Action::Cancel)];
        if joining.slow || joining.failure.is_some() {
            buttons.push(button("Réessayer", Kind::Main, Action::Retry));
        }
        vec![
            Item::Title(joining.name.to_string()),
            Item::Steps(steps(network).to_vec(), current),
            Item::Text(text.to_owned(), color),
            Item::Buttons(buttons),
        ]
    }

    fn detail_items(&self, name: &Name) -> Vec<Item<Action>> {
        let current = self.state.as_ref().filter(|state| {
            state.current.as_ref() == Some(name) && state.phase == Phase::Connected
        });
        let network = self.networks().iter().find(|n| n.name == *name);
        let mut lines = vec![match current {
            Some(_) => "Connecté".to_owned(),
            None => "Déconnecté".to_owned(),
        }];
        let address = current.and_then(|state| state.address.as_ref());
        lines.extend(address.map(|address| format!("Adresse {address}")));
        lines.push(network.map_or("Hors de portée".to_owned(), |network| {
            let signal = strength(network.signal).to_lowercase();
            format!("Signal {signal}, protection {}", network.security.label())
        }));
        let mut items = vec![Item::Title(name.to_string())];
        let line = |line| Item::Text(line, theme::TEXT_SOFT);
        items.extend(lines.into_iter().map(line));
        items.push(Item::Buttons(vec![Button {
            label: "Oublier ce réseau",
            icon: None,
            kind: Kind::Danger,
            action: Action::Forget,
        }]));
        items
    }
}

/// Étapes à montrer. Un réseau ouvert n'a pas de mot de passe à vérifier.
fn steps(network: Option<&Network>) -> &'static [&'static str] {
    if is_open(network) {
        &["Réseau trouvé", "Adresse sur le réseau"]
    } else {
        &[
            "Réseau trouvé",
            "Vérification du mot de passe",
            "Adresse sur le réseau",
        ]
    }
}

fn step_index(network: Option<&Network>, step: Step) -> usize {
    match step {
        Step::Answer => 0,
        Step::Password => 1,
        Step::Address if is_open(network) => 1,
        Step::Address => 2,
    }
}

fn is_open(network: Option<&Network>) -> bool {
    network.is_some_and(|network| network.security == Security::Open)
}

fn slow_step(step: Step) -> &'static str {
    match step {
        Step::Answer => "Le réseau tarde à répondre. Rapproche-toi, ou réessaie.",
        Step::Password => "La vérification est plus longue que d'habitude.",
        Step::Address => "Le réseau tarde à donner une adresse.",
    }
}

fn is_ready(secret: &Secret) -> bool {
    secret.0.len() >= SHORTEST
}

/// Dessine le réseau, le champ et le bouton. Renvoie les places de « Montrer » et de
/// « Se connecter ».
fn draw_password(
    canvas: &mut Canvas,
    password: &Password,
    pressed: Option<usize>,
    bottom: f32,
) -> [Rect; 2] {
    let Password {
        name,
        secret,
        visible,
        refused,
    } = password;
    let room = WIDTH - 2.0 * MARGIN;
    let top = TOP + 8.0;
    let name = name.to_string();
    let title = canvas.paragraph(at(MARGIN, top), text::LABEL, theme::TEXT, &name, room);

    let field = Rect::new(MARGIN, top + title + 12.0, room, 56.0);
    let border = if *refused {
        theme::DANGER
    } else {
        theme::OUTLINE
    };
    canvas.rounded(field, theme::RADIUS, border);
    canvas.rounded(field.inset(2.0), theme::RADIUS - 2.0, theme::SURFACE);
    let middle = field.center().y;
    let word = if *visible { "Cacher" } else { "Montrer" };
    let width = canvas.measure(text::LABEL, word);
    let eye = Rect::new(
        field.x + field.w - width - 28.0,
        field.y + 4.0,
        width + 24.0,
        TOUCH,
    );
    let ink = if pressed == Some(0) {
        canvas.rounded(eye, theme::RADIUS - 4.0, theme::TEXT);
        theme::BACKGROUND
    } else {
        theme::TEXT
    };
    canvas.centered(eye, text::LABEL, ink, word);

    let left = field.x + MARGIN;
    let space = eye.x - 12.0 - left;
    let end = if *visible {
        // La fin compte : c'est là qu'on écrit.
        let mut shown = secret.0.as_str();
        while canvas.measure(text::KEY, shown) > space {
            shown = shown.get(1..).unwrap_or_default();
        }
        left + canvas.text(at(left, middle - 12.0), text::KEY, theme::TEXT, shown)
    } else {
        let step = canvas.measure(text::KEY, "0");
        let mut x = left;
        for _ in secret.0.chars() {
            if x + step > left + space {
                break;
            }
            canvas.disc(at(x + step / 2.0, middle), 4.0, theme::TEXT);
            x += step;
        }
        x
    };
    let cursor = Rect::new(end + 3.0, middle - 12.0, 2.0, 24.0);
    canvas.fill(cursor, theme::PATCH);
    canvas.disc(at(cursor.x + 1.0, cursor.y), 5.0, theme::PATCH);

    let under = field.y + field.h + 10.0;
    let hint = match (*refused, secret.0.len()) {
        (true, 0) => "Mot de passe refusé. Tape-le à nouveau.".to_owned(),
        (true, _) => "Mot de passe refusé. Vérifie-le, puis réessaie.".to_owned(),
        (false, 7) => "Encore 1 caractère au moins.".to_owned(),
        (false, count @ 1..SHORTEST) => format!("Encore {} caractères au moins.", SHORTEST - count),
        (false, _) => format!("De {SHORTEST} à {LONGEST} caractères."),
    };
    if *refused {
        let line = canvas.line(text::DETAIL);
        let corner = at(MARGIN, under + line / 2.0 - 10.0);
        icons::draw(canvas, &icons::ALERT, corner, 20.0, theme::DANGER);
        let place = at(MARGIN + 24.0, under);
        canvas.paragraph(place, text::DETAIL, theme::DANGER, &hint, room - 24.0);
    } else {
        let place = at(MARGIN, under);
        canvas.paragraph(place, text::DETAIL, theme::TEXT_SOFT, &hint, room);
    }

    let connect = Rect::new(MARGIN, bottom - MARGIN - TOUCH, room, TOUCH);
    let (kind, held) = if is_ready(secret) {
        (Kind::Main, pressed == Some(1))
    } else {
        (Kind::Disabled, false)
    };
    let label = if *refused {
        "Réessayer"
    } else {
        "Se connecter"
    };
    widgets::button(canvas, connect, kind, None, label, held);
    [eye, connect]
}

fn strength(signal: i32) -> &'static str {
    match signal {
        -60.. => "Fort",
        -75.. => "Moyen",
        _ => "Faible",
    }
}

fn kind(network: &Network) -> &'static str {
    match network.security {
        _ if network.known => "Déjà utilisé",
        Security::Open => "Ouvert, sans protection",
        Security::Wpa2 => "Protégé",
        Security::Old => "Protection trop ancienne",
        Security::Wpa3 => "Protection trop récente",
        Security::Enterprise => "Compte d'entreprise",
    }
}

#[cfg(test)]
pub mod tests {
    use appli::widgets::Phase as Touching;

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
        let busy = matches!(phase, Phase::Connected | Phase::Connecting);
        State {
            phase,
            step: Step::Password,
            current: busy.then(|| Name(b"Chez Ferris".to_vec())),
            address: (phase == Phase::Connected).then(|| "192.168.1.23".to_owned()),
            networks: vec![
                network("Chez Ferris", -42, Security::Wpa2, true),
                network("Le crabe du troisième étage", -58, Security::Wpa2, false),
                network("Atelier", -66, Security::Wpa2, true),
                network("Café du port", -71, Security::Open, false),
                network("Bureau", -79, Security::Enterprise, false),
            ],
            ..State::default()
        }
    }

    pub fn panel(phase: Phase) -> Panel {
        let mut panel = Panel::with_state(Some(example(phase)));
        // Les essais ne lisent pas le vrai service.
        panel.read_at = Instant::now() + Duration::from_secs(3600);
        panel
    }

    impl Panel {
        /// Montre la connexion au deuxième réseau, puis ce que le service en dit.
        pub fn join_second(&mut self, state: State) {
            let name = Name("Le crabe du troisième étage".into());
            self.join(name, Some(Secret("crabe-2027".to_owned())));
            self.receive(Some(state));
            self.read_at = Instant::now() + Duration::from_secs(3600);
        }
    }

    /// État d'une connexion au deuxième réseau, à cette étape.
    pub fn joining(step: Step) -> State {
        State {
            step,
            current: Some(Name("Le crabe du troisième étage".into())),
            ..example(Phase::Connecting)
        }
    }

    pub fn refusal() -> State {
        State {
            problem: Some("Mot de passe refusé.".to_owned()),
            refused: true,
            ..example(Phase::On)
        }
    }

    fn tap(panel: &mut Panel, canvas: &mut Canvas, x: f32, y: f32) {
        for phase in [Touching::Down, Touching::Up] {
            let touch = Touch {
                finger: 0,
                phase,
                at: at(x, y),
            };
            panel.touch(touch, HEIGHT);
            panel.draw(canvas, false);
        }
    }

    fn drawn(phase: Phase) -> Result<(Panel, Canvas), &'static str> {
        let (mut panel, mut canvas) = (panel(phase), Canvas::new(720, 1560)?);
        panel.draw(&mut canvas, true);
        Ok((panel, canvas))
    }

    #[test]
    fn a_new_network_asks_for_its_password() -> Result<(), &'static str> {
        let (mut panel, mut canvas) = drawn(Phase::On)?;
        // Chez Ferris est en premier, déjà utilisé ; le deuxième ne l'est pas.
        tap(&mut panel, &mut canvas, 100.0, 310.0);
        assert!(matches!(panel.view, View::Password(_)), "{:?}", panel.view);
        // Trop court : « Entrée » et le bouton ne font rien.
        for key in [b"m", b"o", b"t", b"x", b"\x7f", b"\r"] {
            panel.type_bytes(key);
        }
        panel.type_bytes(b"\x1b[D");
        tap(&mut panel, &mut canvas, 180.0, 470.0);
        let View::Password(password) = &panel.view else {
            return Err("écran quitté trop tôt");
        };
        assert_eq!(password.secret.0, "mot");
        for _ in 0..5 {
            panel.type_bytes(b"1");
        }
        panel.draw(&mut canvas, false);
        tap(&mut panel, &mut canvas, 180.0, 470.0);
        assert!(matches!(panel.view, View::Joining(_)));
        Ok(())
    }

    #[test]
    fn known_networks_are_joined_at_once_and_strange_ones_never() -> Result<(), &'static str> {
        let (mut panel, mut canvas) = drawn(Phase::On)?;
        tap(&mut panel, &mut canvas, 100.0, 550.0);
        assert!(matches!(panel.view, View::List), "compte d'entreprise");
        tap(&mut panel, &mut canvas, 100.0, 240.0);
        assert!(matches!(panel.view, View::Joining(_)), "{:?}", panel.view);
        assert!(panel.back() && !panel.back());
        Ok(())
    }

    #[test]
    fn forgetting_asks_first() -> Result<(), &'static str> {
        let (mut panel, mut canvas) = drawn(Phase::Connected)?;
        tap(&mut panel, &mut canvas, 100.0, 240.0);
        assert!(matches!(panel.view, View::Details(_)));
        tap(&mut panel, &mut canvas, 180.0, 740.0);
        assert!(panel.question.is_some());
        tap(&mut panel, &mut canvas, 90.0, 740.0);
        assert!(panel.question.is_none() && matches!(panel.view, View::Details(_)));
        tap(&mut panel, &mut canvas, 180.0, 740.0);
        tap(&mut panel, &mut canvas, 270.0, 740.0);
        assert!(matches!(panel.view, View::List));
        Ok(())
    }

    #[test]
    fn a_refused_password_comes_back_to_be_fixed() -> Result<(), &'static str> {
        let (mut panel, _) = drawn(Phase::On)?;
        // Un ancien refus, lu avant que le service ne prenne l'ordre, ne compte pas.
        panel.join_second(refusal());
        assert!(matches!(panel.view, View::Joining(_)));
        panel.receive(Some(joining(Step::Password)));
        panel.receive(Some(refusal()));
        let View::Password(password) = &panel.view else {
            return Err("le mot de passe n'est pas redemandé");
        };
        assert!(password.visible && password.refused);
        assert_eq!(password.secret.0, "crabe-2027");
        panel.type_bytes(b"!");
        panel.submit();
        panel.receive(Some(joining(Step::Address)));
        assert!(matches!(&panel.view, View::Joining(j) if j.step == Step::Address));
        // Connecté : la liste revient, et le mot de passe est oublié.
        panel.receive(Some(State {
            phase: Phase::Connected,
            ..joining(Step::Address)
        }));
        assert!(matches!(panel.view, View::List));
        Ok(())
    }

    #[test]
    fn a_slow_or_failed_step_can_be_retried() -> Result<(), &'static str> {
        let (mut panel, _) = drawn(Phase::On)?;
        panel.join_second(joining(Step::Answer));
        let View::Joining(current) = &mut panel.view else {
            return Err("pas de suivi");
        };
        let before = Instant::now().checked_sub(SLOW);
        current.step_at = before.ok_or("horloge trop jeune")?;
        panel.receive(Some(joining(Step::Answer)));
        assert!(matches!(&panel.view, View::Joining(j) if j.slow));
        panel.receive(Some(example(Phase::On)));
        assert!(matches!(&panel.view, View::Joining(j) if j.failure.is_some()));
        panel.act(Action::Retry);
        assert!(matches!(&panel.view, View::Joining(j)
            if j.failure.is_none() && j.secret.is_some() && !j.slow));
        Ok(())
    }
}
