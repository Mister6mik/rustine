//! Dessin au doigt : une palette, des traits qu'on peut annuler, et une page à effacer.

use std::{fs, io, path::Path};

use crate::{
    app::{App, TOP},
    input::FINGERS,
    log::log,
    packages::data_is_mounted,
    phone::Phone,
};
use appli::{
    canvas::{Canvas, Point, Rect, WIDTH, at},
    file,
    icons::{self, Icon},
    protocol::Needs,
    text,
    theme::{self, Color, MARGIN},
    widgets::{self, Kind, Phase, Press, TOUCH, Touch},
};

/// Largeur du trait.
const BRUSH: f32 = 18.0;
const COLORS: [Color; 5] = [
    theme::PATCH,
    theme::VALVE,
    theme::GLUE,
    theme::DANGER,
    theme::TEXT,
];
/// Points gardés pour redessiner la page. Au-delà, les plus anciens sont oubliés.
const CAPACITY: usize = 20_000;
/// Distance entre deux points gardés : en dessous, l'œil ne voit pas la différence.
const STEP: f32 = 1.0;
/// Le dessin gardé : un trait par ligne, sa couleur puis ses points.
const FILE: &str = "/data/dessin";

/// Un trait : les points où le doigt est passé.
#[derive(Debug)]
struct Stroke {
    color: Color,
    points: Vec<Point>,
}

/// Ce que font les boutons.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Action {
    Undo,
    Erase,
    Restore,
}

/// La page et les doigts posés.
#[derive(Default)]
#[expect(clippy::struct_excessive_bools, reason = "états sans lien entre eux")]
pub struct Drawing {
    strokes: Vec<Stroke>,
    /// La page effacée, tant qu'on peut la rétablir.
    erased: Vec<Stroke>,
    /// Morceaux de traits pas encore à l'écran.
    fresh: Vec<(Point, Point, Color)>,
    /// Trait de chaque doigt posé, par son numéro dans `strokes`.
    active: [Option<usize>; FINGERS],
    /// Couleur choisie, par son numéro.
    color: usize,
    press: Press,
    tools_changed: bool,
    redraw: bool,
    /// Zones à toucher : les couleurs, puis les boutons. Connues au premier dessin.
    places: Vec<Rect>,
    /// Bas de la page.
    bottom: f32,
    /// Le dessin gardé est relu.
    loaded: bool,
    /// Le dessin a changé depuis qu'il est gardé.
    unsaved: bool,
}

fn to_text(strokes: &[Stroke]) -> String {
    let lines = strokes.iter().map(|stroke| {
        let color = COLORS.iter().position(|color| *color == stroke.color);
        let points: Vec<_> = stroke
            .points
            .iter()
            .map(|point| format!(" {:.1},{:.1}", point.x, point.y))
            .collect();
        format!("{}{}\n", color.unwrap_or(0), points.concat())
    });
    lines.collect()
}

/// Relit un dessin. Un trait abîmé est ignoré.
fn parse(text: &str) -> Vec<Stroke> {
    let stroke = |line: &str| {
        let mut words = line.split(' ');
        let color = *COLORS.get(words.next()?.parse::<usize>().ok()?)?;
        let points: Option<Vec<_>> = words
            .map(|point| {
                let (x, y) = point.split_once(',')?;
                let (x, y): (f32, f32) = (x.parse().ok()?, y.parse().ok()?);
                (x.is_finite() && y.is_finite()).then(|| at(x, y))
            })
            .collect();
        let points = points.filter(|points| !points.is_empty())?;
        Some(Stroke { color, points })
    };
    let mut left = CAPACITY;
    text.lines()
        .filter_map(stroke)
        .take_while(|stroke| {
            left = left.saturating_sub(stroke.points.len());
            left > 0
        })
        .collect()
}

impl Drawing {
    fn actions(&self) -> &'static [Action] {
        if self.erased.is_empty() {
            &[Action::Undo, Action::Erase]
        } else {
            &[Action::Restore]
        }
    }

    fn act(&mut self, action: Action) {
        match action {
            Action::Undo => drop(self.strokes.pop()),
            Action::Erase => self.erased = std::mem::take(&mut self.strokes),
            Action::Restore => self.strokes = std::mem::take(&mut self.erased),
        }
        // Un doigt encore posé continuerait un trait qui n'est plus là.
        self.active = [None; FINGERS];
        self.redraw = true;
        self.tools_changed = true;
        self.unsaved = true;
    }

    /// Relit le dessin gardé, une seule fois.
    fn load(&mut self) {
        if std::mem::replace(&mut self.loaded, true) {
            return;
        }
        match fs::read_to_string(FILE) {
            Ok(text) => self.put_under(parse(&text)),
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => log(&format!("dessin : {e}")),
        }
    }

    /// Glisse un ancien dessin sous les traits déjà faits.
    fn put_under(&mut self, mut old: Vec<Stroke>) {
        for slot in self.active.iter_mut().flatten() {
            *slot += old.len();
        }
        old.append(&mut self.strokes);
        self.strokes = old;
        self.redraw = true;
        self.tools_changed = true;
        self.forget_oldest();
    }

    /// Garde le dessin, s'il a changé et s'il y a où l'écrire.
    fn save(&mut self) {
        if !self.unsaved || !data_is_mounted() {
            return;
        }
        // Ouvert avant que `/data` soit là, Dessin n'a pas encore relu ce qu'il va remplacer.
        self.load();
        match file::replace(Path::new(FILE), to_text(&self.strokes).as_bytes()) {
            Ok(()) => self.unsaved = false,
            Err(e) => log(&format!("dessin : {e}")),
        }
    }

    fn start(&mut self, finger: usize, point: Point) {
        // Le premier trait remplace la consigne, et la page effacée est perdue pour de bon.
        self.redraw |= self.strokes.is_empty();
        self.tools_changed |= self.strokes.is_empty();
        self.erased.clear();
        self.unsaved = true;
        let color = COLORS.get(self.color).copied().unwrap_or(theme::TEXT);
        if let Some(slot) = self.active.get_mut(finger) {
            *slot = Some(self.strokes.len());
        }
        self.strokes.push(Stroke {
            color,
            points: vec![point],
        });
        self.fresh.push((point, point, color));
    }

    fn extend(&mut self, finger: usize, point: Point) {
        let index = self.active.get(finger).copied().flatten();
        let Some(stroke) = index.and_then(|index| self.strokes.get_mut(index)) else {
            return;
        };
        let Some(last) = stroke.points.last().copied() else {
            return;
        };
        if (point.x - last.x).hypot(point.y - last.y) < STEP {
            return;
        }
        stroke.points.push(point);
        self.fresh.push((last, point, stroke.color));
        self.forget_oldest();
    }

    /// Borne la mémoire employée par un très long dessin.
    fn forget_oldest(&mut self) {
        let mut count: usize = self.strokes.iter().map(|stroke| stroke.points.len()).sum();
        if count <= CAPACITY {
            return;
        }
        self.redraw = true;
        let mut gone = 0;
        for stroke in &self.strokes {
            if count <= CAPACITY / 2 || gone + 1 == self.strokes.len() {
                break;
            }
            count -= stroke.points.len();
            gone += 1;
        }
        self.strokes.drain(..gone);
        if let [only] = self.strokes.as_mut_slice()
            && only.points.len() > CAPACITY / 2
        {
            only.points.drain(..CAPACITY / 2);
        }
        for slot in &mut self.active {
            *slot = slot.and_then(|index| index.checked_sub(gone));
        }
    }

    fn draw_tools(&self, canvas: &mut Canvas) {
        let height = canvas.height();
        let area = Rect::new(0.0, self.bottom, WIDTH, height - self.bottom);
        canvas.fill(area, theme::BACKGROUND);
        let pressed = self.press.current();
        for (index, (place, color)) in self.places.iter().zip(COLORS).enumerate() {
            if index == self.color || pressed == Some(index) {
                canvas.disc(place.center(), 24.0, theme::TEXT);
                canvas.disc(place.center(), 22.0, theme::BACKGROUND);
            }
            canvas.disc(place.center(), 16.0, color);
        }
        let empty = self.strokes.is_empty();
        let places = self.places.iter().enumerate().skip(COLORS.len());
        for ((index, place), action) in places.zip(self.actions()) {
            let (label, icon) = match action {
                Action::Undo => ("Annuler le trait", None),
                Action::Erase => ("Effacer", Some(icons::TRASH)),
                Action::Restore => ("Rétablir le dessin", None),
            };
            let kind = if empty && *action != Action::Restore {
                Kind::Disabled
            } else {
                Kind::Secondary
            };
            let pressed = pressed == Some(index) && kind != Kind::Disabled;
            widgets::button(canvas, *place, kind, icon, label, pressed);
        }
    }
}

impl App for Drawing {
    fn name(&self) -> &'static str {
        "Dessin"
    }

    fn icon(&self) -> Icon {
        icons::DRAWING
    }

    fn needs(&self) -> Needs {
        Needs {
            whole_screen: true,
            ..Needs::default()
        }
    }

    fn open(&mut self) {
        if data_is_mounted() {
            self.load();
        }
    }

    fn close(&mut self) {
        self.sleep();
    }

    fn sleep(&mut self) {
        self.active = [None; FINGERS];
        self.press = Press::default();
        self.tools_changed = true;
        self.save();
    }

    fn touch(&mut self, touch: Touch, _phone: &mut Phone) {
        let pressed = self.press.current();
        let chosen = self.press.handle(touch, &self.places);
        self.tools_changed |= pressed != self.press.current();
        if let Some(index) = chosen {
            if let Some(button) = index.checked_sub(COLORS.len()) {
                let action = self.actions().get(button).copied();
                let possible = !self.strokes.is_empty() || action == Some(Action::Restore);
                if let Some(action) = action.filter(|_| possible) {
                    self.act(action);
                }
            } else {
                self.color = index;
                self.tools_changed = true;
            }
        }
        match touch.phase {
            Phase::Down if touch.at.y < self.bottom => self.start(touch.finger, touch.at),
            Phase::Down => {}
            Phase::Move => self.extend(touch.finger, touch.at),
            Phase::Up => {
                if let Some(slot) = self.active.get_mut(touch.finger) {
                    *slot = None;
                }
            }
        }
    }

    fn draw(&mut self, canvas: &mut Canvas, _phone: &Phone, full: bool) {
        let buttons = canvas.height() - MARGIN - TOUCH;
        let palette = buttons - 12.0 - TOUCH;
        self.bottom = palette - 12.0;
        self.places.clear();
        // Cinq zones de 48, réparties entre les marges.
        let gap = (WIDTH - 4.0 * MARGIN - 5.0 * TOUCH) / 4.0;
        let mut x = 2.0 * MARGIN;
        for _ in COLORS {
            self.places.push(Rect::new(x, palette, TOUCH, TOUCH));
            x += TOUCH + gap;
        }
        if self.actions().len() == 2 {
            self.places.extend(widgets::pair(buttons));
        } else {
            let wide = Rect::new(MARGIN, buttons, WIDTH - 2.0 * MARGIN, TOUCH);
            self.places.push(wide);
        }

        let all = full || std::mem::take(&mut self.redraw);
        if all {
            self.fresh.clear();
            let page = Rect::new(0.0, TOP, WIDTH, self.bottom - TOP);
            canvas.fill(page, theme::BACKGROUND);
            if self.strokes.is_empty() && self.erased.is_empty() {
                canvas.paragraph(
                    at(MARGIN, TOP + 8.0),
                    text::BODY,
                    theme::TEXT_SOFT,
                    "Dessine avec un ou deux doigts.",
                    WIDTH - 2.0 * MARGIN,
                );
            }
        }
        canvas.clipped(TOP, self.bottom, |canvas| {
            for stroke in self.strokes.iter().filter(|_| all) {
                if let [only] = stroke.points.as_slice() {
                    canvas.stroke(&[*only, *only], BRUSH, stroke.color);
                }
                for (from, to) in stroke.points.iter().zip(stroke.points.iter().skip(1)) {
                    canvas.stroke(&[*from, *to], BRUSH, stroke.color);
                }
            }
            for (from, to, color) in self.fresh.drain(..) {
                canvas.stroke(&[from, to], BRUSH, color);
            }
        });
        if full || std::mem::take(&mut self.tools_changed) {
            self.draw_tools(canvas);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn finger(drawing: &mut Drawing, finger: usize, phase: Phase, x: f32, y: f32) {
        let touch = Touch {
            finger,
            phase,
            at: at(x, y),
        };
        drawing.touch(touch, &mut Phone::default());
    }

    fn stroke(drawing: &mut Drawing, y: f32) {
        finger(drawing, 0, Phase::Down, 50.0, y);
        finger(drawing, 0, Phase::Move, 300.0, y);
        finger(drawing, 0, Phase::Up, 300.0, y);
    }

    #[test]
    fn a_drawing_is_kept_and_damage_is_ignored() {
        let stroke = |color, points: &[Point]| Stroke {
            color,
            points: points.to_vec(),
        };
        let strokes = [
            stroke(COLORS[0], &[at(10.5, 20.0), at(30.0, 40.0)]),
            stroke(COLORS[1], &[at(1.0, 2.0)]),
        ];
        let text = to_text(&strokes);
        assert_eq!(text, "0 10.5,20.0 30.0,40.0\n1 1.0,2.0\n");
        let damaged = format!("9 1,1\n{text}0\n1 NaN,2\n\nx\n1 3\n");
        assert_eq!(to_text(&parse(&damaged)), text);
    }

    #[test]
    fn a_late_load_keeps_old_and_new_strokes() {
        let mut drawing = Drawing {
            bottom: 600.0,
            ..Drawing::default()
        };
        finger(&mut drawing, 0, Phase::Down, 50.0, 200.0);
        drawing.put_under(parse("1 1,2\n2 3,4\n"));
        finger(&mut drawing, 0, Phase::Move, 90.0, 200.0);
        let text = to_text(&drawing.strokes);
        assert_eq!(text, "1 1.0,2.0\n2 3.0,4.0\n0 50.0,200.0 90.0,200.0\n");
    }

    #[test]
    fn strokes_can_be_undone_and_the_page_restored() -> Result<(), &'static str> {
        let (mut canvas, phone) = (Canvas::new(720, 1560)?, Phone::default());
        let mut drawing = Drawing::default();
        drawing.draw(&mut canvas, &phone, true);
        let press = |drawing: &mut Drawing, x, y| {
            finger(drawing, 0, Phase::Down, x, y);
            finger(drawing, 0, Phase::Up, x, y);
        };
        stroke(&mut drawing, 200.0);
        // La deuxième couleur.
        press(&mut drawing, 118.0, 680.0);
        stroke(&mut drawing, 300.0);
        drawing.draw(&mut canvas, &phone, false);
        assert_eq!(canvas.pixel(180.0, 200.0), Some(theme::PATCH.rgb(false)));
        assert_eq!(canvas.pixel(180.0, 300.0), Some(theme::VALVE.rgb(false)));
        // « Annuler le trait », puis « Effacer » et « Rétablir ».
        press(&mut drawing, 90.0, 740.0);
        assert_eq!(drawing.strokes.len(), 1);
        press(&mut drawing, 270.0, 740.0);
        assert!(drawing.strokes.is_empty());
        drawing.draw(&mut canvas, &phone, false);
        assert_eq!(
            canvas.pixel(180.0, 200.0),
            Some(theme::BACKGROUND.rgb(false))
        );
        press(&mut drawing, 180.0, 740.0);
        assert_eq!(drawing.strokes.len(), 1);
        drawing.draw(&mut canvas, &phone, false);
        assert_eq!(canvas.pixel(180.0, 200.0), Some(theme::PATCH.rgb(false)));
        // Un nouveau trait après « Effacer » perd l'ancienne page.
        press(&mut drawing, 270.0, 740.0);
        stroke(&mut drawing, 250.0);
        assert!(drawing.erased.is_empty() && drawing.strokes.len() == 1);
        Ok(())
    }

    #[test]
    fn a_very_long_drawing_stays_bounded() -> Result<(), &'static str> {
        let mut drawing = Drawing::default();
        drawing.draw(&mut Canvas::new(720, 1560)?, &Phone::default(), true);
        finger(&mut drawing, 1, Phase::Down, 10.0, 100.0);
        for index in 0..30_000_u16 {
            let x = f32::from(index % 300);
            finger(&mut drawing, 1, Phase::Move, x, 200.0);
        }
        let count = |drawing: &Drawing| -> usize {
            drawing
                .strokes
                .iter()
                .map(|stroke| stroke.points.len())
                .sum()
        };
        assert!(count(&drawing) <= CAPACITY);
        let before = count(&drawing);
        finger(&mut drawing, 1, Phase::Move, 150.0, 400.0);
        assert_eq!(count(&drawing), before + 1, "le trait en cours continue");
        Ok(())
    }
}
