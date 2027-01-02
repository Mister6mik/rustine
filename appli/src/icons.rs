//! Icônes : grille de 24, traits de 2 à bouts ronds, et au plus une pastille pleine.
//!
//! Les tracés sont ceux des fichiers SVG du design system, lus par un petit analyseur.

use std::{
    borrow::Cow,
    f32::consts::{PI, TAU},
};

use crate::{
    canvas::{Canvas, Point, at},
    theme::Color,
};

/// Une icône.
#[derive(Clone, Debug, PartialEq)]
pub struct Icon {
    /// Attribut `d` d'un `<path>` SVG, limité à `M L H V A Z`.
    path: Cow<'static, str>,
    /// Pastille : centre et rayon.
    dot: Option<(f32, f32, f32)>,
}

const fn icon(path: &'static str, x: f32, y: f32, radius: f32) -> Icon {
    Icon {
        path: Cow::Borrowed(path),
        dot: Some((x, y, radius)),
    }
}

/// Signe de navigation : sans pastille.
const fn sign(path: &'static str) -> Icon {
    Icon {
        path: Cow::Borrowed(path),
        dot: None,
    }
}

/// Appli Terminal.
pub const TERMINAL: Icon = icon("M5 6l6 6-6 6", 17.0, 18.0, 2.5);
/// Appli Journal.
pub const JOURNAL: Icon = icon("M4 6h16M4 12h16M4 18h8", 17.5, 18.0, 2.5);
/// Appli Réglages.
pub const SETTINGS: Icon = icon("M4 7h7M19 7h1M4 17h16", 15.0, 7.0, 3.0);
/// Absente du design system, dessinée selon ses règles.
pub const DRAWING: Icon = icon(
    "M3 15a3.5 3.5 0 0 1 7 0a3.5 3.5 0 0 0 7 0v-3",
    17.0,
    7.0,
    2.5,
);
/// Batterie.
pub const BATTERY: Icon = icon(
    "M4 7h13a1 1 0 0 1 1 1v8a1 1 0 0 1-1 1H4a1 1 0 0 1-1-1V8a1 1 0 0 1 1-1ZM21.5 11v2",
    8.0,
    12.0,
    2.5,
);
/// Port USB.
pub const USB: Icon = icon("M12 19V4M12 15l5-3V8M12 12L7 9V6", 12.0, 20.0, 2.5);
/// Wi-Fi, connecté.
pub const WIFI: Icon = icon(
    "M4 10a11.5 11.5 0 0 1 16 0M7.5 14a6.5 6.5 0 0 1 9 0",
    12.0,
    18.5,
    2.5,
);
/// Carte SIM, et réseau mobile.
pub const SIM: Icon = icon(
    "M14 3H8a2 2 0 0 0-2 2v14a2 2 0 0 0 2 2h8a2 2 0 0 0 2-2V7ZM14 3L18 7",
    12.0,
    14.5,
    2.5,
);
/// Un message. Absente du design system, dessinée selon ses règles.
pub const MESSAGE: Icon = icon(
    "M5 4h14a1 1 0 0 1 1 1v11a1 1 0 0 1-1 1h-8l-4 4v-4H5a1 1 0 0 1-1-1V5a1 1 0 0 1 1-1ZM8 9h8",
    15.0,
    13.0,
    2.0,
);
/// Attention.
pub const ALERT: Icon = icon("M12 4v9", 12.0, 19.0, 2.5);
/// Éteindre.
pub const POWER_OFF: Icon = icon("M7 6.5a8 8 0 1 0 10 0", 12.0, 5.0, 2.5);
/// Le téléphone et sa rustine : le système.
pub const RUSTINE: Icon = icon(
    "M12 4H8a2 2 0 0 0-2 2v13a2 2 0 0 0 2 2h7a2 2 0 0 0 2-2v-6",
    17.0,
    7.0,
    3.5,
);
/// Redémarrer.
pub const REBOOT: Icon = icon("M19 12a7 7 0 1 1-2.2-5.1M17 3v4h-4", 12.0, 12.0, 2.5);
/// Affichage et luminosité.
pub const SUN: Icon = icon(
    "M12 2.5v1.5M12 20v1.5M2.5 12h1.5M20 12h1.5M5.3 5.3l1 1M17.7 17.7l1 1M18.7 5.3l-1 1M6.3 17.7l-1 1",
    12.0,
    12.0,
    4.0,
);
/// Vibration.
pub const VIBRATION: Icon = icon(
    "M9 4h6a1 1 0 0 1 1 1v14a1 1 0 0 1-1 1H9a1 1 0 0 1-1-1V5a1 1 0 0 1 1-1ZM4 9v6M20 9v6",
    12.0,
    15.5,
    2.0,
);
/// Son : un haut-parleur.
pub const SOUND: Icon = icon(
    "M4 9.5v5h3.5l4.5 4v-13l-4.5 4H4ZM15.5 8.5a5 5 0 0 1 0 7",
    19.5,
    5.5,
    2.0,
);
/// Silence : le même, barré.
pub const MUTE: Icon = sign("M4 9.5v5h3.5l4.5 4v-13l-4.5 4H4ZM16 9.5l5 5M21 9.5l-5 5");
/// Ouvre un écran.
pub const OPEN: Icon = sign("M9 5l7 7-7 7");
/// Fermer.
pub const CLOSE: Icon = sign("M6 6l12 12M18 6L6 18");
/// Veille : une lune.
pub const MOON: Icon = icon(
    "M11 4a8.5 8.5 0 1 0 9 10.5a7 7 0 0 1-9-10.5Z",
    18.0,
    6.0,
    2.0,
);
/// Flèche retour.
pub const BACK: Icon = sign("M15 5l-7 7 7 7");
/// Effacer la lettre précédente.
pub const ERASE: Icon = sign("M9 6h11v12H9l-6-6ZM12 10l4 4M16 10l-4 4");
/// Flèche vers la gauche.
pub const LEFT: Icon = sign("M19 12H5M11 6l-6 6 6 6");
/// Flèche vers la droite.
pub const RIGHT: Icon = sign("M5 12h14M13 6l6 6-6 6");
/// Flèche vers le haut.
pub const UP: Icon = sign("M12 19V5M6 11l6-6 6 6");
/// Flèche vers le bas.
pub const DOWN: Icon = sign("M12 5v14M6 13l6 6 6-6");

/// Ajouter.
pub const ADD: Icon = sign("M12 5v14M5 12h14");
/// Supprimer.
pub const TRASH: Icon = sign("M4 7h16M9 7V4h6v3M6 7l1 13h10l1-13");
/// Mettre en pause.
pub const PAUSE: Icon = sign("M9 6v12M15 6v12");
/// Démarrer ou reprendre.
pub const PLAY: Icon = sign("M8 5l11 7-11 7Z");

/// Ciel nuageux.
pub const CLOUD: Icon = icon(
    "M7 18a4 4 0 0 1 0-8a5.5 5.5 0 0 1 10.5 1a3.5 3.5 0 0 1-.5 7Z",
    12.0,
    14.0,
    2.0,
);
/// Éclaircies, et appli Météo.
pub const WEATHER: Icon = icon(
    "M7 20a4 4 0 0 1 0-8a5.5 5.5 0 0 1 10.5 1a3.5 3.5 0 0 1-.5 7Z",
    17.5,
    6.0,
    3.0,
);
/// Pluie.
pub const RAIN: Icon = icon(
    "M7 14a4 4 0 0 1 0-8a5.5 5.5 0 0 1 10.5 1a3.5 3.5 0 0 1-.5 7ZM8 17.5l-1 3M17 17.5l-1 3",
    12.0,
    19.0,
    2.0,
);
/// Neige, ou gel.
pub const SNOW: Icon = icon(
    "M7 14a4 4 0 0 1 0-8a5.5 5.5 0 0 1 10.5 1a3.5 3.5 0 0 1-.5 7ZM7 18v0M17 18v0M9 21.5v0M15 21.5v0",
    12.0,
    18.5,
    2.0,
);
/// Orage.
pub const STORM: Icon = icon(
    "M7 14a4 4 0 0 1 0-8a5.5 5.5 0 0 1 10.5 1a3.5 3.5 0 0 1-.5 7M12.5 11l-3 5h4l-2 4",
    17.5,
    19.0,
    2.0,
);
/// Brouillard.
pub const FOG: Icon = icon("M4 7h16M4 12h10M8 17h12", 18.5, 12.0, 2.0);
/// Toutes les applis : neuf points.
pub const GRID: Icon = sign(
    "M5.6 5h.8M11.6 5h.8M17.6 5h.8M5.6 12h.8M11.6 12h.8M17.6 12h.8M5.6 19h.8M11.6 19h.8M17.6 19h.8",
);
/// Quelqu'un : ce que les applis ont le droit de faire.
pub const PERSON: Icon = icon("M5 20a7 7 0 0 1 14 0", 12.0, 7.0, 3.5);
/// Code de verrouillage. Absente du design system, dessinée selon ses règles.
pub const LOCK: Icon = icon(
    "M6 10h12a1 1 0 0 1 1 1v9a1 1 0 0 1-1 1H6a1 1 0 0 1-1-1v-9a1 1 0 0 1 1-1ZM8 10V7a4 4 0 0 1 8 0v3",
    12.0,
    15.5,
    2.0,
);
/// Internet. Absente du design system, dessinée selon ses règles.
pub const GLOBE: Icon = icon(
    "M20.5 9a9 9 0 1 0-8.5 12M3 12h17M12 3a13 13 0 0 0 0 18M12 3a13 13 0 0 1 3.6 9",
    18.0,
    18.0,
    2.5,
);
/// Applis ouvertes. Absente du design system, dessinée selon ses règles.
pub const WINDOWS: Icon = icon(
    "M8 4h11a1 1 0 0 1 1 1v11M4 8h11a1 1 0 0 1 1 1v10a1 1 0 0 1-1 1H5a1 1 0 0 1-1-1Z",
    10.0,
    14.0,
    2.0,
);
/// Chercher.
pub const SEARCH: Icon = sign("M10.5 4a6.5 6.5 0 1 0 0 13a6.5 6.5 0 1 0 0-13ZM15.5 15.5L20 20");
/// Ajouter par adresse.
pub const LINK: Icon =
    sign("M10 14l4-4M9 9l-3 3a4.2 4.2 0 0 0 6 6l3-3M15 15l3-3a4.2 4.2 0 0 0-6-6L9 9");
/// De la musique.
pub const MUSIC: Icon = icon(
    "M10 17V5l9-2v11M16.5 11.5a2.5 2.5 0 1 0 0 5a2.5 2.5 0 1 0 0-5Z",
    7.5,
    17.0,
    3.0,
);
/// Un livre.
pub const BOOK: Icon = icon(
    "M6 3h13v18H6a2 2 0 0 1-2-2V5a2 2 0 0 1 2-2ZM8 3v18",
    13.5,
    9.0,
    2.5,
);
/// Le micro.
pub const MICROPHONE: Icon = icon(
    "M12 3a3.5 3.5 0 0 0-3.5 3.5v4a3.5 3.5 0 0 0 7 0v-4a3.5 3.5 0 0 0-3.5-3.5ZM5 11a7 7 0 0 0 14 0",
    12.0,
    20.5,
    2.0,
);
/// Un fichier quelconque.
pub const FILE: Icon = icon("M6 3h8l5 5v13H6ZM14 3v5h5", 12.0, 15.0, 2.5);
/// Fichiers reçus.
pub const INBOX: Icon = icon(
    "M4 14v5a1 1 0 0 0 1 1h14a1 1 0 0 0 1-1v-5M12 9v7M8.5 13l3.5 3.5 3.5-3.5",
    12.0,
    5.0,
    2.5,
);
/// C'est fait.
pub const DONE: Icon = sign("M4 13l5 5L20 7");

impl Icon {
    /// Lit l'icône d'une appli : un fichier SVG avec un `<path>` et au plus un `<circle>`.
    ///
    /// Les couleurs sont ignorées. `None` si le tracé manque ou sort de la grille de 24.
    #[must_use]
    pub fn from_svg(svg: &str) -> Option<Self> {
        let attribute = |element: &str, name: &str| {
            let (_, after) = svg.split_once(&format!("<{element} "))?;
            let (inside, _) = after.split_once('>')?;
            // L'espace évite de confondre « r » et « stroke-width ».
            let inside = format!(" {inside}");
            let (_, value) = inside.split_once(&format!(" {name}=\""))?;
            Some(value.split_once('"')?.0.to_owned())
        };
        let number = |name| attribute("circle", name)?.parse::<f32>().ok();
        let icon = Self {
            path: attribute("path", "d")?.into(),
            dot: number("cx")
                .zip(number("cy"))
                .zip(number("r"))
                .map(|((x, y), radius)| (x, y, radius)),
        };
        let lines = parse(&icon.path);
        let inside = |value: f32| (0.0..=24.0).contains(&value);
        let valid = !lines.is_empty()
            && lines.iter().flatten().all(|p| inside(p.x) && inside(p.y))
            && icon
                .dot
                .is_none_or(|(x, y, r)| inside(x) && inside(y) && (0.0..=12.0).contains(&r));
        valid.then_some(icon)
    }
}

/// Dessine une icône de `side` unités de côté.
pub fn draw(canvas: &mut Canvas, icon: &Icon, corner: Point, side: f32, color: Color) {
    let unit = side / 24.0;
    let name = format!("{}{:?}", icon.path, icon.dot);
    canvas.stamp(&name, corner, side, color, || {
        let place = |p: Point| at(p.x * unit, p.y * unit);
        let lines = parse(&icon.path);
        let strokes = lines
            .iter()
            .flat_map(|line| line.iter().zip(line.iter().skip(1)))
            .map(|(a, b)| (place(*a), place(*b), unit));
        let dot = icon.dot.map(|(x, y, radius)| {
            let center = place(at(x, y));
            (center, center, radius * unit)
        });
        strokes.chain(dot).collect()
    });
}

/// Comme [`draw`], avec la pastille dans sa propre couleur, et cernée par `ring` si son fond s'en
/// distingue mal.
pub fn draw_marked(
    canvas: &mut Canvas,
    icon: &Icon,
    corner: Point,
    side: f32,
    (color, dot, ring): (Color, Color, Option<Color>),
) {
    let plain = Icon {
        path: icon.path.clone(),
        dot: None,
    };
    draw(canvas, &plain, corner, side, color);
    let unit = side / 24.0;
    if let Some((x, y, radius)) = icon.dot {
        let center = at(corner.x + x * unit, corner.y + y * unit);
        let mut radius = radius;
        if let Some(ring) = ring {
            canvas.disc(center, (radius + 0.35) * unit, ring);
            radius -= 0.35;
        }
        canvas.disc(center, radius * unit, dot);
    }
}

/// Découpe un tracé SVG en lignes brisées. S'arrête au premier élément inconnu.
fn parse(path: &str) -> Vec<Vec<Point>> {
    let mut lines: Vec<Vec<Point>> = Vec::new();
    let mut rest = path;
    let mut command = ' ';
    let mut pen = Point::default();
    loop {
        rest = rest.trim_start();
        let Some(next) = rest.chars().next() else {
            return lines;
        };
        if next.is_ascii_alphabetic() {
            command = next;
            rest = rest.get(1..).unwrap_or_default();
            if command.eq_ignore_ascii_case(&'z') {
                if let Some(line) = lines.last_mut()
                    && let Some(first) = line.first().copied()
                {
                    line.push(first);
                    pen = first;
                }
                continue;
            }
        }
        let mut number = || {
            let (value, after) = read_number(rest)?;
            rest = after;
            Some(value)
        };
        let origin = if command.is_ascii_lowercase() {
            pen
        } else {
            Point::default()
        };
        let drawn = (|| {
            Some(match command.to_ascii_lowercase() {
                'm' | 'l' => vec![at(origin.x + number()?, origin.y + number()?)],
                'h' => vec![at(origin.x + number()?, pen.y)],
                'v' => vec![at(pen.x, origin.y + number()?)],
                'a' => {
                    let radius = number()?;
                    let (_, _) = (number()?, number()?);
                    let (large, sweep) = (number()? > 0.0, number()? > 0.0);
                    let end = at(origin.x + number()?, origin.y + number()?);
                    arc(pen, end, radius, large, sweep)
                }
                _ => return None,
            })
        })();
        let Some(drawn) = drawn else {
            return lines;
        };
        if let Some(last) = drawn.last() {
            pen = *last;
        }
        match lines.last_mut() {
            Some(line) if !command.eq_ignore_ascii_case(&'m') => line.extend(drawn),
            _ => {
                lines.push(drawn);
                // D'autres positions après un « M » sont des lignes.
                command = if command == 'm' { 'l' } else { 'L' };
            }
        }
    }
}

/// Lit un nombre. Un signe ou un second point commence le nombre suivant.
fn read_number(text: &str) -> Option<(f32, &str)> {
    let text = text.trim_start_matches([' ', ',']);
    let mut point = false;
    let end = text
        .char_indices()
        .find(|(i, c)| match c {
            '0'..='9' => false,
            '-' => *i > 0,
            '.' => std::mem::replace(&mut point, true),
            _ => true,
        })
        .map_or(text.len(), |(i, _)| i);
    let (number, rest) = text.split_at_checked(end)?;
    Some((number.parse().ok()?, rest))
}

/// Arc de cercle SVG, remplacé par des segments courts. Le départ n'est pas répété.
fn arc(from: Point, to: Point, radius: f32, large: bool, sweep: bool) -> Vec<Point> {
    const STEPS: u8 = 24;
    let (dx, dy) = ((to.x - from.x) / 2.0, (to.y - from.y) / 2.0);
    let half = dx.hypot(dy);
    if half == 0.0 {
        return vec![to];
    }
    let radius = radius.max(half);
    // Le centre est sur la médiatrice, d'un côté ou de l'autre selon les drapeaux.
    let side = (radius * radius - half * half).max(0.0).sqrt() / half;
    let side = if large == sweep { -side } else { side };
    let center = at(from.x + dx - side * dy, from.y + dy + side * dx);
    let start = (from.y - center.y).atan2(from.x - center.x);
    let end = (to.y - center.y).atan2(to.x - center.x);
    let mut turn = (end - start).rem_euclid(TAU);
    if !sweep {
        turn -= TAU;
    }
    // Un demi-tour exact peut tomber du mauvais côté de l'arrondi.
    if !large && turn.abs() > PI + 0.01 {
        turn -= TAU.copysign(turn);
    }
    (1..=STEPS)
        .map(|step| {
            let angle = start + turn * f32::from(step) / f32::from(STEPS);
            at(
                center.x + radius * angle.cos(),
                center.y + radius * angle.sin(),
            )
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: Point, b: Point) -> bool {
        (a.x - b.x).abs() < 0.01 && (a.y - b.y).abs() < 0.01
    }

    #[test]
    fn every_icon_stays_in_its_grid() {
        for icon in [
            TERMINAL, JOURNAL, SETTINGS, DRAWING, BATTERY, USB, ALERT, POWER_OFF, REBOOT, BACK,
            ERASE, LEFT, RIGHT, UP, DOWN, ADD, TRASH, PAUSE, PLAY, SUN, VIBRATION, SOUND, MUTE,
            OPEN, CLOUD, WEATHER, RAIN, SNOW, STORM, FOG, SEARCH, WINDOWS, LOCK,
        ] {
            let lines = parse(&icon.path);
            let moves = icon.path.matches(['M', 'm']).count();
            assert_eq!(lines.len(), moves, "{}", icon.path);
            for p in lines.iter().flatten() {
                assert!(
                    (1.0..=23.0).contains(&p.x) && (1.0..=23.0).contains(&p.y),
                    "{p:?} dans {}",
                    icon.path
                );
            }
        }
    }

    #[test]
    fn closed_paths_return_to_their_start() {
        let lines = parse("M9 6h11v12H9l-6-6Z");
        let expected = [(9, 6), (20, 6), (20, 18), (9, 18), (3, 12), (9, 6)];
        let expected = expected.map(|(x, y): (i8, i8)| at(x.into(), y.into()));
        assert_eq!(lines, [expected]);
    }

    #[test]
    fn arcs_follow_the_svg_flags() {
        // Quart de cercle vers la droite puis le bas : il passe par (0,71 ; 0,29).
        let quarter = arc(at(0.0, 0.0), at(1.0, 1.0), 1.0, false, true);
        assert!(
            close(
                quarter.get(11).copied().unwrap_or_default(),
                at(0.707, 0.293)
            ),
            "{:?}",
            quarter.get(11).copied().unwrap_or_default()
        );
        let long = arc(at(7.0, 6.5), at(17.0, 6.5), 8.0, true, false);
        assert!(long.iter().any(|p| p.y > 20.0), "{long:?}");
        assert!(long.last().is_some_and(|p| close(*p, at(17.0, 6.5))));
    }

    #[test]
    fn reads_the_icon_of_an_app() {
        let svg = r#"<svg stroke-width="2"><path fill="none" d="M4 6h16"/><circle r="2.5" cx="17" cy="18"/></svg>"#;
        assert_eq!(Icon::from_svg(svg), Some(icon("M4 6h16", 17.0, 18.0, 2.5)));
        assert_eq!(
            Icon::from_svg(r#"<path d="M4 6h16"/>"#),
            Some(sign("M4 6h16"))
        );
        for bad in [
            "",
            "<path d=\"M4",
            "<path d=\"Q\"/>",
            "<path d=\"M0 0h99\"/>",
        ] {
            assert_eq!(Icon::from_svg(bad), None, "{bad}");
        }
    }

    #[test]
    fn unknown_commands_stop_without_panic() {
        for path in ["M", "M1", "Z", "Q1 2", "M1 1 é", "M1 1 C 1"] {
            parse(path);
        }
    }
}
