//! Messages : les SMS, et le carnet de contacts.
//!
//! Le système envoie, reçoit et garde les messages. L'appli les montre, et tient le carnet.

mod book;
mod card;
mod inbox;
mod pad;
mod paint;
mod people;
mod talk;

use std::{
    collections::HashMap,
    process::ExitCode,
    time::{Duration, Instant},
};

use appli::{
    canvas::{Canvas, Rect},
    clock,
    dialog::{Answer, Dialog},
    icons,
    keyboard::{self, Keyboard},
    program::{self, Event, Header, Needs, Program, Sign, System},
    theme::{self, MARGIN},
    widgets::{self, Kind, Phase, TABS, TOUCH, Touch},
};
use book::Book;
use commun::{
    contacts::{LONGEST_NAME, MOST, MOST_NUMBERS, next_color},
    messages::{Order, dialled, national},
    modem::Card,
};
use pad::Pad;
use paint::ROOM;
use people::Edit;
use talk::Talk;

/// Entre deux regards sur ce que garde le téléphone.
const LOOK: Duration = Duration::from_secs(1);
/// Juste après une demande, la réponse ne tarde pas.
const SOON: Duration = Duration::from_millis(150);
/// Le système a ce temps pour écrire un message qu'on lui confie.
const TAKEN: Duration = Duration::from_secs(4);
/// Lettres d'un message, au plus : de quoi remplir tous ses morceaux.
const LONGEST: usize = 918;

fn main() -> ExitCode {
    appli::run(App::new(Book::system()))
}

/// Le champ où l'on écrit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Focus {
    Search,
    To,
    Message,
    Name,
    Number(usize),
}

/// Ce que fait un appui.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Action {
    Tab(usize),
    /// Choisir à qui écrire.
    New,
    /// Ouvrir la conversation avec ce numéro, ou l'ouvrir pour écrire.
    Open(String),
    Write(String),
    Focus(Focus),
    Send,
    Erase(u32),
    Retry(u32),
    Person(usize),
    /// Ajouter quelqu'un.
    Add,
    MoreNumbers,
    Color(u8),
    AskErase,
    Keep,
}

/// Un écran ouvert par-dessus l'accueil de l'appli.
enum Screen {
    Talk(String),
    To,
    Person(usize),
    Edit(Edit),
}

/// Ce que fait chaque réponse à une question.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Deed {
    Nothing,
    /// Montrer ou ajouter la personne de cette conversation.
    Card,
    AskToForget,
    Forget,
    EraseContact,
    /// Copier les contacts de la carte SIM, ou ne plus attendre leur copie.
    Copy,
    StopCopy,
}

/// Un message confié au système, qui ne l'a pas encore écrit.
struct Pending {
    number: String,
    text: String,
    /// Les messages pareils qui existaient déjà.
    before: Vec<(u32, i64)>,
    end: Instant,
}

/// Ce qui est à refaire au prochain dessin.
#[derive(Default)]
struct Due {
    page: bool,
    keys: bool,
    /// La conversation est à montrer par sa fin.
    end: bool,
}

struct App {
    book: Book,
    tab: usize,
    screens: Vec<Screen>,
    talk: Talk,
    pad: Pad<Action>,
    typing: Option<(Focus, Keyboard)>,
    search: String,
    to: String,
    /// Ce qui est commencé, par numéro.
    drafts: HashMap<String, String>,
    pending: Vec<Pending>,
    copy: Option<card::Copy>,
    dialog: Option<(Dialog, Vec<Deed>)>,
    visible: bool,
    /// Prochain regard, et jusqu'à quand regarder souvent.
    look_at: Instant,
    hurry: Instant,
    due: Due,
    /// Haut du clavier.
    bottom: f32,
}

impl App {
    fn new(book: Book) -> Self {
        Self {
            book,
            tab: 0,
            screens: Vec::new(),
            talk: Talk::default(),
            pad: Pad::new(),
            typing: None,
            search: String::new(),
            to: String::new(),
            drafts: HashMap::new(),
            pending: Vec::new(),
            copy: None,
            dialog: None,
            visible: false,
            look_at: Instant::now(),
            hurry: Instant::now(),
            due: Due::default(),
            bottom: 0.0,
        }
    }

    /// Change d'écran : rien de l'ancien ne doit rester sous le doigt.
    fn turn(&mut self) {
        self.pad.reset();
        self.typing = None;
        self.due.page = true;
        self.due.end = matches!(self.screens.last(), Some(Screen::Talk(_)));
        self.talk.forget();
        self.see();
    }

    fn open(&mut self, screen: Screen) {
        self.screens.push(screen);
        self.turn();
    }

    fn talk_to(&mut self, number: &str) {
        let number = national(number);
        // Le choix du numéro et la fiche ne servent plus.
        self.screens.clear();
        self.open(Screen::Talk(number));
    }

    fn number(&self) -> Option<&str> {
        match self.screens.last() {
            Some(Screen::Talk(number)) => Some(number),
            _ => None,
        }
    }

    /// Ce qui est sous les yeux est lu.
    fn see(&mut self) {
        let Some(number) = self.number().map(str::to_owned).filter(|_| self.visible) else {
            return;
        };
        let mut threads = self.book.threads.iter();
        if threads.any(|thread| thread.number == number && thread.unread > 0) {
            self.ask(&Order::Seen(number));
        }
    }

    fn ask(&mut self, order: &Order) -> bool {
        self.hurry = Instant::now() + 3 * LOOK;
        self.look_at = Instant::now() + SOON;
        self.book.ask(order)
    }

    fn refresh(&mut self) {
        let now = Instant::now();
        self.look_at = now + if now < self.hurry { SOON } else { LOOK };
        let count = self.book.messages.len();
        if self.book.refresh() {
            self.due.end |= self.book.messages.len() > count;
            self.talk.forget();
            self.due.page = true;
            self.see();
        }
    }

    fn type_in(&mut self, focus: Focus) {
        let keyboard = match focus {
            // Un nom se cherche sans ses accents, et un numéro veut ses chiffres.
            Focus::To | Focus::Number(_) => Keyboard::password(),
            Focus::Search | Focus::Message | Focus::Name => Keyboard::prose(),
        };
        if self.typing.as_ref().map(|(focus, _)| *focus) != Some(focus) {
            self.due.end |= focus == Focus::Message;
            self.typing = Some((focus, keyboard));
            self.due.keys = true;
        }
        self.due.page = true;
    }

    /// Le texte du champ où l'on écrit, et ce qu'il peut contenir.
    fn text(&mut self, focus: Focus) -> Option<(&mut String, usize)> {
        let number = self.number().map(str::to_owned);
        Some(match (focus, self.screens.last_mut()) {
            (Focus::Search, _) => (&mut self.search, LONGEST_NAME),
            (Focus::To, _) => (&mut self.to, LONGEST_NAME),
            (Focus::Message, _) => (self.drafts.entry(number?).or_default(), LONGEST),
            (Focus::Name, Some(Screen::Edit(edit))) => (&mut edit.name, LONGEST_NAME),
            (Focus::Number(rank), Some(Screen::Edit(edit))) => (edit.numbers.get_mut(rank)?, 20),
            _ => return None,
        })
    }

    fn type_keys(&mut self, keys: &[u8]) {
        for key in str::from_utf8(keys).unwrap_or_default().chars() {
            let Some(focus) = self.typing.as_ref().map(|(focus, _)| *focus) else {
                return;
            };
            self.due.page = true;
            if key == '\r' && focus != Focus::Message {
                self.entered(focus);
                continue;
            }
            let Some((text, most)) = self.text(focus) else {
                return;
            };
            match key {
                '\x7f' => {
                    text.pop();
                }
                '\r' if text.chars().count() < most => text.push('\n'),
                key if key.is_control() => {}
                key if text.chars().count() < most => {
                    // Une phrase et un nom commencent par une majuscule.
                    let first = text.is_empty() && matches!(focus, Focus::Message | Focus::Name);
                    if first {
                        text.extend(key.to_uppercase());
                    } else {
                        text.push(key);
                    }
                }
                _ => {}
            }
            self.due.end |= focus == Focus::Message;
        }
    }

    /// Entrée est touchée.
    fn entered(&mut self, focus: Focus) {
        match focus {
            Focus::To => {
                let mut found = inbox::choices(&self.book, &self.to);
                if found.len() == 1
                    && let Some((_, number)) = found.pop()
                {
                    self.act(Action::Write(number));
                }
            }
            Focus::Name => self.type_in(Focus::Number(0)),
            Focus::Search | Focus::Number(_) | Focus::Message => {
                self.typing = None;
                self.due.keys = true;
            }
        }
    }

    fn act(&mut self, action: Action) {
        self.due.page = true;
        match action {
            Action::Tab(tab) => {
                self.tab = tab;
                self.search.clear();
                self.turn();
            }
            Action::New => {
                self.to.clear();
                self.open(Screen::To);
                self.type_in(Focus::To);
            }
            Action::Open(number) => self.talk_to(&number),
            Action::Write(number) => {
                self.talk_to(&number);
                self.type_in(Focus::Message);
            }
            Action::Focus(focus) => self.type_in(focus),
            Action::Send => self.send(),
            Action::Erase(id) => drop(self.ask(&Order::Erase(id))),
            Action::Retry(id) => drop(self.ask(&Order::Retry(id))),
            Action::Person(index) => self.open(Screen::Person(index)),
            Action::Add => self.add(Vec::new()),
            Action::MoreNumbers => {
                if let Some(Screen::Edit(edit)) = self.screens.last_mut()
                    && edit.numbers.len() < MOST_NUMBERS
                {
                    edit.numbers.push(String::new());
                    let rank = edit.numbers.len() - 1;
                    self.type_in(Focus::Number(rank));
                }
            }
            Action::Color(color) => {
                if let Some(Screen::Edit(edit)) = self.screens.last_mut() {
                    edit.color = color;
                }
            }
            Action::Keep => self.keep(),
            Action::AskErase => {
                let Some(Screen::Edit(edit)) = self.screens.last() else {
                    return;
                };
                let question = format!("Effacer {} ?", edit.name.trim());
                let answers = [
                    Answer::new("Annuler"),
                    Answer::new("Effacer").kind(Kind::Danger).icon(icons::TRASH),
                ];
                let detail = "Ses numéros seront perdus. Tes messages restent.";
                let dialog = Dialog::new(&question, detail, answers);
                self.dialog = Some((dialog, vec![Deed::Nothing, Deed::EraseContact]));
            }
        }
    }

    fn send(&mut self) {
        let Some(number) = self.number().map(str::to_owned) else {
            return;
        };
        let draft = self.drafts.get(&number).cloned().unwrap_or_default();
        if !talk::can_leave(&draft) {
            return;
        }
        let text = draft.trim().to_owned();
        let before = self.book.outgoing(&number, &text);
        if self.ask(&Order::Send(number.clone(), text.clone())) {
            self.drafts.remove(&number);
            self.pending.push(Pending {
                number,
                text,
                before,
                end: Instant::now() + TAKEN,
            });
            self.due.end = true;
        } else {
            self.not_taken();
        }
    }

    fn not_taken(&mut self) {
        let detail = "Le système n'a pas pu le garder. Il reste là où tu l'as écrit.";
        let dialog = Dialog::new(
            "Le message n'est pas parti",
            detail,
            [Answer::new("Compris")],
        );
        self.dialog = Some((dialog, vec![Deed::Nothing]));
        self.due.page = true;
    }

    /// Un message n'est confié qu'une fois écrit par le système : sinon, il revient dans son champ.
    fn check_pending(&mut self) {
        let now = Instant::now();
        let book = &self.book;
        self.pending.retain(|sent| {
            let all = book.outgoing(&sent.number, &sent.text);
            all.iter().all(|message| sent.before.contains(message))
        });
        let (late, waiting) = std::mem::take(&mut self.pending)
            .into_iter()
            .partition(|sent| sent.end <= now);
        self.pending = waiting;
        let late: Vec<Pending> = late;
        for sent in late {
            let draft = self.drafts.entry(sent.number).or_default();
            if !draft.is_empty() {
                draft.insert(0, '\n');
            }
            draft.insert_str(0, &sent.text);
            self.not_taken();
        }
    }

    fn say(&mut self, dialog: Dialog) {
        self.dialog = Some((dialog, vec![Deed::Nothing]));
        self.due.page = true;
    }

    /// Demande au système les contacts de la carte SIM.
    fn copy(&mut self) {
        self.due.page = true;
        let id = u32::try_from(clock::seconds()).unwrap_or(0);
        if self.book.state.card != Card::Ready {
            let detail = "Allume le réseau mobile dans les Réglages, et tape le code de la carte si elle en a un.";
            self.say(card::told("La carte SIM n'est pas prête", detail));
        } else if self.ask(&Order::Copy(id)) {
            self.copy = Some(card::Copy::new(id));
            let wait = [Answer::new("Ne plus attendre")];
            let dialog = Dialog::new("Lecture de la carte SIM…", "", wait);
            self.dialog = Some((dialog, vec![Deed::StopCopy]));
        } else {
            self.card_failed();
        }
    }

    fn card_failed(&mut self) {
        let detail = "Ton carnet n'a pas changé. Réessaie dans un instant.";
        self.say(card::told("La carte SIM n'a pas répondu", detail));
    }

    /// Regarde si les contacts de la carte sont arrivés.
    fn check_copy(&mut self) {
        let Some(copy) = &self.copy else {
            return;
        };
        let progress = copy.check(&self.book.copy_path);
        if progress == card::Progress::Waiting {
            return;
        }
        self.copy = None;
        let card::Progress::Done(people) = progress else {
            self.card_failed();
            return;
        };
        let found = people.len();
        let (contacts, added) = card::merged(&self.book.contacts, people);
        if added == 0 || self.keep_book(contacts) {
            self.say(card::result(found, added));
        }
    }

    fn add(&mut self, mut numbers: Vec<String>) {
        if self.book.contacts.len() >= MOST {
            return;
        }
        if numbers.is_empty() {
            numbers.push(String::new());
        }
        self.open(Screen::Edit(Edit {
            index: None,
            name: String::new(),
            numbers,
            color: next_color(&self.book.contacts),
        }));
        self.type_in(Focus::Name);
    }

    fn edit(&mut self, index: usize) {
        let Some(contact) = self.book.contacts.get(index).cloned() else {
            return;
        };
        let mut numbers = contact.numbers;
        if numbers.is_empty() {
            numbers.push(String::new());
        }
        self.open(Screen::Edit(Edit {
            index: Some(index),
            name: contact.name,
            numbers,
            color: contact.color,
        }));
    }

    /// Garde la personne qu'on écrit, ou l'efface si `contact` est vide.
    fn replace(
        &mut self,
        index: Option<usize>,
        contact: Option<commun::contacts::Contact>,
    ) -> bool {
        let mut contacts = self.book.contacts.clone();
        if let Some(index) = index.filter(|index| *index < contacts.len()) {
            contacts.remove(index);
        }
        contacts.extend(contact);
        self.keep_book(contacts)
    }

    fn keep_book(&mut self, contacts: Vec<commun::contacts::Contact>) -> bool {
        if let Err(e) = self.book.keep_contacts(contacts) {
            eprintln!("carnet : {e}");
            let detail = "La mémoire du téléphone est peut-être pleine.";
            let dialog = Dialog::new(
                "Le carnet n'a pas pu être gardé",
                detail,
                [Answer::new("Compris")],
            );
            self.dialog = Some((dialog, vec![Deed::Nothing]));
            return false;
        }
        true
    }

    fn keep(&mut self) {
        let Some(Screen::Edit(edit)) = self.screens.last() else {
            return;
        };
        if let Some(problem) = edit.problem() {
            let dialog = Dialog::new(problem, "", [Answer::new("Compris")]);
            self.dialog = Some((dialog, vec![Deed::Nothing]));
            return;
        }
        let (index, contact) = (edit.index, edit.contact());
        if !self.replace(index, Some(contact.clone())) {
            return;
        }
        self.screens.pop();
        // La fiche d'avant a pu changer de place.
        let place = self
            .book
            .contacts
            .iter()
            .position(|known| *known == contact);
        if let (Some(Screen::Person(shown)), Some(place)) = (self.screens.last_mut(), place) {
            *shown = place;
        }
        self.turn();
    }

    /// L'action « Options » d'une conversation.
    fn ask_what(&mut self) {
        let Some(number) = self.number() else {
            return;
        };
        let name = self.book.name(number);
        let mut answers = Vec::new();
        let mut deeds = Vec::new();
        if self.book.contact(number).is_some() {
            answers.push(Answer::new("Voir la fiche").icon(icons::PERSON));
            deeds.push(Deed::Card);
        } else if dialled(number).is_some() {
            answers.push(Answer::new("Ajouter aux contacts").icon(icons::ADD));
            deeds.push(Deed::Card);
        }
        let erase = Answer::new("Effacer la conversation").icon(icons::TRASH);
        answers.extend([erase.kind(Kind::Danger), Answer::new("Annuler")]);
        deeds.extend([Deed::AskToForget, Deed::Nothing]);
        self.dialog = Some((Dialog::new(&name, "", answers), deeds));
        self.due.page = true;
    }

    fn carry_out(&mut self, deed: Deed) {
        let number = self.number().map(str::to_owned);
        match (deed, number) {
            (Deed::Card, Some(number)) => {
                let contact = self.book.contact(&number).cloned();
                let mut contacts = self.book.contacts.iter();
                match contacts.position(|known| Some(known) == contact.as_ref()) {
                    Some(index) => self.open(Screen::Person(index)),
                    None => self.add(vec![number]),
                }
            }
            (Deed::AskToForget, Some(number)) => {
                let question = "Effacer la conversation ?";
                let detail = format!(
                    "Tous les messages avec {} seront perdus.",
                    self.book.name(&number)
                );
                let answers = [
                    Answer::new("Annuler"),
                    Answer::new("Effacer").kind(Kind::Danger).icon(icons::TRASH),
                ];
                let dialog = Dialog::new(question, &detail, answers);
                self.dialog = Some((dialog, vec![Deed::Nothing, Deed::Forget]));
            }
            (Deed::Forget, Some(number)) => {
                if self.ask(&Order::Forget(number.clone())) {
                    self.drafts.remove(&number);
                    self.screens.clear();
                    self.turn();
                }
            }
            (Deed::EraseContact, _) => {
                if let Some(Screen::Edit(edit)) = self.screens.last() {
                    let index = edit.index;
                    if self.replace(index, None) {
                        self.screens.pop();
                        if matches!(self.screens.last(), Some(Screen::Person(_))) {
                            self.screens.pop();
                        }
                        self.turn();
                    }
                }
            }
            (Deed::Copy, _) => self.copy(),
            (Deed::StopCopy, _) => self.copy = None,
            _ => {}
        }
    }

    fn back(&mut self) {
        self.due.page = true;
        self.due.keys = true;
        if self.dialog.take().is_some() {
            self.copy = None;
            return;
        }
        let typed = self.typing.take().map(|(focus, _)| focus);
        match typed {
            // Le clavier se ferme d'abord, sauf là où il est tout l'écran.
            Some(Focus::Message | Focus::Name | Focus::Number(_)) => {}
            Some(Focus::Search) => self.search.clear(),
            Some(Focus::To) | None => {
                self.screens.pop();
                self.turn();
            }
        }
    }

    fn draw_home(&mut self, canvas: &mut Canvas, bottom: f32, now: i64) {
        let typing = self.typing.is_some();
        let tabs = canvas.height() - TABS;
        let button = tabs - 12.0 - TOUCH;
        let end = if typing { bottom } else { button - 12.0 };
        if self.tab == 0 {
            inbox::list(canvas, &mut self.pad, &self.book, end, now);
        } else if self.book.contacts.is_empty() {
            canvas.fill(Rect::new(0.0, 0.0, 360.0, end), theme::BACKGROUND);
            let detail = "Ajoute les gens à qui tu écris : leur nom s'affichera à la place de leur numéro. Tu peux aussi copier ceux de ta carte SIM, en haut.";
            paint::empty(canvas, &icons::PERSON, "Personne pour l'instant", detail);
        } else {
            let search = (self.search.as_str(), typing);
            people::list(canvas, &mut self.pad, &self.book.contacts, search, end);
        }
        if typing {
            return;
        }
        canvas.fill(Rect::new(0.0, end, 360.0, tabs - end), theme::BACKGROUND);
        let place = Rect::new(MARGIN, button, ROOM, TOUCH);
        let (action, kind, label) = if self.tab == 0 {
            (Action::New, Kind::Main, "Nouveau message")
        } else {
            (Action::Add, Kind::Secondary, "Ajouter quelqu'un")
        };
        let pressed = self.pad.fix(place, action);
        widgets::button(canvas, place, kind, Some(icons::ADD), label, pressed);
        let places = widgets::tab_places(2, canvas.height());
        for (tab, place) in places.iter().enumerate() {
            self.pad.fix(*place, Action::Tab(tab));
        }
        widgets::tabs(canvas, &places, &["Messages", "Contacts"], self.tab);
    }

    fn draw_screen(&mut self, canvas: &mut Canvas, bottom: f32, now: i64) {
        self.pad.clear();
        let focus = self.typing.as_ref().map(|(focus, _)| *focus);
        match self.screens.last() {
            None => self.draw_home(canvas, bottom, now),
            Some(Screen::Talk(number)) => {
                let draft = self.drafts.get(number).map_or("", String::as_str);
                let wanted = (number.as_str(), draft);
                let active = focus.is_some();
                let top = talk::composer(canvas, &mut self.pad, wanted, bottom, active);
                if std::mem::take(&mut self.due.end) {
                    self.pad.jump_to_end();
                }
                self.talk
                    .draw(canvas, &mut self.pad, &self.book, number, (top, now));
            }
            Some(Screen::To) => {
                let wanted = (self.to.as_str(), focus.is_some());
                inbox::choose(canvas, &mut self.pad, &self.book, wanted, bottom);
            }
            Some(Screen::Person(index)) => {
                if let Some(contact) = self.book.contacts.get(*index) {
                    people::person(canvas, &mut self.pad, contact);
                }
            }
            Some(Screen::Edit(edit)) => edit.draw(canvas, &mut self.pad, focus, bottom),
        }
    }
}

impl Program for App {
    fn header(&self) -> Header {
        let word = |label: &str| {
            Some(program::Action {
                sign: Sign::Word,
                label: label.to_owned(),
            })
        };
        let (title, action) = match self.screens.last() {
            None => {
                let mut header = Header::new("Messages");
                header.back = self.typing.is_some();
                header.action = word("Carte SIM").filter(|_| self.tab == 1 && !header.back);
                return header;
            }
            Some(Screen::Talk(number)) => {
                let name: String = self.book.name(number).chars().take(30).collect();
                (name, word("Options"))
            }
            Some(Screen::To) => ("Nouveau".to_owned(), None),
            Some(Screen::Person(_)) => ("Contact".to_owned(), word("Modifier")),
            Some(Screen::Edit(edit)) => {
                let title = if edit.index.is_some() {
                    "Modifier"
                } else {
                    "Nouveau"
                };
                let ready = self.typing.is_some() && edit.problem().is_none();
                (title.to_owned(), word("Garder").filter(|_| ready))
            }
        };
        Header {
            title,
            action,
            back: true,
        }
    }

    fn touch(&mut self, touch: Touch, _system: &mut System) {
        if let Some((dialog, deeds)) = &mut self.dialog {
            self.due.page = true;
            let deed = dialog
                .touch(touch)
                .and_then(|answer| deeds.get(answer).copied());
            if let Some(deed) = deed {
                self.dialog = None;
                self.due.keys = true;
                self.carry_out(deed);
            }
            return;
        }
        if let Some((_, keyboard)) = &mut self.typing {
            // `handle` reconnaît ses doigts : ceux de la page n'y font rien.
            let keys = keyboard.handle(touch, self.bottom);
            if touch.at.y >= self.bottom || !keys.is_empty() {
                self.due.keys |= touch.phase != Phase::Move;
                self.type_keys(&keys);
                return;
            }
            self.due.keys |= touch.phase == Phase::Up;
        }
        let (action, changed) = self.pad.touch(touch);
        self.due.page |= changed;
        if let Some(action) = action {
            self.act(action);
        }
    }

    fn event(&mut self, event: Event, system: &mut System) {
        match event {
            Event::Show => {
                self.visible = true;
                self.refresh();
                self.see();
                system.kept("Tes messages et tes contacts sont gardés.");
            }
            Event::Hide | Event::Close => {
                self.visible = false;
                self.pad.release();
                if let Some((_, keyboard)) = &mut self.typing {
                    keyboard.release();
                }
                self.due.keys = true;
                self.due.page = true;
            }
            Event::Back => self.back(),
            Event::Action => match self.screens.last() {
                Some(Screen::Talk(_)) => self.ask_what(),
                Some(Screen::Person(index)) => self.edit(*index),
                Some(Screen::Edit(_)) => self.keep(),
                None if self.tab == 1 => {
                    self.dialog = Some((card::question(), vec![Deed::Nothing, Deed::Copy]));
                    self.due.page = true;
                }
                _ => {}
            },
            _ => {}
        }
    }

    fn needs(&self) -> Needs {
        Needs {
            keyboard: self.typing.is_some(),
            ..Needs::default()
        }
    }

    fn deadline(&self) -> Option<Instant> {
        let keys = self
            .typing
            .as_ref()
            .and_then(|(_, keyboard)| keyboard.deadline());
        let waiting = self.visible || !self.pending.is_empty();
        let look = waiting.then_some(self.look_at);
        [keys, look].into_iter().flatten().min()
    }

    fn tick(&mut self, _system: &mut System) {
        if let Some((_, keyboard)) = &mut self.typing {
            let keys = keyboard.tick();
            self.type_keys(&keys);
        }
        if (self.visible || !self.pending.is_empty()) && self.look_at <= Instant::now() {
            self.refresh();
            self.check_pending();
            self.check_copy();
        }
    }

    fn draw(&mut self, canvas: &mut Canvas, full: bool) {
        if full {
            self.talk.forget();
        }
        let redraw = std::mem::take(&mut self.due.page) || full;
        let keys = std::mem::take(&mut self.due.keys) || full;
        if !redraw && !keys {
            return;
        }
        self.bottom = canvas.height() - keyboard::HEIGHT;
        let bottom = if self.typing.is_some() {
            self.bottom
        } else {
            canvas.height()
        };
        if redraw {
            self.draw_screen(canvas, bottom, clock::seconds());
        }
        // Une question a pu couvrir le clavier.
        if let Some((_, keyboard)) = &self.typing
            && (keys || self.dialog.is_some())
        {
            keyboard.draw(canvas, bottom);
        }
        if let Some((dialog, _)) = &mut self.dialog {
            dialog.draw(canvas, true);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::{cell::RefCell, env, fs, io, path::PathBuf, process, rc::Rc};

    use appli::{
        canvas::{Point, at},
        theme::{Look, Size},
    };
    use commun::{
        contacts,
        messages::{Message, Status, to_text},
    };

    use super::*;

    const CAMILLE: &str = "0639980110";
    const BOOK: &str = "# 1 Agathe\n0639980104\n# 3 Basile\n0639980105\n# 0 Camille\n0639980110\n0199000112\n# 2 Dominique\n0639980120\n# 0 Éléonore\n0639980121\n# 1 Farid\n0639980122\n";
    const ON: &str = "etape\treveillee\ncarte\tprete\nreseau\t3 4G Rustine\n";

    struct Bench {
        folder: PathBuf,
        app: App,
        canvas: Canvas,
        orders: Rc<RefCell<Vec<Order>>>,
    }

    fn message(id: u32, status: Status, ago: i64, number: &str, text: &str) -> Message {
        Message {
            id,
            status,
            at: clock::seconds() - ago,
            number: number.to_owned(),
            text: text.to_owned(),
        }
    }

    fn sample() -> Vec<Message> {
        use Status::{New, Read, Sent, Waiting};
        vec![
            message(
                1,
                Read,
                400_000,
                "36001",
                "Ton code est 482913. Ne le donne à personne.",
            ),
            message(
                2,
                Sent,
                200_000,
                "0639980105",
                "Je te rends ta perceuse demain.",
            ),
            message(
                3,
                Read,
                90_000,
                "+33639980110",
                "On se retrouve où demain ?",
            ),
            message(
                4,
                Sent,
                89_000,
                CAMILLE,
                "Devant la gare, à 9 h. Je prends les billets.",
            ),
            message(
                5,
                Read,
                88_000,
                CAMILLE,
                "Parfait ! J'apporte le café ☕ et de quoi manger pour tout le monde 🥐👍🏽",
            ),
            message(
                6,
                New,
                300,
                "+33639980127",
                "Bonjour, votre colis est arrivé.",
            ),
            message(7, Waiting, 60, CAMILLE, "J'arrive dans dix minutes."),
        ]
    }

    impl Bench {
        fn new(name: &str, messages: &[Message], people: &str, state: &str) -> io::Result<Self> {
            let folder = env::temp_dir().join(format!("rustine-sms-{name}-{}", process::id()));
            fs::create_dir_all(&folder)?;
            let paths = ["messages.txt", "contacts.txt", "etat"].map(|name| folder.join(name));
            for (path, text) in paths
                .iter()
                .zip([to_text(messages).as_str(), people, state])
            {
                fs::write(path, text)?;
            }
            let orders = Rc::new(RefCell::new(Vec::new()));
            let kept = Rc::clone(&orders);
            let send = Box::new(move |order: &Order| {
                kept.borrow_mut().push(order.clone());
                Ok(())
            });
            let mut bench = Self {
                app: App::new(Book::new(paths, send)),
                folder,
                canvas: Canvas::new(720, 1384).map_err(io::Error::other)?,
                orders,
            };
            bench.event(Event::Show);
            bench.app.draw(&mut bench.canvas, true);
            Ok(bench)
        }

        fn tap(&mut self, place: Point) {
            for phase in [Phase::Down, Phase::Up] {
                let touch = Touch {
                    finger: 0,
                    phase,
                    at: place,
                };
                self.app.touch(touch, &mut System::default());
                self.app.draw(&mut self.canvas, false);
            }
        }

        fn event(&mut self, event: Event) {
            self.app.event(event, &mut System::default());
            self.app.draw(&mut self.canvas, false);
        }

        fn write(&mut self, text: &str) {
            self.app.type_keys(text.as_bytes());
            self.app.draw(&mut self.canvas, false);
        }

        fn act(&mut self, action: Action) {
            self.app.act(action);
            self.app.draw(&mut self.canvas, false);
        }

        /// Touche ce qui porte cette action : elle doit être à l'écran.
        fn press(&mut self, action: &Action) {
            let place = self.app.pad.place(action);
            self.tap(place.map_or(at(-1.0, -1.0), Rect::center));
        }

        fn looks(&self, name: &str) -> io::Result<()> {
            match env::var_os("RUSTINE_CAPTURES") {
                Some(folder) => self
                    .canvas
                    .save(&PathBuf::from(folder).join(format!("messages-{name}.ppm"))),
                None => Ok(()),
            }
        }
    }

    #[test]
    fn reads_and_answers() -> io::Result<()> {
        let mut bench = Bench::new("lire", &sample(), BOOK, ON)?;
        bench.looks("liste")?;
        bench.press(&Action::Open("0639980127".to_owned()));
        assert_eq!(bench.app.header().title, "06 39 98 01 27");
        // Ce qui est montré est lu.
        let seen = Order::Seen("0639980127".to_owned());
        assert_eq!(bench.orders.take(), [seen]);
        bench.looks("inconnu")?;
        bench.event(Event::Action);
        bench.looks("options")?;
        bench.event(Event::Back);
        bench.event(Event::Back);
        bench.press(&Action::Open(CAMILLE.to_owned()));
        assert_eq!(bench.app.header().title, "Camille");
        bench.looks("camille")?;
        bench.press(&Action::Erase(7));
        assert_eq!(bench.orders.take(), [Order::Erase(7)]);
        bench.press(&Action::Focus(Focus::Message));
        bench.looks("ecrire-vide")?;
        bench.press(&Action::Send); // rien à envoyer
        assert_eq!(bench.orders.take(), []);
        bench.write("je suis là, à côté de l'horloge !");
        bench.looks("ecrire")?;
        bench.press(&Action::Send);
        let text = "Je suis là, à côté de l'horloge !".to_owned();
        assert_eq!(bench.orders.take(), [Order::Send(CAMILLE.to_owned(), text)]);
        assert!(bench.app.drafts.is_empty());
        bench.event(Event::Back); // ferme le clavier
        assert_eq!(bench.app.header().title, "Camille");
        bench.event(Event::Action);
        bench.app.carry_out(Deed::AskToForget);
        bench.app.draw(&mut bench.canvas, false);
        bench.looks("oublier")?;
        bench.app.dialog = None;
        bench.app.carry_out(Deed::Forget);
        assert_eq!(bench.orders.take(), [Order::Forget(CAMILLE.to_owned())]);
        assert!(bench.app.screens.is_empty());
        fs::remove_dir_all(&bench.folder)
    }

    #[test]
    fn a_message_nobody_wrote_comes_back() -> io::Result<()> {
        let mut messages = sample();
        let mut bench = Bench::new("perdu", &messages, BOOK, ON)?;
        bench.act(Action::Write(CAMILLE.to_owned()));
        bench.write("Je pars");
        bench.press(&Action::Send);
        // Le système l'écrit : tout va bien.
        messages.push(message(8, Status::Waiting, 0, CAMILLE, "Je pars"));
        fs::write(bench.folder.join("messages.txt"), to_text(&messages))?;
        bench.app.refresh();
        bench.app.check_pending();
        assert!(bench.app.pending.is_empty());
        // Le même encore une fois, mais la mémoire est pleine.
        bench.write("Je pars");
        bench.press(&Action::Send);
        bench.app.check_pending();
        assert!(bench.app.dialog.is_none());
        for sent in &mut bench.app.pending {
            sent.end = Instant::now();
        }
        bench.app.check_pending();
        bench.app.draw(&mut bench.canvas, false);
        bench.looks("pas-garde")?;
        assert!(bench.app.dialog.is_some());
        assert_eq!(
            bench.app.drafts.get(CAMILLE).map(String::as_str),
            Some("Je pars")
        );
        fs::remove_dir_all(&bench.folder)
    }

    #[test]
    fn a_long_talk_opens_at_its_end_and_follows() -> io::Result<()> {
        let mut messages = Vec::new();
        for id in 1..60 {
            let status = if id % 3 == 0 {
                Status::Sent
            } else {
                Status::Read
            };
            let ago = i64::from(60 - id) * 5000;
            messages.push(message(
                id,
                status,
                ago,
                CAMILLE,
                "Un message qui tient sur deux lignes au moins.",
            ));
        }
        let mut bench = Bench::new("longue", &messages, BOOK, ON)?;
        bench.press(&Action::Open(CAMILLE.to_owned()));
        bench.looks("longue")?;
        let end = bench.app.pad.offset();
        assert!(end > 1000.0);
        bench.act(Action::Focus(Focus::Message));
        assert!(bench.app.pad.offset() > end);
        // Un message arrive : il se montre, et il est lu.
        messages.push(message(60, Status::New, 0, CAMILLE, "Et le dernier."));
        fs::write(bench.folder.join("messages.txt"), to_text(&messages))?;
        bench.app.refresh();
        bench.app.draw(&mut bench.canvas, false);
        bench.looks("longue-ecrire")?;
        assert_eq!(bench.orders.take(), [Order::Seen(CAMILLE.to_owned())]);
        fs::remove_dir_all(&bench.folder)
    }

    #[test]
    fn nobody_answers_a_robot() -> io::Result<()> {
        let parcel = [message(
            1,
            Status::Read,
            60,
            "COLIS",
            "Ton colis est là 📦👍🏽 ! Œuf, ça coûte 3 € « net » ❤️… 👨‍👩‍👧 🇫🇷 😂😂 1️⃣",
        )];
        let mut bench = Bench::new("robot", &parcel, "", ON)?;
        bench.act(Action::Open("COLIS".to_owned()));
        bench.looks("robot")?;
        assert!(bench.app.pad.place(&Action::Send).is_none());
        fs::remove_dir_all(&bench.folder)
    }

    #[test]
    fn chooses_someone_or_a_number() -> io::Result<()> {
        let mut bench = Bench::new("choisir", &[], BOOK, "")?;
        bench.looks("vide")?;
        bench.press(&Action::New);
        assert!(bench.app.needs().keyboard);
        bench.looks("nouveau")?;
        bench.write("el");
        bench.looks("chercher")?;
        bench.write("\r"); // une seule personne : Éléonore
        assert_eq!(bench.app.header().title, "Éléonore");
        assert!(bench.app.needs().keyboard);
        bench.event(Event::Back);
        bench.event(Event::Back);
        bench.act(Action::New);
        bench.write("0639980199");
        bench.looks("numero")?;
        bench.press(&Action::Write("0639980199".to_owned()));
        assert_eq!(bench.app.header().title, "06 39 98 01 99");
        fs::remove_dir_all(&bench.folder)
    }

    #[test]
    fn keeps_the_book() -> io::Result<()> {
        let mut bench = Bench::new("carnet", &[], "", ON)?;
        bench.press(&Action::Tab(1));
        bench.looks("personne")?;
        bench.press(&Action::Add);
        bench.looks("ajouter")?;
        bench.write("zoé\r0639980130");
        bench.looks("ajouter-numero")?;
        bench.event(Event::Back);
        bench.looks("ajouter-fin")?;
        bench.press(&Action::Keep);
        let file = bench.folder.join("contacts.txt");
        assert_eq!(fs::read_to_string(&file)?, "# 0 Zoé\n0639980130\n");
        bench.press(&Action::Person(0));
        bench.looks("fiche")?;
        bench.event(Event::Action);
        bench.looks("modifier")?;
        bench.press(&Action::Color(2));
        bench.press(&Action::MoreNumbers);
        bench.write("12"); // pas un numéro
        bench.event(Event::Back);
        bench.press(&Action::Keep);
        bench.looks("faux")?;
        assert!(bench.app.dialog.is_some());
        bench.event(Event::Back);
        bench.press(&Action::AskErase);
        bench.looks("effacer")?;
        bench.app.dialog = None;
        bench.app.carry_out(Deed::EraseContact);
        assert_eq!(fs::read_to_string(&file)?, "");
        assert!(bench.app.screens.is_empty());
        fs::remove_dir_all(&bench.folder)
    }

    #[test]
    fn copies_the_card() -> io::Result<()> {
        let mut bench = Bench::new("carte", &[], "# 1 Zoé\n0639980130\n", ON)?;
        bench.press(&Action::Tab(1));
        bench.event(Event::Action);
        bench.looks("carte")?;
        bench.app.dialog = None;
        bench.app.carry_out(Deed::Copy);
        bench.app.draw(&mut bench.canvas, false);
        bench.looks("carte-lecture")?;
        let orders = bench.orders.take();
        let Some(Order::Copy(id)) = orders.first() else {
            panic!("la copie est demandée");
        };
        bench.app.check_copy();
        assert!(bench.app.copy.is_some());
        let card = commun::messages::copy_text(*id, Some("# 0 Lou\n0639980131\n"));
        fs::write(bench.folder.join("carte"), card)?;
        bench.app.check_copy();
        bench.app.draw(&mut bench.canvas, false);
        bench.looks("carte-copiee")?;
        assert!(bench.app.copy.is_none());
        assert_eq!(bench.app.book.contacts.len(), 2);
        bench.app.dialog = None;
        bench.app.book.state = commun::modem::State::default();
        bench.app.carry_out(Deed::Copy);
        assert_eq!(bench.orders.take(), []);
        assert!(bench.app.dialog.is_some());
        fs::remove_dir_all(&bench.folder)
    }

    #[test]
    fn looks_good_with_many_people_and_big_letters() -> io::Result<()> {
        let mut bench = Bench::new("carnet-plein", &sample(), BOOK, "")?;
        bench.press(&Action::Tab(1));
        bench.looks("contacts")?;
        assert_eq!(contacts::parse(BOOK).len(), 6);
        bench.press(&Action::Focus(Focus::Search));
        bench.write("fa");
        bench.looks("contacts-chercher")?;
        bench.event(Event::Back);
        bench.canvas.set_look(Look {
            day: true,
            size: Size::Largest,
        });
        bench.app.draw(&mut bench.canvas, true);
        bench.looks("contacts-grand")?;
        bench.act(Action::Tab(0));
        bench.looks("liste-grand")?;
        bench.act(Action::Open(CAMILLE.to_owned()));
        bench.looks("camille-grand")?;
        bench.act(Action::Person(2));
        bench.looks("fiche-grand")?;
        bench.event(Event::Action);
        bench.looks("modifier-grand")?;
        fs::remove_dir_all(&bench.folder)
    }
}
