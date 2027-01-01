//! L'écran verrouillé : l'heure, ce qui tourne, et un geste pour ouvrir.
//!
//! Il évite les appuis dans une poche. Il n'a pas de code : ce n'est pas une protection.

use std::time::{Duration, Instant};

use appli::{
    canvas::{Canvas, Point, Rect, WIDTH, at},
    clock::Clock,
    icons::{self, Icon},
    protocol::Activity,
    text,
    theme::{self, MARGIN},
    widgets::{Phase, Touch},
};

use crate::{
    app::BAR,
    home::draw_clock,
    page::{Item, Page, Row},
};

/// Distance à glisser vers le haut.
const SWIPE: f32 = 120.0;
/// Ou temps à garder le doigt sur la pastille, et rayon de cette zone.
const HOLD: Duration = Duration::from_secs(1);
const REACH: f32 = 36.0;

/// Ce qui est affiché.
#[derive(Clone, Debug, PartialEq)]
pub struct Content {
    pub clock: Clock,
    /// Travaux en cours, avec l'icône de leur appli.
    pub activities: Vec<(Icon, Activity)>,
    /// Alertes pas encore lues. Leur contenu reste caché.
    pub unread: usize,
}

/// L'écran verrouillé.
#[derive(Debug, Default)]
pub struct Lock {
    /// Doigt posé : son numéro, sa hauteur au départ, et quand, s'il est sur la pastille.
    drag: Option<(usize, f32, Option<Instant>)>,
    patch: Point,
    page: Page<()>,
    shown: Option<(Content, bool)>,
}

impl Lock {
    fn is_held(&self) -> bool {
        matches!(self.drag, Some((_, _, Some(_))))
    }

    /// Traite un toucher. Renvoie vrai s'il faut ouvrir.
    pub fn touch(&mut self, touch: Touch) -> bool {
        match (touch.phase, self.drag) {
            (Phase::Down, None) => {
                let (dx, dy) = (touch.at.x - self.patch.x, touch.at.y - self.patch.y);
                let held = (dx.hypot(dy) <= REACH).then(Instant::now);
                self.drag = Some((touch.finger, touch.at.y, held));
                false
            }
            (Phase::Move, Some((finger, start, _))) if finger == touch.finger => {
                start - touch.at.y >= SWIPE
            }
            (Phase::Up, Some((finger, ..))) if finger == touch.finger => {
                self.drag = None;
                false
            }
            _ => false,
        }
    }

    /// Moment où le doigt gardé sur la pastille ouvrira.
    pub fn deadline(&self) -> Option<Instant> {
        let (_, _, held) = self.drag?;
        held.map(|since| since + HOLD)
    }

    pub fn draw(&mut self, canvas: &mut Canvas, content: Content, full: bool) {
        let wanted = (content, self.is_held());
        if !full && self.shown.as_ref() == Some(&wanted) {
            return;
        }
        let (content, held) = &wanted;
        let height = canvas.height();
        canvas.fill(Rect::new(0.0, BAR, WIDTH, height - BAR), theme::BACKGROUND);
        let under_clock = draw_clock(canvas, &content.clock) + 40.0;

        let (label, hint) = (
            "Glisse vers le haut pour ouvrir",
            "ou garde le doigt sur la pastille",
        );
        let room = WIDTH - 2.0 * MARGIN;
        let big = canvas.fitted(text::LABEL, label, room);
        let small = canvas.fitted(text::DETAIL, hint, room);
        let mut y = height - 32.0 - small.line;
        let line = Rect::new(0.0, y, WIDTH, small.line);
        canvas.centered(line, small, theme::TEXT_SOFT, hint);
        y -= big.line;
        canvas.centered(Rect::new(0.0, y, WIDTH, big.line), big, theme::TEXT, label);

        self.patch = at(WIDTH / 2.0, y - 44.0);
        let (x, tip) = (self.patch.x, self.patch.y - 88.0);
        for from in [
            self.patch,
            at(x - 10.0, tip + 10.0),
            at(x + 10.0, tip + 10.0),
        ] {
            canvas.stroke(&[from, at(x, tip)], 2.0, theme::TEXT);
        }
        canvas.disc(self.patch, if *held { 18.0 } else { 12.0 }, theme::PATCH);

        let mut rows: Vec<_> = content
            .activities
            .iter()
            .map(|(icon, activity)| {
                Row::reading(activity.name.clone(), activity.detail.clone()).icon(icon.clone())
            })
            .collect();
        if content.unread > 0 {
            let s = if content.unread > 1 { "s" } else { "" };
            let title = format!("{} alerte{s}", content.unread);
            rows.push(Row::reading(title, "À lire après ouverture").icon(icons::ALERT));
        }
        let items = if rows.is_empty() {
            Vec::new()
        } else {
            vec![Item::Rows(rows)]
        };
        self.page.set(items);
        self.page.draw(canvas, (under_clock, tip - 8.0), true);
        self.shown = Some(wanted);
    }
}
