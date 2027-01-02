//! Toile : les cinq primitives du design system, dessinées dans une image en mémoire.
//!
//! Les positions sont en unités logiques : l'écran du Wiko en fait 360 par 780, et une
//! unité y vaut 2 pixels.

// Les conversions entre positions et pixels sont partout ici. `as` sature sur un
// flottant trop grand ou invalide, et chaque accès à l'image est vérifié ensuite.
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    clippy::cast_sign_loss
)]

use std::{collections::HashMap, ops::Range};

use crate::{
    emoji::{Emojis, Piece},
    text::{Fonts, Style},
    theme::{Color, Look, Rgb},
};

/// Largeur de l'écran en unités logiques.
pub const WIDTH: f32 = 360.0;

/// Place d'un émoji, son côté, et sa hauteur au-dessus de la ligne de base, en fraction de la
/// taille des lettres.
const EMOJI: (f32, f32, f32) = (1.3, 1.2, 0.98);

/// Un point, en unités logiques.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Point {
    /// Vers la droite.
    pub x: f32,
    /// Vers le bas.
    pub y: f32,
}

/// Raccourci pour écrire un point.
#[must_use]
pub const fn at(x: f32, y: f32) -> Point {
    Point { x, y }
}

/// Un rectangle, en unités logiques.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    /// Bord gauche.
    pub x: f32,
    /// Bord haut.
    pub y: f32,
    /// Largeur.
    pub w: f32,
    /// Hauteur.
    pub h: f32,
}

impl Rect {
    /// Coin haut gauche, largeur et hauteur.
    #[must_use]
    pub const fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }

    /// Vrai si le point est dedans.
    #[must_use]
    pub fn contains(self, point: Point) -> bool {
        (self.x..self.x + self.w).contains(&point.x) && (self.y..self.y + self.h).contains(&point.y)
    }

    /// Rétrécit de `margin` de chaque côté (agrandit si négatif).
    #[must_use]
    pub fn inset(self, margin: f32) -> Self {
        Self::new(
            self.x + margin,
            self.y + margin,
            self.w - 2.0 * margin,
            self.h - 2.0 * margin,
        )
    }

    /// Son centre.
    #[must_use]
    pub fn center(self) -> Point {
        at(self.x + self.w / 2.0, self.y + self.h / 2.0)
    }
}

/// L'image en cours de dessin.
pub struct Canvas {
    width: usize,
    height: usize,
    /// Pixels par unité logique.
    scale: f32,
    pixels: Vec<Rgb>,
    /// Lignes où il est permis de dessiner.
    clip: Range<usize>,
    /// Lignes modifiées depuis le dernier envoi à l'écran.
    dirty: Range<usize>,
    fonts: Fonts,
    emojis: Emojis,
    /// Formes déjà calculées, par nom et par taille en pixels.
    stamps: HashMap<(String, usize), Vec<u8>>,
    look: Look,
}

/// Une image réduite, voir [`Canvas::reduced`].
#[derive(Clone, Debug)]
pub struct Picture {
    width: usize,
    pixels: Vec<Rgb>,
}

impl Picture {
    /// Le milieu d'une image large de `width` pixels, ramené à un carré de `side` pixels. `None`
    /// si l'image est vide, ou n'a pas des lignes entières.
    #[must_use]
    pub fn square(pixels: &[Rgb], width: usize, side: usize) -> Option<Self> {
        let height = pixels.len().checked_div(width)?;
        if height == 0 || side == 0 || height * width != pixels.len() {
            return None;
        }
        let edge = width.min(height);
        let (left, top) = ((width - edge) / 2, (height - edge) / 2);
        let cell = |n: usize| n * edge / side..((n + 1) * edge / side).max(n * edge / side + 1);
        let mut small = Vec::with_capacity(side * side);
        for rows in (0..side).map(cell) {
            for columns in (0..side).map(cell) {
                let (mut sum, mut count) = ([0_usize; 3], 0);
                for row in rows.clone() {
                    let start = (top + row) * width + left;
                    let line = pixels.get(start + columns.start..start + columns.end);
                    for pixel in line.unwrap_or_default() {
                        for (sum, value) in sum.iter_mut().zip(pixel) {
                            *sum += usize::from(*value);
                        }
                        count += 1;
                    }
                }
                small.push(sum.map(|sum| (sum / count.max(1)) as u8));
            }
        }
        Some(Self {
            width: side,
            pixels: small,
        })
    }
}

impl Canvas {
    /// Toile de cette taille, en pixels.
    ///
    /// # Errors
    ///
    /// Si une police est illisible.
    pub fn new(width: usize, height: usize) -> Result<Self, &'static str> {
        Ok(Self {
            width,
            height,
            scale: width as f32 / WIDTH,
            pixels: vec![[0; 3]; width * height],
            clip: 0..height,
            dirty: 0..height,
            fonts: Fonts::load()?,
            emojis: Emojis::default(),
            stamps: HashMap::new(),
            look: Look::default(),
        })
    }

    /// Aspect demandé par le téléphone.
    #[must_use]
    pub fn look(&self) -> Look {
        self.look
    }

    /// Change l'aspect. Ce qui est déjà dessiné est à refaire.
    pub fn set_look(&mut self, look: Look) {
        self.look = look;
    }

    /// Le style, à la taille demandée par le téléphone.
    #[must_use]
    pub fn sized(&self, style: Style) -> Style {
        style.grown(self.look.size.factor())
    }

    /// Hauteur d'une ligne de texte.
    #[must_use]
    pub fn line(&self, style: Style) -> f32 {
        self.sized(style).line
    }

    /// Le style, réduit s'il le faut pour que `text` tienne dans `room` : aucun mot n'est
    /// coupé.
    pub fn fitted(&mut self, style: Style, text: &str, room: f32) -> Style {
        let style = self.sized(style);
        let width = self.measure(style, text);
        if width > room {
            style.exactly((room / width).max(0.1))
        } else {
            style
        }
    }

    /// Le texte, coupé par « … » s'il ne tient pas dans `room` : pour un nom venu d'ailleurs, qui
    /// peut être très long. Pour nos propres mots, voir [`Self::fitted`].
    pub fn shortened(&mut self, style: Style, text: &str, room: f32) -> String {
        if self.measure(style, text) <= room {
            return text.to_owned();
        }
        let mut kept = String::new();
        for letter in text.chars() {
            kept.push(letter);
            if self.measure(style, &format!("{kept}…")) > room {
                kept.pop();
                break;
            }
        }
        format!("{}…", kept.trim_end())
    }

    /// Vrai si quelque chose a été dessiné depuis le dernier envoi à l'écran.
    #[must_use]
    pub fn has_changes(&self) -> bool {
        !self.dirty.is_empty()
    }

    /// Largeur et hauteur, en pixels.
    #[must_use]
    pub fn size(&self) -> (usize, usize) {
        (self.width, self.height)
    }

    /// Hauteur de l'écran en unités logiques.
    #[must_use]
    pub fn height(&self) -> f32 {
        self.height as f32 / self.scale
    }

    /// Lignes de l'image, et l'intervalle de celles qui ont changé depuis le dernier appel.
    pub fn take_changes(&mut self) -> (Range<usize>, impl Iterator<Item = &[Rgb]>) {
        let rows = std::mem::take(&mut self.dirty);
        let lines = self
            .pixels
            .chunks_exact(self.width)
            .skip(rows.start)
            .take(rows.len());
        (rows, lines)
    }

    /// Comme [`Self::take_changes`], avec toutes les lignes d'un seul tenant.
    pub fn take_pixels(&mut self) -> (Range<usize>, &[Rgb]) {
        let rows = std::mem::take(&mut self.dirty);
        let span = rows.start * self.width..rows.end * self.width;
        (rows, self.pixels.get(span).unwrap_or_default())
    }

    /// Copie des lignes entières de pixels, à partir de `top` en unités logiques.
    /// Seules les lignes `rows` de l'image sont copiées.
    pub fn paste(&mut self, top: f32, image: &[Rgb], rows: Range<usize>) {
        let first = (top * self.scale).round() as usize;
        let lines = image.chunks_exact(self.width).enumerate();
        let changed = first + rows.start..first + rows.end;
        for (row, line) in lines.skip(rows.start).take(rows.len()) {
            let row = first + row;
            if self.clip.contains(&row)
                && let Some(span) = self.span(row, 0..self.width)
            {
                span.copy_from_slice(line);
            }
        }
        self.touch(&changed);
    }

    /// Copie de toute l'image.
    #[must_use]
    pub fn snapshot(&self) -> Vec<Rgb> {
        self.pixels.clone()
    }

    /// Échange l'image avec une autre de même taille : on peut ainsi la dessiner à part, sans
    /// rien copier. Une autre taille est refusée.
    pub fn swap(&mut self, image: &mut Vec<Rgb>) {
        if image.len() == self.pixels.len() {
            std::mem::swap(&mut self.pixels, image);
        }
    }

    /// Assemble deux images de la taille de la toile : `beneath`, et par-dessus la bande
    /// `top..bottom` de `layer`, décalée vers la droite et vers le bas. Rien de `layer` ne
    /// monte plus haut que `top`.
    pub fn slide(
        &mut self,
        beneath: &[Rgb],
        layer: &[Rgb],
        (top, bottom): (f32, f32),
        (right, down): (f32, f32),
    ) {
        let pixels = |units: f32| (units * self.scale).round() as isize;
        let (first, last) = (pixels(top), pixels(bottom));
        let down = pixels(down);
        let right = usize::try_from(pixels(right)).map_or(0, |right| right.min(self.width));
        let width = self.width;
        let source = |row: usize| {
            let row = isize::try_from(row).ok()?;
            let from = row - down;
            let shown = row >= first && (first..last).contains(&from);
            let start = usize::try_from(from).ok().filter(|_| shown)? * width;
            layer.get(start..start + width - right)
        };
        let rows = self.pixels.chunks_exact_mut(width);
        for (number, (row, under)) in rows.zip(beneath.chunks_exact(width)).enumerate() {
            let moved = source(number);
            let (left, rest) = row.split_at_mut(if moved.is_some() { right } else { width });
            left.copy_from_slice(under.get(..left.len()).unwrap_or_default());
            if let Some(moved) = moved {
                rest.copy_from_slice(moved);
            }
        }
        self.touch(&(0..self.height));
    }

    /// Assemble deux images de la taille de la toile : `layer` dans `window`, et `beneath`
    /// autour.
    pub fn reveal(&mut self, beneath: &[Rgb], layer: &[Rgb], window: Rect) {
        let (columns, rows) = self.bounds(window);
        let width = self.width;
        let images = beneath.chunks_exact(width).zip(layer.chunks_exact(width));
        let lines = self.pixels.chunks_exact_mut(width).zip(images);
        for (number, (line, (under, over))) in lines.enumerate() {
            line.copy_from_slice(under);
            if rows.contains(&number)
                && let Some(line) = line.get_mut(columns.clone())
                && let Some(over) = over.get(columns.clone())
            {
                line.copy_from_slice(over);
            }
        }
        self.touch(&(0..self.height));
    }

    /// Réduit la partie `source` d'une image de la taille de la toile. `size` est la taille
    /// voulue, en unités : chaque pixel est la moyenne de ceux qu'il remplace.
    #[must_use]
    pub fn reduced(&self, image: &[Rgb], source: Rect, size: (f32, f32)) -> Picture {
        let pixel = |value: f32| (value * self.scale).round() as usize;
        let (width, height) = (pixel(size.0), pixel(size.1));
        let (from, across) = ((pixel(source.x), pixel(source.y)), pixel(source.w));
        let down = pixel(source.h);
        // Les bornes de chaque case, calculées une fois pour toutes les lignes.
        let cells = |count: usize, total: usize, start: usize| -> Vec<Range<usize>> {
            (0..count)
                .map(|n| {
                    let first = start + n * total / count;
                    first..(start + (n + 1) * total / count).max(first + 1)
                })
                .collect()
        };
        let columns = cells(width, across, from.0);
        let mut pixels = Vec::with_capacity(width * height);
        for rows in cells(height, down, from.1) {
            for columns in &columns {
                let mut sum = [0_u32; 3];
                let mut count = 0;
                for row in rows.clone() {
                    let start = row * self.width;
                    let line = image.get(start + columns.start..start + columns.end);
                    for pixel in line.unwrap_or_default() {
                        for (sum, value) in sum.iter_mut().zip(pixel) {
                            *sum += u32::from(*value);
                        }
                        count += 1;
                    }
                }
                pixels.push(sum.map(|sum| (sum / count.max(1)) as u8));
            }
        }
        Picture { width, pixels }
    }

    /// Pose une image, dont `corner` est le coin haut gauche. Ses coins sont arrondis.
    pub fn picture(&mut self, corner: Point, picture: &Picture, radius: f32) {
        if picture.width == 0 {
            return;
        }
        let scale = self.scale;
        let pixel = |value: f32| (value * scale).round() as isize;
        let (left, top) = (pixel(corner.x), pixel(corner.y));
        let radius = radius * scale;
        let size = (
            picture.width as f32,
            (picture.pixels.len() / picture.width) as f32,
        );
        let inside = |n: usize, side: f32| {
            let n = n as f32 + 0.5;
            (radius - n).max(n - (side - radius)).max(0.0)
        };
        let clip = self.clip.clone();
        for (number, line) in picture.pixels.chunks_exact(picture.width).enumerate() {
            let row = usize::try_from(top + number.cast_signed()).ok();
            let Some(row) = row.filter(|row| clip.contains(row)) else {
                continue;
            };
            let down = inside(number, size.1);
            let Ok(left) = usize::try_from(left) else {
                return;
            };
            let Some(span) = self.span(row, left..left + picture.width) else {
                continue;
            };
            if down == 0.0 {
                span.copy_from_slice(line);
                continue;
            }
            for (column, (pixel, color)) in span.iter_mut().zip(line).enumerate() {
                let coverage =
                    (0.5 + radius - length(inside(column, size.0), down)).clamp(0.0, 1.0);
                *pixel = mix(*pixel, *color, (coverage * 255.0) as u8);
            }
        }
        let row = |n: isize| usize::try_from(n).unwrap_or(0).clamp(clip.start, clip.end);
        self.touch(&(row(top)..row(top + size.1 as isize)));
    }

    /// Dessine en ne touchant qu'à la bande horizontale `top..bottom`.
    pub fn clipped(&mut self, top: f32, bottom: f32, draw: impl FnOnce(&mut Self)) {
        let rows = (top * self.scale) as usize..((bottom * self.scale) as usize).min(self.height);
        let previous = std::mem::replace(&mut self.clip, rows);
        draw(self);
        self.clip = previous;
    }

    /// Couvre tout l'écran d'une couleur.
    pub fn clear(&mut self, color: Color) {
        let height = self.height();
        self.fill(Rect::new(0.0, 0.0, WIDTH, height), color);
    }

    /// Aplat.
    pub fn fill(&mut self, rect: Rect, color: Color) {
        let (columns, rows) = self.bounds(rect);
        let color = color.rgb(self.look.day);
        self.touch(&rows);
        for row in rows {
            if let Some(line) = self.span(row, columns.clone()) {
                line.fill(color);
            }
        }
    }

    /// Rectangle arrondi.
    pub fn rounded(&mut self, rect: Rect, radius: f32, color: Color) {
        // Le milieu est un simple aplat : seules les bandes des coins sont calculées.
        self.fill(
            Rect::new(rect.x, rect.y + radius, rect.w, rect.h - 2.0 * radius),
            color,
        );
        let (center, half) = (
            rect.center(),
            (rect.w / 2.0 - radius, rect.h / 2.0 - radius),
        );
        for y in [rect.y, rect.y + rect.h - radius] {
            let middle = Rect::new(rect.x + radius, y, rect.w - 2.0 * radius, radius);
            self.fill(middle, color);
            for x in [rect.x, rect.x + rect.w - radius] {
                self.cover(Rect::new(x, y, radius, radius), color, |p| {
                    let dx = ((p.x - center.x).abs() - half.0).max(0.0);
                    let dy = ((p.y - center.y).abs() - half.1).max(0.0);
                    length(dx, dy) - radius
                });
            }
        }
    }

    /// Disque.
    pub fn disc(&mut self, center: Point, radius: f32, color: Color) {
        let side = 2.0 * radius;
        let bounds = Rect::new(center.x - radius, center.y - radius, side, side);
        self.cover(bounds.inset(-1.0), color, |p| {
            length(p.x - center.x, p.y - center.y) - radius
        });
    }

    /// Ligne brisée à bouts ronds.
    pub fn stroke(&mut self, points: &[Point], width: f32, color: Color) {
        let Some(first) = points.first() else {
            return;
        };
        let (mut low, mut high) = (*first, *first);
        for p in points {
            low = at(low.x.min(p.x), low.y.min(p.y));
            high = at(high.x.max(p.x), high.y.max(p.y));
        }
        let bounds = Rect::new(low.x, low.y, high.x - low.x, high.y - low.y);
        self.cover(bounds.inset(-width / 2.0 - 1.0), color, |p| {
            let nearest = points.iter().zip(points.iter().skip(1));
            nearest
                .map(|(a, b)| distance(p, *a, *b))
                .fold(f32::MAX, f32::min)
                - width / 2.0
        });
    }

    /// Détache le premier morceau d'un texte.
    fn next(&mut self, style: Style, rest: &mut &str) -> Option<Piece> {
        let fonts = &self.fonts;
        let (piece, length) = self.emojis.first(rest, |c| fonts.has(style.face, c))?;
        *rest = rest.get(length..).unwrap_or_default();
        Some(piece)
    }

    /// Pose un émoji sur la ligne de base, en pixels. Il garde ses couleurs.
    fn emoji(&mut self, (x, baseline): (f32, f32), place: usize, px: f32) {
        let side = (EMOJI.1 * px).round() as usize;
        let left = (x + (EMOJI.0 - EMOJI.1) * px / 2.0).round() as i64;
        let top = (baseline - EMOJI.2 * px).round();
        let drawing = self.emojis.drawing(place, side);
        for (row, line) in (top as i64..).zip(drawing.chunks_exact(side.max(1))) {
            let Some(row) = usize::try_from(row).ok().filter(|r| self.clip.contains(r)) else {
                continue;
            };
            let start = row * self.width;
            let Some(pixels) = self.pixels.get_mut(start..start + self.width) else {
                continue;
            };
            for (column, [red, green, blue, alpha]) in (left..).zip(line) {
                let pixel = usize::try_from(column).ok().and_then(|c| pixels.get_mut(c));
                if let Some(pixel) = pixel {
                    *pixel = mix(*pixel, [*red, *green, *blue], *alpha);
                }
            }
        }
        let rows = top.max(0.0) as usize..(top + side as f32).max(0.0) as usize;
        self.touch(&rows);
    }

    /// Texte, dont `origin` est le coin haut gauche de la ligne. Renvoie sa largeur.
    pub fn text(&mut self, origin: Point, style: Style, color: Color, text: &str) -> f32 {
        let style = self.sized(style);
        let px = style.size * self.scale;
        let baseline = (origin.y * self.scale + self.fonts.baseline(style, self.scale)).round();
        let mut pen = origin.x * self.scale;
        let mut rest = text;
        while let Some(piece) = self.next(style, &mut rest) {
            let c = match piece {
                Piece::Letter(c) => c,
                Piece::Nothing => continue,
                Piece::Emoji(place) => {
                    self.emoji((pen, baseline), place, px);
                    pen += EMOJI.0 * px;
                    continue;
                }
            };
            let (advance, left, top, width) = {
                let glyph = self.fonts.glyph(style.face, c, px);
                (glyph.advance, glyph.left, glyph.top, glyph.width)
            };
            let (x, y) = (pen.round() + left, baseline - top);
            self.glyph((x, y), (style, c, px), width, color);
            pen += advance + style.spacing * px;
        }
        pen / self.scale - origin.x
    }

    /// Texte couché, qui se lit de bas en haut, comme sur le dos d'un livre. `origin` est le
    /// point où il commence, en bas, du côté du haut de ses lettres.
    pub fn upward(&mut self, origin: Point, style: Style, color: Color, text: &str) {
        let style = self.sized(style);
        let px = style.size * self.scale;
        let baseline = (origin.x * self.scale + self.fonts.baseline(style, self.scale)).round();
        let (bottom, color) = (origin.y * self.scale, color.rgb(self.look.day));
        let mut pen = 0.0;
        for c in text.chars() {
            let glyph = self.fonts.glyph(style.face, c, px);
            let (left, foot) = (baseline - glyph.top, bottom - (pen + glyph.left).round());
            pen += glyph.advance + style.spacing * px;
            // Une ligne de la lettre devient une colonne de l'écran.
            for (column, line) in (left as i64..).zip(glyph.image.chunks_exact(glyph.width.max(1)))
            {
                for (up, coverage) in (1_i64..).zip(line) {
                    let row = usize::try_from(foot as i64 - up).ok();
                    let Some(row) = row.filter(|row| self.clip.contains(row)) else {
                        continue;
                    };
                    let column = usize::try_from(column).ok().filter(|c| *c < self.width);
                    let place = column.map(|column| row * self.width + column);
                    if let Some(pixel) = place.and_then(|place| self.pixels.get_mut(place)) {
                        *pixel = mix(*pixel, color, *coverage);
                    }
                }
            }
        }
        let edge = |y: f32| (y.max(0.0) as usize).min(self.height);
        self.touch(&(edge(bottom - pen - px)..edge(bottom + px)));
    }

    /// Nombre dont les chiffres ont tous la même largeur : il ne bouge pas en changeant.
    pub fn figures(&mut self, origin: Point, style: Style, color: Color, text: &str) {
        let digit = self.digit(style);
        let mut x = origin.x;
        for c in text.chars() {
            let mut buffer = [0; 4];
            let letter = c.encode_utf8(&mut buffer);
            let width = self.measure(style, letter);
            let cell = if c.is_ascii_digit() { digit } else { width };
            self.text(at(x + (cell - width) / 2.0, origin.y), style, color, letter);
            x += cell;
        }
    }

    /// Largeur de [`Self::figures`].
    pub fn measure_figures(&mut self, style: Style, text: &str) -> f32 {
        let digit = self.digit(style);
        let mut buffer = [0; 4];
        text.chars()
            .map(|c| {
                if c.is_ascii_digit() {
                    digit
                } else {
                    self.measure(style, c.encode_utf8(&mut buffer))
                }
            })
            .sum()
    }

    /// Largeur du chiffre le plus large.
    fn digit(&mut self, style: Style) -> f32 {
        ["0", "1", "2", "3", "4", "5", "6", "7", "8", "9"]
            .map(|digit| self.measure(style, digit))
            .into_iter()
            .fold(0.0, f32::max)
    }

    /// Largeur d'un texte sans le dessiner.
    pub fn measure(&mut self, style: Style, text: &str) -> f32 {
        let style = self.sized(style);
        let px = style.size * self.scale;
        let (mut width, mut rest) = (0.0, text);
        while let Some(piece) = self.next(style, &mut rest) {
            width += match piece {
                Piece::Letter(c) => {
                    self.fonts.glyph(style.face, c, px).advance + style.spacing * px
                }
                Piece::Emoji(_) => EMOJI.0 * px,
                Piece::Nothing => 0.0,
            };
        }
        width / self.scale
    }

    /// Texte centré dans un rectangle, pour les libellés de boutons et de touches.
    pub fn centered(&mut self, rect: Rect, style: Style, color: Color, text: &str) {
        let width = self.measure(style, text);
        let center = rect.center();
        let origin = at(center.x - width / 2.0, center.y - self.line(style) / 2.0);
        self.text(origin, style, color, text);
    }

    /// Coupe un texte en lignes de `room` unités au plus, entre deux mots. Seul un mot plus
    /// long qu'une ligne est coupé.
    pub fn wrap(&mut self, style: Style, text: &str, room: f32) -> Vec<String> {
        let mut lines = vec![String::new()];
        for word in text.split(' ') {
            let Some(line) = lines.last_mut() else {
                break;
            };
            let longer = if line.is_empty() {
                word.to_owned()
            } else {
                format!("{line} {word}")
            };
            if self.measure(style, &longer) <= room {
                *line = longer;
                continue;
            }
            let mut rest = if line.is_empty() {
                std::mem::take(line)
            } else {
                String::new()
            };
            for c in word.chars() {
                rest.push(c);
                if self.measure(style, &rest) > room && rest.chars().count() > 1 {
                    rest.pop();
                    push_line(&mut lines, std::mem::replace(&mut rest, c.into()));
                }
            }
            push_line(&mut lines, rest);
        }
        lines
    }

    /// Texte sur plusieurs lignes. Renvoie sa hauteur.
    pub fn paragraph(
        &mut self,
        origin: Point,
        style: Style,
        color: Color,
        text: &str,
        room: f32,
    ) -> f32 {
        let line = self.line(style);
        let mut y = origin.y;
        for text in self.wrap(style, text, room) {
            self.text(at(origin.x, y), style, color, &text);
            y += line;
        }
        y - origin.y
    }

    /// Pose une lettre déjà calculée, dont le coin haut gauche est en pixels.
    fn glyph(
        &mut self,
        (x, y): (f32, f32),
        (style, c, px): (Style, char, f32),
        width: usize,
        color: Color,
    ) {
        if width == 0 {
            return;
        }
        let color = color.rgb(self.look.day);
        let image = &self.fonts.glyph(style.face, c, px).image;
        let rows = y.max(0.0) as usize..(y + (image.len() / width) as f32).max(0.0) as usize;
        for (row, line) in (y as i64..).zip(image.chunks_exact(width)) {
            let Some(row) = usize::try_from(row).ok().filter(|r| self.clip.contains(r)) else {
                continue;
            };
            let Some(pixels) = self.pixels.chunks_exact_mut(self.width).nth(row) else {
                continue;
            };
            for (column, coverage) in (x as i64..).zip(line) {
                let pixel = usize::try_from(column).ok().and_then(|c| pixels.get_mut(c));
                if let Some(pixel) = pixel {
                    *pixel = mix(*pixel, color, *coverage);
                }
            }
        }
        self.touch(&rows);
    }

    /// Image carrée de `side` unités, calculée une seule fois par taille. Elle est faite de
    /// traits à bouts ronds : deux points et un rayon, comptés depuis son coin, qui tombe sur un
    /// pixel entier.
    pub(crate) fn stamp(
        &mut self,
        name: &str,
        corner: Point,
        side: f32,
        color: Color,
        strokes: impl FnOnce() -> Vec<(Point, Point, f32)>,
    ) {
        let scale = self.scale;
        let width = (side * scale).ceil() as usize;
        let key = (name.to_owned(), width);
        // Les applis installées apportent leurs icônes : la réserve reste bornée.
        if self.stamps.len() >= 256 && !self.stamps.contains_key(&key) {
            self.stamps.clear();
        }
        let stamp = self.stamps.entry(key).or_insert_with(|| {
            let mut stamp = vec![0; width * width];
            // Un trait ne change que les pixels qui l'entourent : une grande icône en a cent
            // mille, et un arc fait vingt-quatre traits.
            for (a, b, radius) in strokes() {
                let pixels = |low: f32, high: f32| {
                    let start = ((low.min(high) - radius) * scale - 1.0).max(0.0) as usize;
                    let end = ((low.max(high) + radius) * scale + 2.0).max(0.0) as usize;
                    start..end.min(width)
                };
                let (columns, rows) = (pixels(a.x, b.x), pixels(a.y, b.y));
                let lines = stamp.chunks_exact_mut(width.max(1)).enumerate();
                for (row, line) in lines.skip(rows.start).take(rows.len()) {
                    let y = (row as f32 + 0.5) / scale;
                    for (column, old) in columns.clone().zip(line.iter_mut().skip(columns.start)) {
                        let point = at((column as f32 + 0.5) / scale, y);
                        let edge = (distance(point, a, b) - radius) * scale;
                        *old = (*old).max(((0.5 - edge).clamp(0.0, 1.0) * 255.0) as u8);
                    }
                }
            }
            stamp
        });
        let pixel = |value: f32| (value * scale).round() as isize;
        let (left, top) = (pixel(corner.x), pixel(corner.y));
        let color = color.rgb(self.look.day);
        for (row, line) in (top..).zip(stamp.chunks_exact(width.max(1))) {
            let Some(row) = usize::try_from(row).ok().filter(|r| self.clip.contains(r)) else {
                continue;
            };
            let start = row * self.width;
            let Some(pixels) = self.pixels.get_mut(start..start + self.width) else {
                continue;
            };
            for (column, coverage) in (left..).zip(line) {
                let pixel = usize::try_from(column).ok().and_then(|c| pixels.get_mut(c));
                if let Some(pixel) = pixel {
                    *pixel = mix(*pixel, color, *coverage);
                }
            }
        }
        let row = |n: isize| usize::try_from(n).unwrap_or(0).min(self.height);
        self.touch(&(row(top)..row(top + width.cast_signed())));
    }

    /// Remplit une forme décrite par la distance à son bord (négative à l'intérieur).
    fn cover(&mut self, bounds: Rect, color: Color, distance: impl Fn(Point) -> f32) {
        let (columns, rows) = self.bounds(bounds);
        let scale = self.scale;
        let color = color.rgb(self.look.day);
        self.touch(&rows);
        for row in rows {
            let y = (row as f32 + 0.5) / scale;
            let Some(line) = self.span(row, columns.clone()) else {
                continue;
            };
            for (column, pixel) in columns.clone().zip(line) {
                let distance = distance(at((column as f32 + 0.5) / scale, y)) * scale;
                let coverage = (0.5 - distance).clamp(0.0, 1.0);
                *pixel = mix(*pixel, color, (coverage * 255.0) as u8);
            }
        }
    }

    /// Colonnes et lignes de pixels couvertes, limitées à la zone permise.
    fn bounds(&self, rect: Rect) -> (Range<usize>, Range<usize>) {
        let pixel = |value: f32| (value * self.scale).round() as usize;
        let columns = pixel(rect.x).min(self.width)..pixel(rect.x + rect.w).min(self.width);
        let rows = pixel(rect.y).clamp(self.clip.start, self.clip.end)
            ..pixel(rect.y + rect.h).clamp(self.clip.start, self.clip.end);
        (columns, rows)
    }

    fn span(&mut self, row: usize, columns: Range<usize>) -> Option<&mut [Rgb]> {
        let start = row * self.width;
        self.pixels
            .get_mut(start..start + self.width)?
            .get_mut(columns)
    }

    fn touch(&mut self, rows: &Range<usize>) {
        if rows.is_empty() {
            return;
        }
        let rows = rows.start..rows.end.min(self.height);
        self.dirty = if self.dirty.is_empty() {
            rows
        } else {
            self.dirty.start.min(rows.start)..self.dirty.end.max(rows.end)
        };
    }

    /// Couleur d'un point, pour les tests.
    #[must_use]
    pub fn pixel(&self, x: f32, y: f32) -> Option<Rgb> {
        let (x, y) = ((x * self.scale) as usize, (y * self.scale) as usize);
        self.pixels.get(y * self.width + x).copied()
    }

    /// Enregistre l'image au format PPM, pour la regarder sur un ordinateur.
    ///
    /// # Errors
    ///
    /// Si le fichier ne peut pas être écrit.
    pub fn save(&self, path: &std::path::Path) -> std::io::Result<()> {
        let mut data = format!("P6\n{} {}\n255\n", self.width, self.height).into_bytes();
        data.extend(self.pixels.iter().flatten());
        std::fs::write(path, data)
    }
}

/// Ajoute une ligne, ou remplit la première si elle est vide.
fn push_line(lines: &mut Vec<String>, line: String) {
    match lines.last_mut() {
        Some(last) if last.is_empty() => *last = line,
        _ => lines.push(line),
    }
}

/// Distance d'un point au segment `a`-`b`.
pub(crate) fn distance(p: Point, a: Point, b: Point) -> f32 {
    let (dx, dy) = (b.x - a.x, b.y - a.y);
    let square = dx * dx + dy * dy;
    let along = if square > 0.0 {
        (((p.x - a.x) * dx + (p.y - a.y) * dy) / square).clamp(0.0, 1.0)
    } else {
        0.0
    };
    length(p.x - a.x - along * dx, p.y - a.y - along * dy)
}

/// Longueur d'un écart. `hypot` soigne des cas extrêmes qu'un écran n'a pas, et coûte cher.
pub(crate) fn length(x: f32, y: f32) -> f32 {
    (x * x + y * y).sqrt()
}

/// Mélange deux couleurs, pour adoucir les bords.
fn mix(under: Rgb, over: Rgb, coverage: u8) -> Rgb {
    match coverage {
        0 => under,
        255 => over,
        coverage => {
            let (over_part, under_part) = (u32::from(coverage), 255 - u32::from(coverage));
            let [r, g, b] = under;
            let [or, og, ob] = over;
            let channel = |under: u8, over: u8| {
                ((u32::from(under) * under_part + u32::from(over) * over_part) / 255) as u8
            };
            [channel(r, or), channel(g, og), channel(b, ob)]
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{text, theme};

    #[test]
    fn shapes_stay_inside_their_bounds_and_the_clip() -> Result<(), &'static str> {
        let mut canvas = Canvas::new(720, 1560)?;
        canvas.clear(theme::BACKGROUND);
        canvas.clipped(100.0, 200.0, |c| {
            c.disc(at(180.0, 100.0), 50.0, theme::PATCH);
            c.disc(at(-500.0, 9000.0), 50.0, theme::PATCH);
            c.stroke(&[at(-50.0, 150.0), at(900.0, 150.0)], 4.0, theme::TEXT);
            c.text(
                at(-20.0, 195.0),
                text::TITLE,
                theme::TEXT,
                "Débordement sur la droite",
            );
        });
        assert_eq!(
            canvas.pixel(180.0, 99.0),
            Some(theme::BACKGROUND.rgb(false))
        );
        assert_eq!(canvas.pixel(180.0, 101.0), Some(theme::PATCH.rgb(false)));
        assert_eq!(canvas.pixel(359.0, 150.0), Some(theme::TEXT.rgb(false)));
        assert_eq!(
            canvas.pixel(20.0, 205.0),
            Some(theme::BACKGROUND.rgb(false))
        );
        Ok(())
    }

    #[test]
    fn reports_only_changed_rows_once() -> Result<(), &'static str> {
        let mut canvas = Canvas::new(720, 1560)?;
        assert_eq!(canvas.take_changes().0, 0..1560);
        canvas.fill(Rect::new(0.0, 10.0, 5.0, 5.0), theme::TEXT);
        canvas.fill(Rect::new(0.0, 100.0, 5.0, 5.0), theme::TEXT);
        let (rows, lines) = canvas.take_changes();
        assert_eq!((rows, lines.count()), (20..210, 190));
        assert_eq!(canvas.take_changes().0, 0..0);
        Ok(())
    }

    #[test]
    fn wrapping_keeps_words_whole() -> Result<(), &'static str> {
        let mut canvas = Canvas::new(720, 1560)?;
        let style = text::BODY;
        let text = "Les programmes ouverts seront fermés.";
        assert_eq!(canvas.wrap(style, text, 320.0), [text]);
        assert_eq!(canvas.wrap(style, "", 320.0), [""]);
        canvas.set_look(Look {
            size: crate::theme::Size::Largest,
            ..Look::default()
        });
        let lines = canvas.wrap(style, text, 320.0);
        assert!(lines.len() > 1 && lines.join(" ") == text, "{lines:?}");
        let long = "x".repeat(90);
        let lines = canvas.wrap(style, &format!("un {long} deux"), 320.0);
        assert!(lines.len() > 3, "{lines:?}");
        for line in lines {
            assert!(!line.is_empty() && canvas.measure(style, &line) <= 320.0);
        }
        let fitted = canvas.fitted(text::LABEL, "1 min de moins", 134.0);
        assert!(canvas.measure(fitted, "1 min de moins") <= 134.1);
        Ok(())
    }

    #[test]
    fn mixing_is_exact_at_both_ends() {
        assert_eq!(mix([1, 2, 3], [200, 100, 0], 0), [1, 2, 3]);
        assert_eq!(mix([1, 2, 3], [200, 100, 0], 255), [200, 100, 0]);
        assert_eq!(mix([0, 0, 0], [255, 255, 255], 128), [128, 128, 128]);
    }
}
