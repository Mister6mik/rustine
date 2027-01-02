//! Page de réglages : des groupes de lignes, des niveaux et un curseur, qui défilent.
//!
//! Un écran décrit ce qu'il montre. La page calcule les hauteurs selon la taille du texte,
//! dessine, et dit ce que le doigt a choisi.

use std::cmp::Ordering;

use appli::{
    canvas::{Canvas, Rect, WIDTH, at},
    icons::{self, Icon},
    text::{self, Style},
    theme::{self, Color, MARGIN},
    widgets::{self, Kind, Phase, SWITCH, TOUCH, Touch},
};

use crate::{
    bars, family,
    poster::{self, Poster},
};

/// Espace entre deux groupes, et sous le titre d'un groupe.
const GROUPS: f32 = 24.0;
const UNDER_HEADING: f32 = 8.0;
/// Espace au-dessus du premier élément.
const START: f32 = 8.0;
/// Hauteur minimale d'une ligne.
const ROW: f32 = 64.0;
/// Espace au-dessus et au-dessous du texte d'une ligne.
const PADDING: f32 = 10.0;
/// Largeur d'une liste, et de tout ce qui occupe la page.
const ROOM: f32 = WIDTH - 2.0 * MARGIN;
/// Côté de l'icône d'une ligne, et du signe qui l'ouvre.
const ICON: f32 = 24.0;
const OPEN: f32 = 20.0;
/// Côté du bouton pause d'une ligne.
const PLAY: f32 = 44.0;
/// Début du texte d'un avis, après son icône.
const NOTICE: f32 = 36.0;
/// Espace entre deux étapes.
const STEPS: f32 = 12.0;
/// Le doigt peut trembler d'autant sans faire défiler.
const SLACK: f32 = 8.0;
/// Piste d'un curseur, entre ses deux soleils.
const TRACK: (f32, f32) = (MARGIN + 36.0, ROOM - 76.0);

/// Ce qui précède le nom d'une ligne.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Lead {
    #[default]
    Nothing,
    Icon(Icon),
    /// Une icône sur sa couleur, et son côté.
    Tile(Icon, Color, f32),
    /// Un choix parmi plusieurs : la pastille marque celui qui est retenu.
    Choice(bool),
}

/// Ce qui termine une ligne.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum End {
    /// Un appui agit sur place.
    #[default]
    Nothing,
    /// Un appui ouvre un écran.
    Open,
    Switch(bool),
    /// Un appui met en pause, ou fait jouer si c'est faux.
    Pause(bool),
    /// La force du signal mobile, à lire.
    Signal(u8),
}

/// Une ligne d'une liste.
#[derive(Clone, Debug, PartialEq)]
pub struct Row<A> {
    pub lead: Lead,
    pub name: String,
    /// Multiplie la taille du nom, à la place du réglage du téléphone.
    pub exactly: Option<f32>,
    /// Sous le nom, son état. Peut être vide.
    pub detail: String,
    /// Mot à droite. Peut être vide.
    pub word: &'static str,
    pub end: End,
    /// La pastille, devant la fin : quelque chose attend derrière.
    pub dot: bool,
    /// Ce que fait un appui. Sans action, la ligne se lit seulement.
    pub action: Option<A>,
    /// Grisée : elle n'est pas disponible.
    pub dim: bool,
    /// Ce que fait l'interrupteur, si le reste de la ligne fait autre chose.
    pub switch: Option<A>,
    /// Lettres du nom à souligner : le début et le nombre.
    pub mark: Option<(usize, usize)>,
}

impl<A> Row<A> {
    pub fn new(name: impl Into<String>, detail: impl Into<String>, action: A) -> Self {
        Self {
            lead: Lead::Nothing,
            name: name.into(),
            exactly: None,
            detail: detail.into(),
            word: "",
            end: End::Nothing,
            action: Some(action),
            dot: false,
            dim: false,
            switch: None,
            mark: None,
        }
    }

    /// Une ligne à lire, qui ne répond pas au doigt.
    pub fn reading(name: impl Into<String>, detail: impl Into<String>) -> Self {
        Self {
            lead: Lead::Nothing,
            name: name.into(),
            exactly: None,
            detail: detail.into(),
            word: "",
            end: End::Nothing,
            action: None,
            dot: false,
            dim: false,
            switch: None,
            mark: None,
        }
    }

    /// Une icône posée sur une couleur, devant le nom.
    pub fn tile(mut self, icon: Icon, paper: Color, side: f32) -> Self {
        self.lead = Lead::Tile(icon, paper, side);
        self
    }

    pub fn dot(mut self, dot: bool) -> Self {
        self.dot = dot;
        self
    }

    pub fn icon(mut self, icon: Icon) -> Self {
        self.lead = Lead::Icon(icon);
        self
    }

    pub fn end(mut self, end: End) -> Self {
        self.end = end;
        self
    }
}

/// Un bouton en bas de la page.
#[derive(Clone, Debug, PartialEq)]
pub struct Button<A> {
    pub label: &'static str,
    pub icon: Option<Icon>,
    pub kind: Kind,
    pub action: A,
}

/// Une tuile : ce qu'elle ouvre, et où ça en est.
#[derive(Clone, Debug, PartialEq)]
pub struct Tile<A> {
    pub icon: Icon,
    pub paper: Color,
    pub name: String,
    pub detail: String,
    /// Quelque chose attend derrière.
    pub dot: bool,
    pub action: A,
}

/// Ce que montre un choix.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Sample {
    /// Les couleurs de jour, de nuit, ou les deux.
    Day,
    Night,
    Both,
    /// Du texte de cette taille.
    Letters(f32),
}

/// Un choix parmi plusieurs côte à côte.
#[derive(Clone, Debug, PartialEq)]
pub struct Choice<A> {
    pub sample: Sample,
    pub name: &'static str,
    pub chosen: bool,
    pub action: A,
}

/// Un élément de la page.
#[derive(Clone, Debug, PartialEq)]
pub enum Item<A> {
    /// Titre du groupe qui suit.
    Heading(String),
    /// Le même, avec un mot à toucher à droite.
    HeadingButton(String, &'static str, A),
    /// De quoi parle la page, par exemple le nom d'un réseau.
    Title(String),
    /// Étapes d'un travail en cours, et le numéro de celle où il en est.
    Steps(Vec<&'static str>, usize),
    Text(String, Color),
    /// Ce qui va se passer, ou ce qui l'empêche.
    Notice(Icon, String, String),
    /// L'affiche d'une version de Rustine, et ses nouveautés.
    Poster(Poster),
    News(Vec<String>),
    /// Un niveau à lire : son nom, son état et la couleur de cet état.
    Level(&'static str, String, Color, u8),
    /// Un curseur de luminosité.
    Slider(Gauge, u8),
    Rows(Vec<Row<A>>),
    /// Des tuiles, deux par ligne.
    Tiles(Vec<Tile<A>>),
    /// Des choix qui se montrent, côte à côte.
    Choices(Vec<Choice<A>>),
    /// Un ou deux boutons, en bas de l'écran s'il reste de la place.
    Buttons(Vec<Button<A>>),
}

/// Ce que règle un curseur.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Gauge {
    Brightness,
    Volume,
}

impl Gauge {
    pub fn name(self) -> &'static str {
        match self {
            Self::Brightness => "Luminosité",
            Self::Volume => "Volume",
        }
    }

    /// À gauche, puis à droite du curseur.
    fn icons(self) -> (Icon, Icon) {
        match self {
            Self::Brightness => (icons::SUN, icons::SUN),
            Self::Volume => (icons::MUTE, icons::SOUND),
        }
    }
}

/// Ce que le doigt a fait.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Hit<A> {
    Chosen(A),
    /// Valeur du curseur, de 0 à 1.
    Slid(Gauge, f32),
    /// Le doigt a quitté ce curseur.
    Released(Gauge),
}

/// Ce qui répond au doigt, à sa place dans la page.
#[derive(Clone, Copy, Debug)]
enum Zone<A> {
    Action(A),
    /// Un bouton qui ne sert pas pour l'instant.
    Nothing,
    Slider(Gauge),
}

/// Doigt posé sur la page.
#[derive(Clone, Copy, Debug)]
struct Drag {
    finger: usize,
    /// Hauteur du doigt et défilement au départ.
    start: f32,
    offset: f32,
    /// Zone sous le doigt.
    zone: Option<usize>,
    /// Le doigt fait défiler : il ne choisira rien.
    moved: bool,
}

/// Une page et son défilement.
#[derive(Debug)]
pub struct Page<A> {
    items: Vec<Item<A>>,
    /// Zones à toucher, en comptant depuis le haut de la page.
    zones: Vec<(Rect, Zone<A>)>,
    /// Hauteur de tous les éléments.
    content: f32,
    /// Bande de l'écran où la page se montre.
    view: (f32, f32),
    offset: f32,
    drag: Option<Drag>,
    changed: bool,
}

impl<A> Default for Page<A> {
    fn default() -> Self {
        Self {
            items: Vec::new(),
            zones: Vec::new(),
            content: 0.0,
            view: (0.0, 0.0),
            offset: 0.0,
            drag: None,
            changed: true,
        }
    }
}

impl<A: Clone + PartialEq> Page<A> {
    /// Oublie les doigts posés.
    pub fn release(&mut self) {
        self.changed |= self.drag.take().is_some();
    }

    /// Vrai si la page est à redessiner.
    pub fn has_changed(&self) -> bool {
        self.changed
    }

    /// Remplace le contenu. Le défilement est gardé.
    pub fn set(&mut self, items: Vec<Item<A>>) {
        if items != self.items {
            self.items = items;
            self.changed = true;
        }
    }

    /// Hauteur nécessaire pour tout montrer.
    pub fn height(&mut self, canvas: &mut Canvas) -> f32 {
        let view = std::mem::take(&mut self.view);
        self.place(canvas);
        self.view = view;
        self.content
    }

    /// Vrai si tout ne tient pas à l'écran.
    pub fn scrolls(&self) -> bool {
        self.most() > 0.0
    }

    /// Défilement le plus grand.
    fn most(&self) -> f32 {
        (self.content - (self.view.1 - self.view.0)).max(0.0)
    }

    pub fn touch(&mut self, touch: Touch) -> Option<Hit<A>> {
        match (touch.phase, self.drag) {
            (Phase::Down, None) if (self.view.0..self.view.1).contains(&touch.at.y) => {
                let inside = at(touch.at.x, touch.at.y - self.view.0 + self.offset);
                let zone = self.zones.iter().position(|(r, _)| r.contains(inside));
                self.drag = Some(Drag {
                    finger: touch.finger,
                    start: touch.at.y,
                    offset: self.offset,
                    zone,
                    moved: false,
                });
                self.changed = true;
                self.slid(touch)
            }
            (Phase::Move, Some(mut drag)) if drag.finger == touch.finger => {
                if let Some(hit) = self.slid(touch) {
                    return Some(hit);
                }
                let distance = touch.at.y - drag.start;
                if !drag.moved && distance.abs() > SLACK {
                    drag.moved = true;
                    self.changed = true;
                }
                self.drag = Some(drag);
                let offset = (drag.offset - distance).clamp(0.0, self.most());
                if drag.moved && (offset - self.offset).abs() > 0.1 {
                    self.offset = offset;
                    self.changed = true;
                }
                None
            }
            (Phase::Up, Some(drag)) if drag.finger == touch.finger => {
                self.drag = None;
                self.changed = true;
                match &self.zones.get(drag.zone?)?.1 {
                    Zone::Slider(gauge) => Some(Hit::Released(*gauge)),
                    Zone::Nothing => None,
                    Zone::Action(_) if drag.moved => None,
                    Zone::Action(action) => Some(Hit::Chosen(action.clone())),
                }
            }
            _ => None,
        }
    }

    /// Valeur du curseur, si c'est lui que le doigt tient.
    fn slid(&self, touch: Touch) -> Option<Hit<A>> {
        let (_, zone) = self.zones.get(self.drag?.zone?)?;
        let track = Rect::new(TRACK.0, 0.0, TRACK.1, 0.0);
        let Zone::Slider(gauge) = zone else {
            return None;
        };
        Some(Hit::Slid(*gauge, widgets::slider_value(track, touch.at.x)))
    }

    /// Dessine la page entre `top` et `bottom` si elle a changé, ou si `full`.
    pub fn draw(&mut self, canvas: &mut Canvas, (top, bottom): (f32, f32), full: bool) {
        if !std::mem::take(&mut self.changed) && !full {
            return;
        }
        self.view = (top, bottom);
        self.place(canvas);
        self.offset = self.offset.min(self.most());
        let pressed = self.drag.filter(|drag| !drag.moved).and_then(|d| d.zone);
        let shift = top - self.offset;
        canvas.clipped(top, bottom, |canvas| {
            canvas.fill(Rect::new(0.0, top, WIDTH, bottom - top), theme::BACKGROUND);
            let mut zones = self.zones.iter().enumerate().map(|(index, (rect, _))| {
                let rect = Rect::new(rect.x, rect.y + shift, rect.w, rect.h);
                (rect, pressed == Some(index))
            });
            let mut y = START + shift;
            for item in &self.items {
                y += draw_item(canvas, item, y, &mut zones) + space_after(item);
            }
        });
    }

    /// Calcule la place de ce qui se touche, et la hauteur du tout.
    fn place(&mut self, canvas: &mut Canvas) {
        self.zones.clear();
        let mut y = START;
        for item in &self.items {
            let mut height = height(canvas, item);
            match item {
                Item::Rows(rows) => {
                    let mut top = y;
                    for row in rows {
                        let height = row_height(canvas, row);
                        // D'abord l'interrupteur : il est posé sur la ligne.
                        if let Some(action) = &row.switch {
                            let width = SWITCH.0 + 2.0 * MARGIN;
                            let left = WIDTH - MARGIN - width;
                            let place = Rect::new(left, top, width, height);
                            self.zones.push((place, Zone::Action(action.clone())));
                        }
                        if let Some(action) = &row.action {
                            let place = Rect::new(MARGIN, top, ROOM, height);
                            self.zones.push((place, Zone::Action(action.clone())));
                        }
                        top += height;
                    }
                }
                Item::Tiles(tiles) => {
                    let places = tile_places(canvas, tiles.len(), y);
                    let actions = tiles.iter().map(|t| Zone::Action(t.action.clone()));
                    self.zones.extend(places.into_iter().zip(actions));
                }
                Item::Choices(choices) => {
                    let places = choice_places(choices.len(), y, height);
                    let actions = choices.iter().map(|c| Zone::Action(c.action.clone()));
                    self.zones.extend(places.into_iter().zip(actions));
                }
                Item::HeadingButton(_, label, action) => {
                    let width = canvas.measure(text::LABEL, label) + 24.0;
                    let left = WIDTH - MARGIN - width + 12.0;
                    let place = Rect::new(left, y, width, TOUCH);
                    self.zones.push((place, Zone::Action(action.clone())));
                }
                Item::Slider(gauge, _) => {
                    let place = Rect::new(0.0, y + height - TOUCH, WIDTH, TOUCH);
                    self.zones.push((place, Zone::Slider(*gauge)));
                }
                Item::Buttons(buttons) => {
                    // Sous le pouce, s'il reste de la place.
                    let low = self.view.1 - self.view.0 - MARGIN - TOUCH;
                    let top = y.max(low);
                    height += top - y;
                    let places = match buttons.len() {
                        2 => widgets::pair(top).to_vec(),
                        _ => vec![Rect::new(MARGIN, top, ROOM, TOUCH)],
                    };
                    let actions = buttons.iter().map(|b| match b.kind {
                        Kind::Disabled => Zone::Nothing,
                        _ => Zone::Action(b.action.clone()),
                    });
                    self.zones.extend(places.into_iter().zip(actions));
                }
                _ => {}
            }
            y += height + space_after(item);
        }
        self.content = y - GROUPS + MARGIN;
    }
}

fn space_after<A>(item: &Item<A>) -> f32 {
    match item {
        Item::Heading(_) => UNDER_HEADING,
        Item::HeadingButton(..) => 0.0,
        _ => GROUPS,
    }
}

fn height<A>(canvas: &mut Canvas, item: &Item<A>) -> f32 {
    match item {
        Item::Heading(_) => canvas.line(text::DETAIL),
        Item::Title(title) => lines(canvas, text::LABEL, title, ROOM),
        Item::Steps(steps, _) => {
            let line = canvas.line(text::BODY) + STEPS;
            steps.iter().map(|_| line).sum::<f32>() - STEPS
        }
        Item::Text(content, _) => lines(canvas, text::BODY, content, ROOM),
        Item::Notice(_, title, detail) => notice(canvas, title, detail).0,
        Item::Poster(_) => poster::HEIGHT,
        Item::News(news) => {
            let title = canvas.line(text::LABEL) + UNDER_HEADING;
            title + poster::news(canvas, at(MARGIN, 0.0), news, None)
        }
        Item::Level(name, state, ..) => words_height(canvas, name, state) + 8.0 + 8.0,
        Item::Slider(gauge, percent) => {
            words_height(canvas, gauge.name(), &percentage(*percent)) + TOUCH - 8.0
        }
        Item::Rows(rows) => rows.iter().map(|row| row_height(canvas, row)).sum(),
        Item::Tiles(tiles) => {
            let places = tile_places(canvas, tiles.len(), 0.0);
            places.last().map_or(0.0, |place| place.y + place.h)
        }
        Item::Choices(choices) => {
            let name = canvas.line(text::BODY_STRONG);
            choices.first().map_or(0.0, |c| sample_height(c.sample)) + 6.0 + name
        }
        Item::Buttons(_) | Item::HeadingButton(..) => TOUCH,
    }
}

/// Espace entre deux tuiles, ou deux choix.
const BETWEEN: f32 = 12.0;
/// Côté de l'icône d'une tuile, et espace autour de son contenu.
const TILE_ICON: f32 = 36.0;
const TILE_INSET: f32 = 12.0;

/// Places de `count` tuiles, dont la première est à `top`.
fn tile_places(canvas: &Canvas, count: usize, top: f32) -> Vec<Rect> {
    let words = canvas.line(text::LABEL) + canvas.line(text::DETAIL);
    let height = TILE_ICON + 2.0 * TILE_INSET + 8.0 + words;
    let width = (ROOM - BETWEEN) / 2.0;
    let mut y = top;
    let mut places = Vec::new();
    for index in 0..count {
        let x = if index % 2 == 0 { 0.0 } else { width + BETWEEN };
        places.push(Rect::new(MARGIN + x, y, width, height));
        if index % 2 == 1 {
            y += height + BETWEEN;
        }
    }
    places
}

/// Places de `count` choix côte à côte.
fn choice_places(count: usize, top: f32, height: f32) -> Vec<Rect> {
    let count = f32::from(u8::try_from(count).unwrap_or(u8::MAX).max(1));
    let width = (ROOM - BETWEEN * (count - 1.0)) / count;
    let mut x = MARGIN;
    let mut places = Vec::new();
    while x + width <= WIDTH - MARGIN + 0.5 {
        places.push(Rect::new(x, top, width, height));
        x += width + BETWEEN;
    }
    places
}

const fn sample_height(sample: Sample) -> f32 {
    match sample {
        Sample::Letters(_) => 80.0,
        _ => 92.0,
    }
}

fn draw_tile<A>(canvas: &mut Canvas, tile: &Tile<A>, place: Rect, pressed: bool) {
    let (paper, ink, soft) = if pressed {
        (theme::TEXT, theme::BACKGROUND, theme::BACKGROUND)
    } else {
        (theme::SURFACE, theme::TEXT, theme::TEXT_SOFT)
    };
    canvas.rounded(place, theme::RADIUS, paper);
    let inner = place.inset(TILE_INSET);
    let icon = Rect::new(inner.x, inner.y, TILE_ICON, TILE_ICON);
    family::tile(canvas, icon, &tile.icon, tile.paper);
    if tile.dot {
        canvas.disc(
            at(inner.x + inner.w - 6.0, inner.y + 6.0),
            5.0,
            theme::PATCH,
        );
    }
    let (name, detail) = (canvas.line(text::LABEL), canvas.line(text::DETAIL));
    let bottom = inner.y + inner.h;
    let style = canvas.fitted(text::LABEL, &tile.name, inner.w);
    canvas.text(at(inner.x, bottom - detail - name), style, ink, &tile.name);
    let style = canvas.fitted(text::DETAIL, &tile.detail, inner.w);
    canvas.text(at(inner.x, bottom - detail), style, soft, &tile.detail);
}

fn draw_choice<A>(canvas: &mut Canvas, choice: &Choice<A>, place: Rect, pressed: bool) {
    let height = sample_height(choice.sample);
    let card = Rect::new(place.x, place.y, place.w, height);
    let border = if choice.chosen || pressed {
        theme::TEXT
    } else {
        theme::OUTLINE
    };
    canvas.rounded(card, theme::RADIUS, border);
    let inside = card.inset(2.0);
    let radius = theme::RADIUS - 2.0;
    let exact = |color: Color, day| Color::Exact(color.rgb(day));
    let number = text::LABEL.exactly(22.0 / 18.0);
    let side = |canvas: &mut Canvas, rect: Rect, day| {
        let style = Style {
            face: text::TITLE.face,
            ..number
        };
        canvas.centered(rect, style, exact(theme::TEXT, day), "16");
    };
    let half = Rect {
        w: inside.w / 2.0,
        ..inside
    };
    let other = Rect {
        x: inside.x + half.w,
        ..half
    };
    match choice.sample {
        Sample::Day | Sample::Night => {
            let day = choice.sample == Sample::Day;
            canvas.rounded(inside, radius, exact(theme::BACKGROUND, day));
            side(canvas, inside, day);
        }
        Sample::Both => {
            canvas.rounded(inside, radius, exact(theme::BACKGROUND, true));
            canvas.rounded(other, radius, exact(theme::BACKGROUND, false));
            let seam = Rect { w: radius, ..other };
            canvas.fill(seam, exact(theme::BACKGROUND, false));
            side(canvas, half, true);
            side(canvas, other, false);
        }
        Sample::Letters(factor) => {
            canvas.rounded(inside, radius, theme::BACKGROUND);
            canvas.centered(inside, text::LABEL.exactly(factor), theme::TEXT, "Aa");
        }
    }
    if choice.chosen {
        family::dot(canvas, card.inset(1.0), theme::BACKGROUND);
    }
    let style = canvas.fitted(text::BODY_STRONG, choice.name, place.w);
    let line = canvas.line(text::BODY_STRONG);
    let under = Rect::new(place.x, place.y + height + 6.0, place.w, line);
    canvas.centered(under, style, theme::TEXT, choice.name);
}

/// Hauteur d'un avis, puis celle de son titre.
fn notice(canvas: &mut Canvas, title: &str, detail: &str) -> (f32, f32) {
    let title = lines(canvas, text::LABEL, title, ROOM - NOTICE);
    let detail = lines(canvas, text::DETAIL, detail, ROOM - NOTICE);
    (title + detail, title)
}

fn percentage(percent: u8) -> String {
    format!("{percent} %")
}

fn lines(canvas: &mut Canvas, style: Style, text: &str, room: f32) -> f32 {
    let line = canvas.line(style);
    canvas.wrap(style, text, room).iter().map(|_| line).sum()
}

/// Vrai si un nom et son état tiennent sur la même ligne.
fn same_line(canvas: &mut Canvas, name: &str, state: &str) -> bool {
    canvas.measure(text::LABEL, name) + 16.0 + canvas.measure(text::DETAIL, state) <= ROOM
}

fn words_height(canvas: &mut Canvas, name: &str, state: &str) -> f32 {
    let under = if same_line(canvas, name, state) {
        0.0
    } else {
        lines(canvas, text::DETAIL, state, ROOM)
    };
    canvas.line(text::LABEL) + under
}

/// Un nom à gauche, son état à droite, ou dessous s'il n'y a pas la place.
fn draw_words(canvas: &mut Canvas, y: f32, name: &str, state: &str, color: Color) {
    canvas.text(at(MARGIN, y), text::LABEL, theme::TEXT, name);
    let line = canvas.line(text::LABEL);
    if same_line(canvas, name, state) {
        let x = WIDTH - MARGIN - canvas.measure(text::DETAIL, state);
        let top = y + (line - canvas.line(text::DETAIL)) / 2.0 + 1.0;
        canvas.text(at(x, top), text::DETAIL, color, state);
    } else {
        canvas.paragraph(at(MARGIN, y + line), text::DETAIL, color, state, ROOM);
    }
}

fn name_style<A>(row: &Row<A>) -> Style {
    let exactly = |factor| text::LABEL.exactly(factor);
    row.exactly.map_or(text::LABEL, exactly)
}

/// Début et largeur du texte d'une ligne.
fn text_span<A>(canvas: &mut Canvas, row: &Row<A>) -> (f32, f32) {
    let left = 2.0 * MARGIN
        + match row.lead {
            Lead::Nothing => 0.0,
            Lead::Icon(_) => ICON + MARGIN,
            Lead::Tile(_, _, side) => side + 8.0,
            Lead::Choice(_) => 22.0,
        };
    let mut right = WIDTH - 2.0 * MARGIN;
    right -= match row.end {
        End::Nothing => 0.0,
        End::Open => OPEN + 12.0,
        End::Switch(_) => SWITCH.0 + 12.0,
        End::Pause(_) => PLAY + 12.0,
        End::Signal(_) => ICON + 12.0,
    };
    if row.dot {
        right -= 22.0;
    }
    if !row.word.is_empty() {
        right -= canvas.measure(text::DETAIL, row.word) + 12.0;
    }
    (left, right - left)
}

fn row_height<A>(canvas: &mut Canvas, row: &Row<A>) -> f32 {
    let (_, room) = text_span(canvas, row);
    let mut height = lines(canvas, name_style(row), &row.name, room);
    if !row.detail.is_empty() {
        height += lines(canvas, text::DETAIL, &row.detail, room);
    }
    let tile = match row.lead {
        Lead::Tile(_, _, side) => side + 24.0,
        _ => 0.0,
    };
    (height + 2.0 * PADDING).max(ROW).max(tile)
}

/// Dessine un élément dont le haut est à `y`, et renvoie sa hauteur. `zones` donne dans
/// l'ordre la place de ce qui se touche, et si c'est pressé.
fn draw_item<A>(
    canvas: &mut Canvas,
    item: &Item<A>,
    y: f32,
    zones: &mut impl Iterator<Item = (Rect, bool)>,
) -> f32 {
    let height = height(canvas, item);
    match item {
        Item::Heading(title) => {
            canvas.text(at(MARGIN, y), text::DETAIL, theme::TEXT_SOFT, title);
        }
        Item::HeadingButton(title, label, _) => {
            let top = y + (TOUCH - canvas.line(text::DETAIL)) / 2.0;
            canvas.text(at(MARGIN, top), text::DETAIL, theme::TEXT_SOFT, title);
            if let Some((place, pressed)) = zones.next() {
                let ink = if pressed {
                    canvas.rounded(place, theme::RADIUS, theme::TEXT);
                    theme::BACKGROUND
                } else {
                    theme::TEXT
                };
                canvas.centered(place, text::LABEL, ink, label);
            }
        }
        Item::Title(title) => {
            canvas.paragraph(at(MARGIN, y), text::LABEL, theme::TEXT, title, ROOM);
        }
        Item::Steps(steps, current) => draw_steps(canvas, y, steps, *current),
        Item::Text(content, color) => {
            canvas.paragraph(at(MARGIN, y), text::BODY, *color, content, ROOM);
        }
        Item::Notice(icon, title, detail) => {
            let (_, under) = notice(canvas, title, detail);
            let corner = at(MARGIN, y + (height - ICON) / 2.0);
            icons::draw(canvas, icon, corner, ICON, theme::TEXT);
            let (x, room) = (MARGIN + NOTICE, ROOM - NOTICE);
            canvas.paragraph(at(x, y), text::LABEL, theme::TEXT, title, room);
            let place = at(x, y + under);
            canvas.paragraph(place, text::DETAIL, theme::TEXT_SOFT, detail, room);
        }
        Item::Poster(poster) => poster.draw(canvas, at(MARGIN, y)),
        Item::News(news) => {
            canvas.text(at(MARGIN, y), text::LABEL, theme::TEXT, "Nouveau");
            let top = y + canvas.line(text::LABEL) + UNDER_HEADING;
            poster::news(canvas, at(MARGIN, top), news, Some(theme::TEXT));
        }
        Item::Level(name, state, color, percent) => {
            draw_words(canvas, y, name, state, *color);
            let track = Rect::new(MARGIN, y + height - 8.0, ROOM, 8.0);
            widgets::level(canvas, track, *percent);
        }
        Item::Slider(gauge, percent) => {
            let state = percentage(*percent);
            draw_words(canvas, y, gauge.name(), &state, theme::TEXT_SOFT);
            zones.next();
            let middle = y + height - TOUCH / 2.0;
            let (small, big) = (
                at(MARGIN, middle - 10.0),
                at(WIDTH - MARGIN - 28.0, middle - 14.0),
            );
            let (less, more) = gauge.icons();
            icons::draw(canvas, &less, small, 20.0, theme::TEXT);
            icons::draw(canvas, &more, big, 28.0, theme::TEXT);
            let track = Rect::new(TRACK.0, middle - 6.0, TRACK.1, 12.0);
            widgets::slider(canvas, track, *percent);
        }
        Item::Rows(rows) => {
            let paper = Rect::new(MARGIN, y, ROOM, height);
            canvas.rounded(paper, theme::RADIUS, theme::SURFACE);
            let mut top = y;
            for (index, row) in rows.iter().enumerate() {
                if row.switch.is_some() {
                    zones.next();
                }
                let pressed = row.action.is_some() && zones.next().is_some_and(|(_, held)| held);
                if index > 0 && !pressed {
                    canvas.fill(Rect::new(MARGIN, top, ROOM, 1.0), theme::LINE);
                }
                top += draw_row(canvas, row, top, pressed);
            }
        }
        Item::Tiles(tiles) => {
            for (tile, (place, pressed)) in tiles.iter().zip(zones.by_ref()) {
                draw_tile(canvas, tile, place, pressed);
            }
        }
        Item::Choices(choices) => {
            for (choice, (place, pressed)) in choices.iter().zip(zones.by_ref()) {
                draw_choice(canvas, choice, place, pressed);
            }
        }
        Item::Buttons(buttons) => {
            for (button, (place, pressed)) in buttons.iter().zip(zones) {
                let (label, icon) = (button.label, button.icon.clone());
                let pressed = pressed && button.kind != Kind::Disabled;
                widgets::button(canvas, place, button.kind, icon, label, pressed);
            }
        }
    }
    height
}

/// Le bouton pause d'une ligne, ou celui qui la fait jouer.
fn draw_play(canvas: &mut Canvas, left: f32, middle: f32, playing: bool) {
    let center = at(left + PLAY / 2.0, middle);
    canvas.disc(center, PLAY / 2.0, theme::SURFACE_HIGH);
    let icon = if playing { icons::PAUSE } else { icons::PLAY };
    let corner = at(center.x - ICON / 2.0, center.y - ICON / 2.0);
    icons::draw(canvas, &icon, corner, ICON, theme::TEXT);
}

/// Chaque étape et son disque : plein si elle est faite, pastille si elle est en cours.
fn draw_steps(canvas: &mut Canvas, mut y: f32, steps: &[&str], current: usize) {
    let line = canvas.line(text::BODY);
    for (index, step) in steps.iter().enumerate() {
        let center = at(MARGIN + 10.0, y + line / 2.0);
        let bold = Style {
            face: text::LABEL.face,
            ..text::BODY
        };
        let (style, ink, disc) = match index.cmp(&current) {
            Ordering::Less => (text::BODY, theme::TEXT, theme::TEXT),
            Ordering::Equal => (bold, theme::TEXT, theme::PATCH),
            Ordering::Greater => (text::BODY, theme::TEXT_SOFT, theme::OUTLINE),
        };
        canvas.disc(center, 10.0, disc);
        if index > current {
            canvas.disc(center, 8.0, theme::BACKGROUND);
        }
        let style = canvas.fitted(style, step, ROOM - 32.0);
        canvas.text(at(MARGIN + 32.0, y), style, ink, step);
        y += line + STEPS;
    }
}

fn draw_row<A>(canvas: &mut Canvas, row: &Row<A>, top: f32, pressed: bool) -> f32 {
    let height = row_height(canvas, row);
    let (ink, soft) = match (pressed, row.dim) {
        (true, _) => (theme::BACKGROUND, theme::BACKGROUND),
        (false, false) => (theme::TEXT, theme::TEXT_SOFT),
        (false, true) => (theme::TEXT_SOFT, theme::TEXT_SOFT),
    };
    if pressed {
        canvas.rounded(
            Rect::new(MARGIN, top, ROOM, height),
            theme::RADIUS,
            theme::TEXT,
        );
    }
    let middle = top + height / 2.0;
    match &row.lead {
        Lead::Icon(icon) => {
            let corner = at(2.0 * MARGIN, middle - ICON / 2.0);
            icons::draw(canvas, icon, corner, ICON, ink);
        }
        Lead::Tile(icon, paper, side) => {
            let place = Rect::new(2.0 * MARGIN - 4.0, middle - side / 2.0, *side, *side);
            family::tile(canvas, place, icon, *paper);
        }
        Lead::Choice(true) => canvas.disc(at(2.0 * MARGIN + 5.0, middle), 5.0, theme::PATCH),
        Lead::Choice(false) | Lead::Nothing => {}
    }

    let (left, room) = text_span(canvas, row);
    let style = name_style(row);
    let name = canvas.wrap(style, &row.name, room);
    let detail = if row.detail.is_empty() {
        Vec::new()
    } else {
        canvas.wrap(text::DETAIL, &row.detail, room)
    };
    let (line, small) = (canvas.line(style), canvas.line(text::DETAIL));
    let words: f32 = name
        .iter()
        .map(|_| line)
        .chain(detail.iter().map(|_| small))
        .sum();
    let mut y = middle - words / 2.0;
    if let (Some((start, count)), [only]) = (row.mark, name.as_slice()) {
        let before: String = only.chars().take(start).collect();
        let marked: String = only.chars().skip(start).take(count).collect();
        let x = left + canvas.measure(style, &before);
        let width = canvas.measure(style, &marked);
        let thread = Rect::new(x, y + line - 3.0, width, 2.0);
        canvas.fill(thread, ink);
    }
    for text in &name {
        canvas.text(at(left, y), style, ink, text);
        y += line;
    }
    for text in &detail {
        canvas.text(at(left, y), text::DETAIL, soft, text);
        y += small;
    }

    let mut right = WIDTH - 2.0 * MARGIN;
    match row.end {
        End::Nothing => {}
        End::Open => {
            right -= OPEN;
            icons::draw(
                canvas,
                &icons::OPEN,
                at(right, middle - OPEN / 2.0),
                OPEN,
                soft,
            );
            right -= 12.0;
        }
        End::Switch(on) => {
            right -= SWITCH.0;
            widgets::switch(canvas, at(right, middle - SWITCH.1 / 2.0), on);
            right -= 12.0;
        }
        End::Signal(level) => {
            right -= ICON;
            let corner = (right, middle - ICON / 2.0);
            bars::signal(canvas, corner, ICON, Some(level), theme::TEXT, soft);
            right -= 12.0;
        }
        End::Pause(playing) => {
            right -= PLAY;
            draw_play(canvas, right, middle, playing);
            right -= 12.0;
        }
    }
    if row.dot {
        canvas.disc(at(right - 5.0, middle), 5.0, theme::PATCH);
        right -= 22.0;
    }
    if !row.word.is_empty() {
        let x = right - canvas.measure(text::DETAIL, row.word);
        canvas.text(at(x, middle - small / 2.0), text::DETAIL, soft, row.word);
    }
    height
}

#[cfg(test)]
mod tests {
    use appli::theme::{Look, Size};

    use super::*;

    const VIEW: (f32, f32) = (88.0, 780.0);

    fn touch(page: &mut Page<usize>, phase: Phase, x: f32, y: f32) -> Option<Hit<usize>> {
        page.touch(Touch {
            finger: 0,
            phase,
            at: at(x, y),
        })
    }

    fn page(rows: usize) -> Page<usize> {
        let row = |index: usize| Row::new(format!("Ligne {index}"), "Son état", index);
        let mut page = Page::default();
        page.set(vec![
            Item::Slider(Gauge::Brightness, 50),
            Item::Rows((0..rows).map(row).collect()),
            Item::Buttons(vec![Button {
                label: "Fin",
                icon: None,
                kind: Kind::Secondary,
                action: 99,
            }]),
        ]);
        page
    }

    #[test]
    fn rows_and_buttons_answer_where_they_are_drawn() -> Result<(), &'static str> {
        let mut canvas = Canvas::new(720, 1560)?;
        let mut page = page(2);
        page.draw(&mut canvas, VIEW, true);
        // Le curseur occupe 64, puis 24 d'espace.
        let second = VIEW.0 + START + 64.0 + GROUPS + 1.5 * ROW;
        assert_eq!(touch(&mut page, Phase::Down, 100.0, second), None);
        page.draw(&mut canvas, VIEW, false);
        let paper = canvas.pixel(300.0, second);
        assert_eq!(paper, Some(theme::TEXT.rgb(false)), "ligne pressée");
        assert_eq!(
            touch(&mut page, Phase::Up, 100.0, second),
            Some(Hit::Chosen(1))
        );
        // Le bouton est en bas de l'écran.
        touch(&mut page, Phase::Down, 180.0, 740.0);
        assert_eq!(
            touch(&mut page, Phase::Up, 180.0, 740.0),
            Some(Hit::Chosen(99))
        );
        // Rien à faire défiler.
        touch(&mut page, Phase::Down, 180.0, 400.0);
        touch(&mut page, Phase::Move, 180.0, 100.0);
        assert!(page.offset.abs() < 0.01);
        Ok(())
    }

    #[test]
    fn the_slider_follows_the_finger_without_scrolling() -> Result<(), &'static str> {
        let mut canvas = Canvas::new(720, 1560)?;
        let mut page = page(20);
        page.draw(&mut canvas, VIEW, true);
        let hit = touch(&mut page, Phase::Down, 340.0, VIEW.0 + 50.0);
        assert_eq!(hit, Some(Hit::Slid(Gauge::Brightness, 1.0)));
        let hit = touch(&mut page, Phase::Move, 2.0, 600.0);
        assert_eq!(hit, Some(Hit::Slid(Gauge::Brightness, 0.0)));
        let hit = touch(&mut page, Phase::Up, 2.0, 600.0);
        assert_eq!(hit, Some(Hit::Released(Gauge::Brightness)));
        assert!(page.offset.abs() < 0.01);
        Ok(())
    }

    #[test]
    fn a_long_page_scrolls_to_its_end_and_chooses_nothing() -> Result<(), &'static str> {
        let mut canvas = Canvas::new(720, 1560)?;
        canvas.set_look(Look {
            day: true,
            size: Size::Largest,
        });
        let mut page = page(20);
        page.draw(&mut canvas, VIEW, true);
        touch(&mut page, Phase::Down, 100.0, 500.0);
        touch(&mut page, Phase::Move, 100.0, -9000.0);
        assert_eq!(touch(&mut page, Phase::Up, 100.0, -9000.0), None);
        assert!((page.offset - page.most()).abs() < 0.01 && page.offset > 500.0);
        page.draw(&mut canvas, VIEW, false);
        // Le bouton suit la dernière ligne, tout en bas.
        touch(&mut page, Phase::Down, 180.0, 740.0);
        assert_eq!(
            touch(&mut page, Phase::Up, 180.0, 740.0),
            Some(Hit::Chosen(99))
        );
        Ok(())
    }
}
