//! Les huit ciels, et leur affiche : la couleur fait comprendre le temps avant les mots.

use std::f32::consts::PI;

use appli::{
    canvas::{Canvas, Point, Rect, at},
    icons::{self, Icon},
    text::{self, Face, Style},
    theme::{self, Color},
};

use crate::forecast::{Forecast, Moment, Sun, degrees};

/// Hauteur de l'affiche.
pub const HEIGHT: f32 = 288.0;
/// Centre et rayons de la course du soleil.
const CENTER: Point = at(164.0, 248.0);
const REACH: (f32, f32) = (132.0, 78.0);
/// Points de cette course, sans compter le premier.
const STEPS: u8 = 24;

/// Un temps, tel que l'affiche le montre.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sky {
    Clear,
    Broken,
    Overcast,
    Fog,
    Rain,
    Snow,
    Storm,
    ClearNight,
}

const fn exact(color: u32) -> Color {
    let [_, red, green, blue] = color.to_be_bytes();
    Color::Exact([red, green, blue])
}

const INK: Color = exact(0x14_17_1a);
const LIGHT: Color = exact(0xee_f2_f4);
const YELLOW: Color = exact(0xff_d2_3f);
const GREY: Color = exact(0xb9_c4_ca);
const NIGHT: Color = exact(0x0b_64_78);
/// La pastille garde sa teinte de nuit : le fond de l'affiche ne suit pas le thème.
const PATCH: Color = exact(0xff_6b_2c);

/// Couleurs d'une affiche.
struct Palette {
    paper: Color,
    ink: Color,
    /// Points où le soleil n'est pas encore passé.
    faded: Color,
}

impl Sky {
    /// Traduit un code de l'Organisation météorologique mondiale.
    pub fn new(code: u8, night: bool) -> Self {
        match code {
            0..=2 if night => Self::ClearNight,
            0 => Self::Clear,
            1 | 2 => Self::Broken,
            45 | 48 => Self::Fog,
            51..=67 | 80..=82 => Self::Rain,
            71..=77 | 85 | 86 => Self::Snow,
            95..=99 => Self::Storm,
            _ => Self::Overcast,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Clear => "Ensoleillé",
            Self::Broken => "Éclaircies",
            Self::Overcast => "Couvert",
            Self::Fog => "Brouillard",
            Self::Rain => "Pluie",
            Self::Snow => "Neige",
            Self::Storm => "Orage",
            Self::ClearNight => "Nuit claire",
        }
    }

    pub fn icon(self) -> Icon {
        match self {
            Self::Clear => icons::SUN,
            Self::Broken => icons::WEATHER,
            Self::Overcast => icons::CLOUD,
            Self::Fog => icons::FOG,
            Self::Rain => icons::RAIN,
            Self::Snow => icons::SNOW,
            Self::Storm => icons::STORM,
            Self::ClearNight => icons::MOON,
        }
    }

    fn palette(self, night: bool) -> Palette {
        let falling = matches!(self, Self::Rain | Self::Snow);
        let (paper, ink, faded) = match self {
            _ if night && falling => (NIGHT, LIGHT, 0x4f_96_a6),
            Self::Storm | Self::ClearNight => (NIGHT, LIGHT, 0x4f_96_a6),
            Self::Clear | Self::Broken => (YELLOW, INK, 0xb8_90_1a),
            Self::Overcast | Self::Fog => (GREY, INK, 0x7c_8a_93),
            Self::Rain => (exact(0x5c_c8_de), INK, 0x2f_8e_a3),
            Self::Snow => (LIGHT, INK, 0x9a_a7_af),
        };
        Palette {
            paper,
            ink,
            faded: exact(faded),
        }
    }

    /// L'affiche ne suit pas la taille du texte : ses mots sont déjà grands, et comptés.
    pub fn draw_poster(
        self,
        canvas: &mut Canvas,
        corner: Point,
        forecast: &Forecast,
        moment: Moment,
        now: i64,
    ) {
        let sun = forecast.sun(now);
        let Palette { paper, ink, faded } = self.palette(sun.is_some_and(|sun| sun.night));
        canvas.rounded(
            Rect::new(corner.x, corner.y, 328.0, HEIGHT),
            theme::RADIUS,
            paper,
        );
        let from = |x: f32, y: f32| at(corner.x + x, corner.y + y);
        self.draw_weather(canvas, corner, (paper, ink));

        let small = text::DETAIL.exactly(1.0);
        if let Some(sun) = sun {
            let done = progress(sun, now);
            // Au-dessus d'un ciel clair, le soleil grandit en montant.
            let (radius, ring) = match self {
                Self::Clear => (12.0 + 14.0 * (PI * done).sin(), ink),
                Self::Broken | Self::Overcast | Self::Fog => (13.0, ink),
                _ => (12.0, paper),
            };
            let patch = on_course(done);
            for step in 0..=STEPS {
                let part = f32::from(step) / f32::from(STEPS);
                let point = on_course(part);
                let size = if step % 6 == 0 { 5.0 } else { 3.0 };
                if (point.x - patch.x).hypot(point.y - patch.y) > radius + size {
                    let color = if part < done { ink } else { faded };
                    canvas.disc(from(point.x, point.y), size, color);
                }
            }
            canvas.disc(from(patch.x, patch.y), radius + 4.0, ring);
            canvas.disc(from(patch.x, patch.y), radius, PATCH);
            let (start, end) = (forecast.clock(sun.start), forecast.clock(sun.end));
            let width = canvas.measure_figures(small, &end);
            canvas.figures(from(16.0, 258.0), small, ink, &start);
            canvas.figures(from(312.0 - width, 258.0), small, ink, &end);
        }

        let title = text::TITLE.exactly(1.0);
        canvas.text(from(16.0, 12.0), title, ink, self.name());
        let figure = degrees(moment.temperature);
        canvas.text(from(12.0, 44.0), text::HOUR, ink, &figure);
        let feels = format!("Ressenti {}", degrees(moment.feels));
        canvas.text(from(16.0, 124.0), text::BODY.exactly(1.0), ink, &feels);
    }

    /// Le dessin du temps, en haut à droite. Des formes pleines, sans dégradé.
    fn draw_weather(self, canvas: &mut Canvas, corner: Point, (paper, ink): (Color, Color)) {
        let from = |x: f32, y: f32| at(corner.x + x, corner.y + y);
        let dark = paper == NIGHT;
        match self {
            // Le soleil suffit.
            Self::Clear => {}
            Self::Broken => cloud(canvas, from(190.0, 28.0), 1.0, LIGHT),
            Self::Overcast => {
                cloud(canvas, from(206.0, 14.0), 0.8, exact(0x5f_6b_74));
                cloud(canvas, from(176.0, 44.0), 0.95, LIGHT);
            }
            Self::Fog => {
                for (left, y, right) in [
                    (206.0, 40.0, 300.0),
                    (186.0, 66.0, 270.0),
                    (214.0, 92.0, 306.0),
                    (192.0, 118.0, 282.0),
                ] {
                    canvas.stroke(&[from(left, y), from(right, y)], 12.0, LIGHT);
                }
            }
            Self::Rain => {
                cloud(canvas, from(186.0, 20.0), 1.0, LIGHT);
                for (x, y) in FALLING {
                    let drop = [from(x + 4.0, y - 8.0), from(x - 4.0, y + 12.0)];
                    canvas.stroke(&drop, 6.0, ink);
                }
            }
            Self::Snow => {
                cloud(canvas, from(186.0, 20.0), 1.0, GREY);
                for (x, y) in FALLING {
                    let color = if dark { LIGHT } else { NIGHT };
                    canvas.disc(from(x, y), 5.0, color);
                }
            }
            Self::Storm => {
                cloud(canvas, from(186.0, 20.0), 1.0, LIGHT);
                let bolt = [
                    (254.0, 84.0),
                    (234.0, 118.0),
                    (260.0, 118.0),
                    (244.0, 150.0),
                ];
                canvas.stroke(&bolt.map(|(x, y)| from(x, y)), 8.0, YELLOW);
            }
            Self::ClearNight => {
                canvas.disc(from(254.0, 70.0), 42.0, LIGHT);
                canvas.disc(from(276.0, 56.0), 36.0, paper);
                for (x, y, radius) in [
                    (190.0, 40.0, 3.0),
                    (300.0, 112.0, 3.0),
                    (206.0, 120.0, 2.0),
                    (296.0, 60.0, 2.0),
                ] {
                    canvas.disc(from(x, y), radius, LIGHT);
                }
            }
        }
    }
}

/// Gouttes et flocons, sous le nuage.
const FALLING: [(f32, f32); 5] = [
    (212.0, 116.0),
    (240.0, 116.0),
    (268.0, 116.0),
    (226.0, 144.0),
    (254.0, 144.0),
];

/// Trois disques et un rectangle.
fn cloud(canvas: &mut Canvas, corner: Point, scale: f32, color: Color) {
    for (x, y, radius) in [(28.0, 52.0, 24.0), (62.0, 36.0, 34.0), (98.0, 50.0, 26.0)] {
        let center = at(corner.x + x * scale, corner.y + y * scale);
        canvas.disc(center, radius * scale, color);
    }
    let base = Rect::new(
        corner.x + 28.0 * scale,
        corner.y + 40.0 * scale,
        70.0 * scale,
        36.0 * scale,
    );
    canvas.fill(base, color);
}

/// Part du chemin faite, de 0 à 1.
fn progress(sun: Sun, now: i64) -> f32 {
    // Une journée tient sans perte dans un f32.
    #[allow(clippy::cast_precision_loss)]
    let part = (now - sun.start) as f32 / (sun.end - sun.start).max(1) as f32;
    part.clamp(0.0, 1.0)
}

/// Point de la course, du lever à gauche au coucher à droite.
fn on_course(part: f32) -> Point {
    let angle = PI * (1.0 - part);
    at(
        CENTER.x + REACH.0 * angle.cos(),
        CENTER.y - REACH.1 * angle.sin(),
    )
}

/// Chiffres d'un graphique.
pub const FIGURE: Style = Style {
    face: Face::SemiBold,
    ..text::STATUS
};
