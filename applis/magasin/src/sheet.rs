//! La fiche d'une appli : son affiche, ce qu'il faut savoir, et ce qu'on peut en faire.

use appli::{
    canvas::{Canvas, Point, Rect, WIDTH, at},
    icons::{self, Icon},
    scroll::Scroll,
    text,
    theme::{self, MARGIN},
    widgets::{self, Kind, Phase, Press, TOUCH, Touch},
};

use crate::{
    catalogue::Paper,
    poster::{GAP, Label, Poster, ROOM, TOP, draw_problem},
};

/// Hauteur d'un fait, au moins.
const FACT: f32 = 48.0;

/// Ce que font les boutons.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Act {
    Install,
    Open,
    Remove,
    /// Installer ce qui a été trouvé à une adresse, ou y renoncer.
    Accept,
    Refuse,
    /// Chercher une version plus récente à l'adresse de l'appli.
    Search,
}

/// Un bouton du bas.
pub struct Button {
    pub act: Act,
    pub label: &'static str,
    pub icon: Option<Icon>,
    pub kind: Kind,
}

/// Ce que montre une fiche.
pub struct View<'a> {
    pub paper: Paper,
    pub icon: &'a Icon,
    /// Hauteur de l'affiche, et haut de son icône.
    pub poster: (f32, f32),
    pub label: Option<Label<'a>>,
    /// Vrai pour une appli que personne n'a vérifiée.
    pub warning: bool,
    pub problem: Option<&'a str>,
    pub heading: Option<&'a str>,
    pub words: Option<&'a str>,
    /// Une précision, plus discrète.
    pub note: Option<&'a str>,
    pub facts: Vec<(&'static str, String)>,
    /// Un bouton de plus, dans la page.
    pub more: Option<(Act, &'static str)>,
    /// Un ou deux boutons, toujours visibles.
    pub buttons: Vec<Button>,
}

#[derive(Default)]
pub struct Sheet {
    scroll: Scroll,
    window: Rect,
    height: f32,
    press: Press,
    places: Vec<Rect>,
    acts: Vec<Act>,
    /// Le bouton de la page, à sa place dans la page.
    more: Option<(Rect, Act)>,
    shown: Option<(f32, Option<usize>, Option<Point>)>,
}

impl Sheet {
    pub fn release(&mut self) {
        self.scroll.release();
        self.press = Press::default();
    }

    pub fn touch(&mut self, touch: Touch) -> Option<Act> {
        if touch.phase != Phase::Down || self.window.contains(touch.at) {
            let point = self.scroll.touch(touch, self.window, self.height);
            if let (Some(point), Some((place, act))) = (point, self.more)
                && place.contains(point)
            {
                return Some(act);
            }
        }
        let chosen = self.press.handle(touch, &self.places)?;
        self.acts.get(chosen).copied()
    }

    /// Vrai s'il faut redessiner la fiche.
    pub fn is_outdated(&self) -> bool {
        self.shown != Some(self.state())
    }

    fn state(&self) -> (f32, Option<usize>, Option<Point>) {
        (
            self.scroll.offset(),
            self.press.current(),
            self.scroll.held(),
        )
    }

    pub fn draw(&mut self, canvas: &mut Canvas, view: &View<'_>) {
        self.shown = Some(self.state());
        canvas.clear(theme::BACKGROUND);
        let bottom = canvas.height() - MARGIN - TOUCH;
        self.acts.clear();
        self.places = match view.buttons.len() {
            0 => Vec::new(),
            1 => vec![Rect::new(MARGIN, bottom, ROOM, TOUCH)],
            _ => widgets::pair(bottom).into(),
        };
        for (index, (button, place)) in view.buttons.iter().zip(&self.places).enumerate() {
            let held = self.press.current() == Some(index);
            let icon = button.icon.clone();
            widgets::button(canvas, *place, button.kind, icon, button.label, held);
            self.acts.push(button.act);
        }
        self.window = Rect::new(0.0, 0.0, WIDTH, bottom - MARGIN);
        let start = TOP - self.scroll.offset();
        let (held, mut end) = (self.scroll.held(), start);
        let mut more = None;
        canvas.clipped(0.0, self.window.h, |canvas| {
            end = draw_page(canvas, view, start);
            if let Some((act, label)) = view.more {
                let shown = Rect::new(MARGIN, end + GAP, ROOM, TOUCH);
                let place = Rect {
                    y: shown.y + self.scroll.offset(),
                    ..shown
                };
                let held = held.is_some_and(|point| place.contains(point));
                widgets::button(canvas, shown, Kind::Secondary, None, label, held);
                more = Some((place, act));
                end = shown.y + TOUCH;
            }
        });
        self.more = more;
        self.height = end - start + TOP;
    }
}

fn draw_page(canvas: &mut Canvas, view: &View<'_>, start: f32) -> f32 {
    let (height, top) = view.poster;
    let mut y = start;
    let poster = Rect::new(MARGIN, y, ROOM, height);
    Poster {
        paper: view.paper,
        icon: view.icon,
        place: (top, 136.0),
        label: view.label.as_ref().map(|label| match label {
            Label::State(state) => Label::State(*state),
            Label::Busy(words) => Label::Busy(words),
        }),
    }
    .draw(canvas, poster, false);
    y += height + GAP;
    if view.warning {
        y += draw_warning(canvas, y) + GAP;
    }
    if let Some(problem) = view.problem {
        y += draw_problem(canvas, y, problem) + GAP;
    }
    if let Some(heading) = view.heading {
        y += canvas.paragraph(at(MARGIN, y), text::LABEL, theme::TEXT, heading, ROOM) + 4.0;
    }
    for (words, style, color) in [
        (view.words, text::BODY, theme::TEXT),
        (view.note, text::DETAIL, theme::TEXT_SOFT),
    ] {
        if let Some(words) = words {
            y += canvas.paragraph(at(MARGIN, y), style, color, words, ROOM) + GAP;
        }
    }
    let row = (canvas.line(text::BODY) + GAP).max(FACT);
    let all: f32 = view.facts.iter().map(|_| row).sum();
    canvas.rounded(
        Rect::new(MARGIN, y, ROOM, all),
        theme::RADIUS,
        theme::SURFACE,
    );
    for (index, (name, value)) in view.facts.iter().enumerate() {
        if index > 0 {
            canvas.fill(Rect::new(MARGIN, y, ROOM, 1.0), theme::LINE);
        }
        let style = canvas.sized(text::BODY);
        let left = at(MARGIN + GAP, y + (row - style.line) / 2.0);
        let width = canvas.text(left, style, theme::TEXT_SOFT, name);
        // Le domaine d'une adresse doit se lire en entier.
        let room = ROOM - 2.0 * GAP - width - 12.0;
        let style = canvas.fitted(text::BODY_STRONG, value, room);
        let x = MARGIN + ROOM - GAP - canvas.measure(style, value);
        canvas.text(
            at(x, y + (row - style.line) / 2.0),
            style,
            theme::TEXT,
            value,
        );
        y += row;
    }
    y
}

fn draw_warning(canvas: &mut Canvas, y: f32) -> f32 {
    let (x, room) = (MARGIN + 54.0, ROOM - 54.0 - 12.0);
    let detail = "Installe-la seulement si tu connais son auteur.";
    let lines: f32 = {
        let line = canvas.line(text::DETAIL);
        canvas
            .wrap(
                text::DETAIL.grown(canvas.look().size.factor()),
                detail,
                room,
            )
            .iter()
            .map(|_| line)
            .sum()
    };
    let title = canvas.line(text::LABEL);
    let height = 12.0 + title + lines + 12.0;
    let rect = Rect::new(MARGIN, y, ROOM, height);
    canvas.rounded(rect, theme::RADIUS, theme::GLUE);
    canvas.rounded(rect.inset(2.0), theme::RADIUS - 2.0, theme::BACKGROUND);
    let corner = at(MARGIN + GAP, y + 12.0 + title / 2.0 - 12.0 + 2.0);
    icons::draw(canvas, &icons::ALERT, corner, 24.0, theme::GLUE);
    let words = "Appli non vérifiée";
    let style = canvas.fitted(text::LABEL, words, room);
    canvas.text(at(x, y + 12.0), style, theme::TEXT, words);
    canvas.paragraph(
        at(x, y + 12.0 + title),
        text::DETAIL,
        theme::TEXT_SOFT,
        detail,
        room,
    );
    height
}
