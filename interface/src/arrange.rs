//! Ranger l'accueil : glisser une appli à sa place, ou toucher l'appli, puis l'endroit voulu.

use appli::{
    canvas::{Canvas, Point, Rect, WIDTH, at},
    text,
    theme::{self, Color, MARGIN, RADIUS},
    widgets::{Phase, Touch},
};

use crate::{
    app::TOP,
    desk::{Desk, PLACES},
    home::{Grid, search_place},
    phone::Phone,
};

/// Un doigt qui bouge moins que cela touche, et ne glisse pas.
const SLACK: f32 = 8.0;
/// Entre les places et l'endroit où retirer.
const ABOVE: f32 = 20.0;
/// Longueur d'un trait de pointillé, et du vide qui le suit.
const DASH: (f32, f32) = (5.0, 4.0);

/// Une appli emportée par le doigt.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Carried {
    finger: usize,
    /// Place d'où elle vient. `None` si le doigt est posé à côté des applis.
    place: Option<usize>,
    start: Point,
    now: Point,
    moved: bool,
}

/// L'écran « Ranger ».
#[derive(Debug, Default)]
pub struct Arrange {
    carried: Option<Carried>,
    /// Place touchée, qui attend l'endroit voulu.
    picked: Option<usize>,
    cells: Vec<Rect>,
    bin: Rect,
    changed: bool,
}

impl Arrange {
    /// Oublie le doigt posé.
    pub fn release(&mut self) {
        self.changed |= self.carried.take().is_some();
    }

    fn cell_at(&self, point: Point) -> Option<usize> {
        // L'espace entre deux cases est à la plus proche.
        self.cells
            .iter()
            .position(|cell| cell.inset(-6.0).contains(point))
    }

    pub fn touch(&mut self, touch: Touch, desk: &mut Desk) {
        match (touch.phase, self.carried) {
            (Phase::Down, None) => {
                let filled = |place: &usize| desk.places().nth(*place).flatten().is_some();
                self.carried = Some(Carried {
                    finger: touch.finger,
                    place: self.cell_at(touch.at).filter(filled),
                    start: touch.at,
                    now: touch.at,
                    moved: false,
                });
            }
            (Phase::Move, Some(mut carried)) if carried.finger == touch.finger => {
                let (x, y) = (touch.at.x - carried.start.x, touch.at.y - carried.start.y);
                carried.moved |= x.hypot(y) > SLACK;
                carried.now = touch.at;
                self.carried = Some(carried);
            }
            (Phase::Up, Some(carried)) if carried.finger == touch.finger => {
                self.carried = None;
                if carried.moved {
                    if let Some(from) = carried.place {
                        self.put(from, touch.at, desk);
                        self.picked = None;
                    }
                } else if let Some(from) = self.picked.take() {
                    self.put(from, touch.at, desk);
                } else {
                    self.picked = carried.place;
                }
            }
            _ => return,
        }
        self.changed = true;
    }

    /// Pose l'appli de cette place là où est le doigt. À côté de tout, elle revient chez elle.
    fn put(&self, from: usize, point: Point, desk: &mut Desk) {
        if self.bin.contains(point) {
            let key = desk.places().nth(from).flatten().map(|e| e.key.clone());
            if let Some(key) = key {
                desk.unpin(&key);
            }
        } else if let Some(to) = self.cell_at(point) {
            desk.swap(from, to);
        }
    }

    pub fn draw(&mut self, canvas: &mut Canvas, phone: &Phone, full: bool) {
        if !std::mem::take(&mut self.changed) && !full {
            return;
        }
        let bottom = canvas.height();
        canvas.fill(Rect::new(0.0, TOP, WIDTH, bottom - TOP), theme::BACKGROUND);
        let help = "Glisse une appli à sa place. Ou touche l'appli, puis l'endroit voulu.";
        let room = WIDTH - 2.0 * MARGIN;
        canvas.paragraph(at(MARGIN, TOP + 4.0), text::BODY, theme::TEXT, help, room);

        // Toutes les places se voient, même quand le texte est très grand.
        let name = canvas.sized(text::BODY_STRONG);
        let name = name.exactly((20.0 / name.size).min(1.0));
        let grid = Grid::new(canvas, 3, 60.0, name);
        self.bin = search_place(bottom);
        let top = self.bin.y - ABOVE - grid.height(PLACES);
        self.cells = grid.places(PLACES, top);
        let carried = self.carried.filter(|carried| carried.moved);
        let taken = carried.and_then(|carried| carried.place);
        for (index, (cell, entry)) in self.cells.iter().zip(phone.desk.places()).enumerate() {
            let entry = entry.filter(|_| taken != Some(index));
            let Some(entry) = entry else {
                dashed(canvas, grid.icon(*cell).inset(2.0));
                continue;
            };
            if self.picked == Some(index) {
                lifted(canvas, *cell);
            }
            grid.draw(canvas, *cell, entry, false);
        }
        dashed(canvas, self.bin);
        let label = "Lâcher ici pour retirer";
        let style = canvas.fitted(text::LABEL, label, self.bin.w - 2.0 * MARGIN);
        canvas.centered(self.bin, style, theme::TEXT, label);

        let entry = taken.and_then(|place| phone.desk.places().nth(place).flatten());
        if let (Some(entry), Some(carried)) = (entry, carried) {
            let (w, h) = grid.cell;
            let corner = at(carried.now.x - w / 2.0, carried.now.y - h / 2.0);
            let cell = Rect::new(corner.x, corner.y.max(TOP + 10.0), w, h);
            lifted(canvas, cell);
            grid.draw(canvas, cell, entry, false);
        }
    }
}

/// Une appli tenue : le fond est plus clair, et le bord dit qu'elle est active.
fn lifted(canvas: &mut Canvas, cell: Rect) {
    let around = Rect::new(cell.x - 2.0, cell.y - 9.0, cell.w + 4.0, cell.h + 15.0);
    canvas.rounded(around.inset(-3.0), RADIUS + 3.0, theme::PATCH);
    canvas.rounded(around, RADIUS, theme::SURFACE_HIGH);
}

/// Un cadre arrondi en pointillé : ici, quelque chose peut se poser.
fn dashed(canvas: &mut Canvas, place: Rect) {
    const COLOR: Color = theme::OUTLINE;
    frame_corners(canvas, place);
    let long = DASH.0 + DASH.1;
    let (left, right) = (place.x + RADIUS + DASH.1, place.x + place.w - RADIUS);
    let mut x = left;
    while x + DASH.0 <= right {
        for y in [place.y, place.y + place.h - 2.0] {
            canvas.fill(Rect::new(x, y, DASH.0, 2.0), COLOR);
        }
        x += long;
    }
    let mut y = place.y + RADIUS + DASH.1;
    while y + DASH.0 <= place.y + place.h - RADIUS {
        for x in [place.x, place.x + place.w - 2.0] {
            canvas.fill(Rect::new(x, y, 2.0, DASH.0), COLOR);
        }
        y += long;
    }
}

/// Les quatre coins du cadre : des arcs pleins.
fn frame_corners(canvas: &mut Canvas, place: Rect) {
    let radius = RADIUS - 1.0;
    let (left, right) = (place.x + RADIUS, place.x + place.w - RADIUS);
    let (top, bottom) = (place.y + RADIUS, place.y + place.h - RADIUS);
    for (x, y, sx, sy) in [
        (left, top, -1.0, -1.0),
        (right, top, 1.0, -1.0),
        (left, bottom, -1.0, 1.0),
        (right, bottom, 1.0, 1.0),
    ] {
        let arc = [15.0_f32, 35.0, 55.0, 75.0].map(|angle| {
            let (sin, cos) = angle.to_radians().sin_cos();
            at(x + sx * cos * radius, y + sy * sin * radius)
        });
        canvas.stroke(&arc, 2.0, theme::OUTLINE);
    }
}
