//! Un cercle de points, où une pastille marque l'endroit atteint.

use std::f32::consts::TAU;

use appli::{
    canvas::{Canvas, Point, at},
    theme,
};

/// Rayon du cercle.
pub const RADIUS: f32 = 126.0;

/// Place d'un point, parmi `count`, dans le sens des aiguilles depuis le haut.
pub fn place(center: Point, radius: f32, index: u16, count: u16) -> Point {
    let angle = TAU * f32::from(index % count.max(1)) / f32::from(count.max(1));
    at(
        center.x + radius * angle.sin(),
        center.y - radius * angle.cos(),
    )
}

/// Point désigné par un doigt.
pub fn pointed(center: Point, finger: Point, count: u16) -> u16 {
    let (dx, dy) = (finger.x - center.x, finger.y - center.y);
    let turn = dx.atan2(-dy).rem_euclid(TAU) / TAU;
    // Entre 0 et `count` : la conversion est exacte à l'arrondi près.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let index = (turn * f32::from(count)).round() as u16;
    index % count.max(1)
}

/// Dessine les points. Ceux d'avant `position` sont allumés, un sur `big` est plus gros. Sans
/// position, tout est éteint.
pub fn draw(canvas: &mut Canvas, center: Point, count: u16, big: u16, position: Option<u16>) {
    let lit = position.unwrap_or(0);
    for index in 0..count {
        let radius = if index.is_multiple_of(big) { 4.5 } else { 2.5 };
        let color = if index < lit {
            theme::TEXT
        } else {
            theme::OUTLINE
        };
        canvas.disc(place(center, RADIUS, index, count), radius, color);
    }
    if position.is_some() {
        let patch = place(center, RADIUS, lit, count);
        canvas.disc(patch, 13.0, theme::BACKGROUND);
        canvas.disc(patch, 10.0, theme::PATCH);
    }
}
