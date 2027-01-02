//! Une liste ouverte : ce qui reste, puis ce qui est fait.

use std::time::{Duration, Instant};

use appli::{
    canvas::{Canvas, Point, Rect, WIDTH, at},
    icons,
    scroll::Scroll,
    text,
    theme::{self, Color, MARGIN},
    widgets::{Kind, TOUCH, Touch},
};

use crate::{
    foot::{Foot, Hit, Label, Notice},
    store::{Item, List},
};

const ROOM: f32 = WIDTH - 2.0 * MARGIN;
/// Hauteur d'une ligne d'un seul mot.
const ROW: f32 = 60.0;
/// Rayon de la case à cocher.
const BOX: f32 = 14.0;
/// Début du texte d'une ligne, et sa largeur.
const LEFT: f32 = 2.0 * MARGIN + 2.0 * BOX + 12.0;
const TEXT: f32 = WIDTH - 2.0 * MARGIN - LEFT;
/// Au-delà, les points seraient trop petits : il reste les chiffres.
const MOST_DOTS: usize = 20;
/// La case se remplit, puis la ligne va à sa place.
const TICK: f32 = 0.12;
const SLIDE: f32 = 0.25;
const FRAME: Duration = Duration::from_millis(16);

/// Ce que l'utilisateur a choisi. Les numéros sont ceux des lignes dans la liste.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Choice {
    Check(usize),
    Rename(usize),
    Remove(usize),
    Add,
    Restart,
    RenameList,
    RemoveList,
    Notice,
}

/// Une ligne qui vient d'être cochée ou décochée, en chemin.
struct Motion {
    start: Instant,
    item: usize,
    /// Hauteur de chaque ligne avant, et nombre de lignes cochées.
    tops: Vec<f32>,
    done: usize,
}

#[derive(Default)]
pub struct Page {
    /// Les lignes se renomment et se suppriment au lieu de se cocher.
    pub editing: bool,
    scroll: Scroll,
    window: Rect,
    height: f32,
    /// Place de chaque ligne dans la page, dans l'ordre de la liste.
    places: Vec<Rect>,
    foot: Foot,
    buttons: Vec<Choice>,
    motion: Option<Motion>,
}

impl Page {
    /// Ce qui change l'image quand le doigt bouge.
    pub fn state(&self) -> (f32, Option<Point>, Option<usize>) {
        let scroll = &self.scroll;
        (scroll.offset(), scroll.held(), self.foot.pressed())
    }

    pub fn release(&mut self) {
        self.scroll.release();
        self.foot.release();
        self.motion = None;
    }

    pub fn is_moving(&self) -> bool {
        self.motion.is_some()
    }

    pub fn deadline(&self) -> Option<Instant> {
        self.motion.as_ref().map(|_| Instant::now() + FRAME)
    }

    /// À appeler juste avant de cocher ou décocher cette ligne.
    pub fn animate(&mut self, list: &List, item: usize) {
        self.motion = Some(Motion {
            start: Instant::now(),
            item,
            tops: self.places.iter().map(|place| place.y).collect(),
            done: list.done(),
        });
    }

    pub fn touch(&mut self, touch: Touch) -> Option<Choice> {
        match self.foot.touch(touch) {
            Some(Hit::Notice) => return Some(Choice::Notice),
            Some(Hit::Button(index)) => return self.buttons.get(index).copied(),
            None => {}
        }
        let point = self.scroll.touch(touch, self.window, self.height)?;
        let row = self.places.iter().position(|place| place.contains(point))?;
        Some(match self.editing {
            false => Choice::Check(row),
            true if point.x > WIDTH - MARGIN - TOUCH - 8.0 => Choice::Remove(row),
            true => Choice::Rename(row),
        })
    }

    fn labels(&mut self, list: &List) -> Vec<Label> {
        let add = (Kind::Main, Some(icons::ADD), "Ajouter");
        let (buttons, labels) = if self.editing {
            let rename = (Kind::Secondary, None, "Nom de la liste");
            let remove = (Kind::Danger, None, "Supprimer la liste");
            (
                vec![Choice::RenameList, Choice::RemoveList],
                vec![rename, remove],
            )
        } else if list.is_finished() {
            let add = (Kind::Secondary, add.1, add.2);
            let restart = (Kind::Main, None, "Recommencer");
            (vec![Choice::Add, Choice::Restart], vec![add, restart])
        } else {
            (vec![Choice::Add], vec![add])
        };
        self.buttons = buttons;
        labels
    }

    pub fn draw(&mut self, canvas: &mut Canvas, list: &List, notice: Notice<'_>) {
        canvas.clear(theme::BACKGROUND);
        let labels = self.labels(list);
        let bottom = self.foot.draw(canvas, &labels, notice);
        if list.items.is_empty() {
            self.places.clear();
            self.height = 0.0;
            let title = at(MARGIN, bottom / 2.0 - 40.0);
            let words = "Rien pour l'instant";
            let high = canvas.paragraph(title, text::TITLE, theme::TEXT, words, ROOM);
            let place = at(MARGIN, title.y + high + 8.0);
            let hint = "Touche « Ajouter » pour remplir la liste.";
            canvas.paragraph(place, text::BODY, theme::TEXT_SOFT, hint, ROOM);
            return;
        }
        let time = self.motion.as_ref().map(|motion| {
            let time = motion.start.elapsed().as_secs_f32();
            (time / TICK, ease((time - TICK) / SLIDE))
        });
        // Le dernier dessin se fait à l'arrivée.
        let moving = time.filter(|(_, slide)| *slide < 1.0);
        if moving.is_none() {
            self.motion = None;
        }
        let top = self.draw_progress(canvas, list, moving.map_or(1.0, |(_, slide)| slide));
        self.window = Rect::new(0.0, top, WIDTH, bottom - top);
        self.place_rows(canvas, list, top);
        canvas.clipped(top, bottom, |canvas| self.draw_rows(canvas, list, moving));
    }

    /// Un point par ligne, et ce qui est fait en toutes lettres. Renvoie le haut des lignes.
    fn draw_progress(&self, canvas: &mut Canvas, list: &List, slide: f32) -> f32 {
        let (count, done) = (list.items.len(), list.done());
        let mut y = 8.0;
        if count <= MOST_DOTS {
            draw_dots(
                canvas,
                count,
                done,
                self.motion.as_ref().map(|m| m.done),
                slide,
            );
            y += 28.0;
        }
        let words = if list.is_finished() {
            "Tout est fait".to_owned()
        } else {
            format!("{done} sur {count}")
        };
        canvas.text(at(MARGIN, y), text::BODY, theme::TEXT_SOFT, &words);
        y + canvas.line(text::BODY) + 12.0
    }

    fn place_rows(&mut self, canvas: &mut Canvas, list: &List, top: f32) {
        let line = canvas.line(text::LABEL);
        self.places = vec![Rect::default(); list.items.len()];
        let mut y = top;
        for index in list.order() {
            let (Some(item), Some(place)) = (list.items.get(index), self.places.get_mut(index))
            else {
                continue;
            };
            let lines = canvas.wrap(text::LABEL, &item.name, TEXT);
            let words: f32 = lines.iter().map(|_| line).sum();
            *place = Rect::new(MARGIN, y, ROOM, (words + 24.0).max(ROW));
            y += place.h;
        }
        self.height = y - top + MARGIN;
    }

    /// `moving` : où en sont la case et la ligne qui change de place.
    fn draw_rows(&self, canvas: &mut Canvas, list: &List, moving: Option<(f32, f32)>) {
        let (offset, held) = (self.scroll.offset(), self.scroll.held());
        let height: f32 = self.places.iter().map(|place| place.h).sum();
        let top = self.window.y - offset;
        let paper = Rect::new(MARGIN, top, ROOM, height);
        canvas.rounded(paper, theme::RADIUS, theme::SURFACE);
        let motion = self.motion.as_ref().zip(moving);
        let mut order = list.order();
        if let Some((motion, _)) = motion {
            // La ligne qui bouge passe par-dessus les autres.
            order.retain(|index| *index != motion.item);
            order.push(motion.item);
        }
        for index in order {
            let (Some(item), Some(place)) = (list.items.get(index), self.places.get(index)) else {
                continue;
            };
            let mut y = place.y;
            let mut tick = 1.0;
            if let Some((motion, (ticked, slide))) = motion {
                let from = motion.tops.get(index).copied().unwrap_or(y);
                y = from + (y - from) * slide;
                if index == motion.item {
                    tick = ticked.clamp(0.0, 1.0);
                }
            }
            let pressed = held.is_some_and(|point| place.contains(point));
            let shown = Rect::new(MARGIN, y - offset, ROOM, place.h);
            let ends = (shown.y < top + 1.0, shown.y + shown.h > top + height - 1.0);
            if shown.y < self.window.y + self.window.h && shown.y + shown.h > self.window.y {
                draw_paper(canvas, shown, ends, pressed);
                self.draw_row(canvas, shown, item, (pressed, tick));
            }
        }
    }

    fn draw_row(
        &self,
        canvas: &mut Canvas,
        place: Rect,
        item: &Item,
        (pressed, tick): (bool, f32),
    ) {
        let (ink, paper) = if pressed {
            (theme::BACKGROUND, theme::TEXT)
        } else {
            (theme::TEXT, theme::SURFACE)
        };
        let faded = item.done && !pressed;
        let color = if faded { theme::TEXT_SOFT } else { ink };
        let middle = place.center().y;
        // Pour modifier, pas de case : un appui ne cocherait rien.
        let left = if self.editing { 2.0 * MARGIN } else { LEFT };
        if !self.editing {
            draw_box(canvas, middle, (ink, paper), pressed, (item.done, tick));
        }
        let lines = canvas.wrap(text::LABEL, &item.name, TEXT);
        let line = canvas.line(text::LABEL);
        let high: f32 = lines.iter().map(|_| line).sum();
        let mut y = middle - high / 2.0;
        for words in lines {
            let width = canvas.text(at(left, y), text::LABEL, color, &words);
            if item.done {
                let bar = Rect::new(left, y + line / 2.0, width * tick, 2.0);
                canvas.fill(bar, color);
            }
            y += line;
        }
        if self.editing {
            let corner = at(place.x + place.w - MARGIN - 24.0, middle - 12.0);
            icons::draw(canvas, &icons::TRASH, corner, 24.0, ink);
        }
    }
}

/// La case d'une ligne, qui se remplit ou se vide depuis son centre.
fn draw_box(
    canvas: &mut Canvas,
    middle: f32,
    (ink, paper): (Color, Color),
    pressed: bool,
    (done, tick): (bool, f32),
) {
    let center = at(2.0 * MARGIN + BOX, middle);
    let edge = if pressed { ink } else { theme::OUTLINE };
    canvas.disc(center, BOX, edge);
    canvas.disc(center, BOX - 3.0, paper);
    let filled = if done { tick } else { 1.0 - tick };
    if filled > 0.0 {
        canvas.disc(center, BOX * filled, ink);
    }
    if done && tick >= 1.0 {
        let point = |x: f32, y: f32| at(center.x + x, center.y + y);
        let check = [point(-6.0, 0.5), point(-2.0, 4.5), point(6.0, -4.5)];
        canvas.stroke(&check, 3.0, paper);
    }
}

/// Le fond d'une ligne. La première et la dernière suivent les coins du papier.
fn draw_paper(canvas: &mut Canvas, place: Rect, (first, last): (bool, bool), pressed: bool) {
    if pressed {
        canvas.rounded(place, theme::RADIUS, theme::TEXT);
        return;
    }
    canvas.rounded(place, theme::RADIUS, theme::SURFACE);
    let half = theme::RADIUS;
    if !first {
        let band = Rect::new(place.x, place.y, place.w, half);
        canvas.fill(band, theme::SURFACE);
        canvas.fill(Rect { h: 1.0, ..band }, theme::LINE);
    }
    if !last {
        let y = place.y + place.h - half;
        canvas.fill(Rect::new(place.x, y, place.w, half), theme::SURFACE);
    }
}

/// La rangée de points : pleins pour ce qui est fait, et la pastille sur le suivant.
fn draw_dots(canvas: &mut Canvas, count: usize, done: usize, before: Option<usize>, slide: f32) {
    let steps = (1..count).fold(0.0, |sum, _| sum + 1.0_f32).max(1.0);
    let gap = (ROOM - 24.0) / steps;
    let place = |index: usize| {
        let ahead = (0..index.min(count.saturating_sub(1))).fold(0.0, |sum, _| sum + gap);
        at(MARGIN + 12.0 + ahead, 20.0)
    };
    let small = (gap * 0.3).min(6.0);
    for index in 0..count {
        let color = if index < done {
            theme::TEXT
        } else {
            theme::LINE
        };
        canvas.disc(place(index), small, color);
    }
    // Tout fini, la pastille rejoint le dernier point et s'efface.
    let most = (gap * 0.55).min(12.0);
    let size = if done == count {
        most * (1.0 - slide)
    } else {
        most
    };
    if size > small {
        let (from, to) = (place(before.unwrap_or(done)), place(done));
        canvas.disc(
            at(from.x + (to.x - from.x) * slide, to.y),
            size,
            theme::PATCH,
        );
    }
}

/// Part vite, et arrive doucement.
fn ease(time: f32) -> f32 {
    1.0 - (1.0 - time.clamp(0.0, 1.0)).powi(3)
}
