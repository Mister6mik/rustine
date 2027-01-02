//! Les enregistrements, et le gros bouton du micro.

use appli::{
    canvas::{Canvas, Point, Rect, WIDTH, at},
    clock, icons,
    scroll::Scroll,
    text,
    theme::{self, MARGIN},
    widgets::{Press, TOUCH, Touch},
};

use crate::{
    deck::round,
    shelf::{Clip, length},
};

const ROOM: f32 = WIDTH - 2.0 * MARGIN;
/// Rayon du gros bouton, et espace dessous.
pub const BIG: f32 = 56.0;
const BELOW: f32 = 32.0;
/// Largeur de la zone qui joue, au bout d'une ligne.
const PLAY: f32 = 64.0;

/// Ce que l'utilisateur a choisi.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Choice {
    Record,
    /// Jouer, ou arrêter. L'enregistrement est donné par son début.
    Play(i64),
    Rename(i64),
    /// L'action de la phrase du bas.
    Notice,
}

/// Une phrase au-dessus du bouton, et son action.
pub type Notice<'a> = Option<(&'a str, Option<&'static str>)>;

#[derive(Default)]
pub struct List {
    scroll: Scroll,
    window: Rect,
    height: f32,
    rows: Vec<(Rect, i64)>,
    press: Press,
    /// Le gros bouton, puis l'action de la phrase.
    places: Vec<Rect>,
}

impl List {
    /// Ce qui change l'image quand le doigt bouge.
    pub fn state(&self) -> (f32, Option<Point>, Option<usize>) {
        let scroll = &self.scroll;
        (scroll.offset(), scroll.held(), self.press.current())
    }

    pub fn release(&mut self) {
        self.scroll.release();
        self.press = Press::default();
    }

    pub fn touch(&mut self, touch: Touch) -> Option<Choice> {
        match self.press.handle(touch, &self.places) {
            Some(0) => return Some(Choice::Record),
            Some(_) => return Some(Choice::Notice),
            None => {}
        }
        let point = self.scroll.touch(touch, self.window, self.height)?;
        let (row, start) = self.rows.iter().find(|(row, _)| row.contains(point))?;
        Some(if point.x > row.x + row.w - PLAY {
            Choice::Play(*start)
        } else {
            Choice::Rename(*start)
        })
    }

    /// `playing` : celui qui joue, et où il en est.
    pub fn draw(
        &mut self,
        canvas: &mut Canvas,
        clips: &[Clip],
        playing: Option<(i64, u64)>,
        notice: Notice<'_>,
    ) {
        canvas.clear(theme::BACKGROUND);
        let center = at(WIDTH / 2.0, canvas.height() - BELOW - BIG);
        let pressed = self.press.current();
        round(canvas, center, BIG, &icons::MICROPHONE, pressed == Some(0));
        let side = 2.0 * BIG;
        self.places = vec![Rect::new(center.x - BIG, center.y - BIG, side, side)];
        let mut bottom = center.y - BIG - 16.0;
        if let Some((words, action)) = notice {
            bottom = self.draw_notice(canvas, bottom, words, action);
        }
        self.window = Rect::new(0.0, 0.0, WIDTH, bottom);
        self.rows.clear();
        self.height = 0.0;
        if clips.is_empty() {
            let title = at(MARGIN, 120.0);
            let words = "Aucun enregistrement";
            let high = canvas.paragraph(title, text::TITLE, theme::TEXT, words, ROOM);
            let hint = "Un appui sur le micro, et ça enregistre. Un deuxième, et c'est gardé.";
            let place = at(MARGIN, title.y + high + 8.0);
            canvas.paragraph(place, text::BODY, theme::TEXT_SOFT, hint, ROOM);
            return;
        }
        let high = 12.0 + canvas.line(text::LABEL) + canvas.line(text::DETAIL) + 12.0;
        let mut y = 8.0;
        for clip in clips {
            self.rows
                .push((Rect::new(MARGIN, y, ROOM, high), clip.start));
            y += high;
        }
        self.height = y + 8.0;
        let (offset, held) = (self.scroll.offset(), self.scroll.held());
        canvas.clipped(0.0, bottom, |canvas| {
            let page = Rect::new(MARGIN, 8.0 - offset, ROOM, y - 8.0);
            canvas.rounded(page, theme::RADIUS, theme::SURFACE);
            let now = clock::seconds();
            for (index, (clip, (row, _))) in clips.iter().zip(&self.rows).enumerate() {
                let shown = Rect {
                    y: row.y - offset,
                    ..*row
                };
                if shown.y > bottom || shown.y + high < 0.0 {
                    continue;
                }
                if index > 0 {
                    let line = Rect::new(MARGIN * 2.0, shown.y, ROOM - 2.0 * MARGIN, 1.0);
                    canvas.fill(line, theme::LINE);
                }
                let held = held.filter(|point| row.contains(*point));
                let place = playing.filter(|(start, _)| *start == clip.start);
                draw_row(canvas, shown, clip, (now, place.map(|p| p.1)), held);
            }
        });
    }

    /// Renvoie le haut de la phrase.
    fn draw_notice(
        &mut self,
        canvas: &mut Canvas,
        bottom: f32,
        words: &str,
        action: Option<&str>,
    ) -> f32 {
        let strong = text::BODY_STRONG;
        let wide = action.map_or(0.0, |action| canvas.measure(strong, action) + 2.0 * MARGIN);
        let room = ROOM - MARGIN - wide.max(MARGIN);
        let lines = canvas.wrap(text::BODY, words, room).len();
        #[allow(
            clippy::cast_precision_loss,
            reason = "une phrase tient en peu de lignes"
        )]
        let high = (canvas.line(text::BODY) * lines as f32 + 16.0).max(TOUCH);
        let band = Rect::new(MARGIN, bottom - high, ROOM, high);
        canvas.rounded(band, theme::RADIUS, theme::SURFACE_HIGH);
        let used = canvas.line(text::BODY);
        let top = if lines > 1 {
            band.y + 8.0
        } else {
            band.center().y - used / 2.0
        };
        let place = at(band.x + MARGIN, top);
        canvas.paragraph(place, text::BODY, theme::TEXT, words, room);
        if let Some(action) = action {
            let place = Rect::new(band.x + band.w - wide, band.y, wide, high);
            let ink = if self.press.current() == Some(1) {
                canvas.rounded(place, theme::RADIUS, theme::TEXT);
                theme::BACKGROUND
            } else {
                theme::TEXT
            };
            let strong = canvas.sized(strong);
            canvas.centered(place, strong, ink, action);
            self.places.push(place);
        }
        band.y - 12.0
    }
}

/// `held` : le doigt posé sur la ligne. `playing` : l'échantillon qui joue.
fn draw_row(
    canvas: &mut Canvas,
    row: Rect,
    clip: &Clip,
    (now, playing): (i64, Option<u64>),
    held: Option<Point>,
) {
    let edge = row.x + row.w - PLAY;
    if let Some(point) = held {
        let zone = if point.x > edge {
            Rect::new(edge, row.y, PLAY, row.h)
        } else {
            Rect::new(row.x, row.y, row.w - PLAY, row.h)
        };
        canvas.rounded(zone.inset(4.0), theme::RADIUS - 4.0, theme::SURFACE_HIGH);
    }
    let (title, detail) = (canvas.sized(text::LABEL), canvas.sized(text::DETAIL));
    let (x, room) = (row.x + MARGIN, edge - row.x - MARGIN);
    let words = canvas.shortened(title, &clip.title(), room);
    canvas.text(at(x, row.y + 12.0), title, theme::TEXT, &words);
    let line = at(x, row.y + 12.0 + title.line);
    let icon = at(edge + (PLAY - 24.0) / 2.0, row.y + row.h / 2.0 - 12.0);
    let Some(place) = playing else {
        let words = canvas.shortened(detail, &clip.detail(now), room);
        canvas.text(line, detail, theme::TEXT_SOFT, &words);
        icons::draw(canvas, &icons::PLAY, icon, 24.0, theme::TEXT);
        return;
    };
    let words = format!("{} sur {}", length(place), length(clip.samples));
    let words = canvas.shortened(detail, &words, room);
    canvas.text(line, detail, theme::PATCH, &words);
    icons::draw(canvas, &icons::PAUSE, icon, 24.0, theme::PATCH);
    // La pastille avance le long de la ligne.
    let track = Rect::new(x, row.y + row.h - 7.0, row.w - 2.0 * MARGIN, 2.0);
    #[allow(clippy::cast_precision_loss, reason = "trois heures au plus")]
    let part = (place as f32 / clip.samples.max(1) as f32).min(1.0);
    canvas.fill(track, theme::LINE);
    canvas.disc(
        at(track.x + track.w * part, track.y + 1.0),
        4.0,
        theme::PATCH,
    );
}
