//! Texte avec des exposants : les polices n'ont que ¹, ² et ³.

use appli::{
    canvas::{Canvas, Point, at},
    text::Style,
    theme::Color,
};

use crate::number::lowered;

/// Taille d'un exposant, par rapport au reste.
const SMALL: f32 = 0.6;

/// Largeur d'un texte.
pub fn width(canvas: &mut Canvas, style: Style, text: &str) -> f32 {
    let style = canvas.sized(style);
    let (base, raised) = split(text);
    canvas.measure(style, base)
        + canvas.measure(style.exactly(SMALL), &raised.0)
        + if raised.1.is_empty() {
            0.0
        } else {
            width(canvas, style, raised.1)
        }
}

/// Écrit un texte. `origin` est le coin haut gauche de la ligne.
pub fn draw(canvas: &mut Canvas, origin: Point, style: Style, color: Color, text: &str) {
    let style = canvas.sized(style);
    let (mut rest, mut x) = (text, origin.x);
    while !rest.is_empty() {
        let (base, (raised, after)) = split(rest);
        x += canvas.text(at(x, origin.y), style, color, base);
        x += canvas.text(at(x, origin.y), style.exactly(SMALL), color, &raised);
        rest = after;
    }
}

/// Sépare le texte normal, l'exposant qui le suit, et ce qui reste.
fn split(text: &str) -> (&str, (String, &str)) {
    let start = text.find(|c| lowered(c).is_some()).unwrap_or(text.len());
    let (base, rest) = text.split_at(start);
    let end = rest.find(|c| lowered(c).is_none()).unwrap_or(rest.len());
    let (raised, after) = rest.split_at(end);
    (base, (raised.chars().filter_map(lowered).collect(), after))
}

/// La fin d'un calcul trop long pour `room` : on retire ses premiers mots.
pub fn tail(canvas: &mut Canvas, style: Style, text: &str, room: f32) -> String {
    let mut text = text.to_owned();
    while width(canvas, style, &text) > room {
        let Some((_, rest)) = text.trim_start_matches("… ").split_once(' ') else {
            break;
        };
        text = format!("… {rest}");
    }
    text
}
