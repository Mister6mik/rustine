//! Couleurs et tailles du design system.
//!
//! Une appli nomme ses couleurs par leur rôle. La toile choisit la teinte, de nuit ou de
//! jour, selon le réglage du téléphone.

/// Rouge, vert, bleu.
pub type Rgb = [u8; 3];

/// Une couleur à dessiner.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Color {
    /// Un rôle du thème : sa teinte de nuit, puis celle de jour.
    Theme(Rgb, Rgb),
    /// Une teinte précise, la même de nuit et de jour.
    Exact(Rgb),
}

impl Color {
    /// Sa teinte, de jour ou de nuit.
    #[must_use]
    pub const fn rgb(self, day: bool) -> Rgb {
        match self {
            Self::Theme(_, color) if day => color,
            Self::Theme(color, _) | Self::Exact(color) => color,
        }
    }
}

const fn theme(night: u32, day: u32) -> Color {
    const fn rgb(color: u32) -> Rgb {
        let [_, red, green, blue] = color.to_be_bytes();
        [red, green, blue]
    }
    Color::Theme(rgb(night), rgb(day))
}

/// Fond de l'écran.
pub const BACKGROUND: Color = theme(0x14_17_1a, 0xe9_ee_f0);
/// Tuiles, listes et plateau.
pub const SURFACE: Color = theme(0x1e_23_27, 0xff_ff_ff);
/// Éléments posés sur une surface.
pub const SURFACE_HIGH: Color = theme(0x2a_30_36, 0xd5_de_e2);
/// Trait fin entre deux éléments.
pub const LINE: Color = theme(0x3a_42_49, 0xb9_c4_ca);
/// Bord d'un bouton secondaire.
pub const OUTLINE: Color = theme(0x87_92_9a, 0x5f_6b_74);
/// Texte.
pub const TEXT: Color = theme(0xee_f2_f4, 0x14_17_1a);
/// Texte secondaire.
pub const TEXT_SOFT: Color = theme(0xaa_b5_bd, 0x47_53_5c);
/// La pastille : elle marque ce qui est actif, jamais un décor.
pub const PATCH: Color = theme(0xff_6b_2c, 0xbd_3a_08);
/// Texte posé sur une pastille.
pub const ON_PATCH: Color = theme(0x14_17_1a, 0xff_ff_ff);
/// Batterie faible.
pub const GLUE: Color = theme(0xff_d2_3f, 0x7a_5a_00);
/// En charge, USB branché.
pub const VALVE: Color = theme(0x5c_c8_de, 0x0b_64_78);
/// Action qui perd quelque chose.
pub const DANGER: Color = theme(0xff_a3_b1, 0xa3_12_3a);

/// Rayon des touches.
pub const RADIUS_SMALL: f32 = 6.0;
/// Rayon des tuiles et des boutons.
pub const RADIUS: f32 = 14.0;
/// Marge des côtés de l'écran.
pub const MARGIN: f32 = 16.0;

/// Taille du texte, choisie pour tout le téléphone.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Size {
    /// Celle de la maquette.
    #[default]
    Normal,
    /// Un quart de plus.
    Large,
    /// Moitié de plus.
    Largest,
}

impl Size {
    /// Toutes, de la plus petite à la plus grande.
    pub const ALL: [Self; 3] = [Self::Normal, Self::Large, Self::Largest];

    /// Ce par quoi le texte est multiplié.
    #[must_use]
    pub const fn factor(self) -> f32 {
        match self {
            Self::Normal => 1.0,
            Self::Large => 1.25,
            Self::Largest => 1.5,
        }
    }
}

/// Aspect choisi pour tout le téléphone, système et applis.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Look {
    /// Vrai pour les couleurs de jour.
    pub day: bool,
    /// Taille du texte.
    pub size: Size,
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Contraste entre deux teintes, de 1 à 21, selon les règles WCAG.
    fn contrast(a: Rgb, b: Rgb) -> f64 {
        let light = |color: Rgb| {
            let [r, g, b] = color.map(|value| {
                let value = f64::from(value) / 255.0;
                if value <= 0.04045 {
                    value / 12.92
                } else {
                    ((value + 0.055) / 1.055).powf(2.4)
                }
            });
            0.2126 * r + 0.7152 * g + 0.0722 * b + 0.05
        };
        let (a, b) = (light(a), light(b));
        a.max(b) / a.min(b)
    }

    #[test]
    fn text_is_readable_night_and_day() {
        for day in [false, true] {
            for paper in [BACKGROUND, SURFACE] {
                for ink in [TEXT, TEXT_SOFT, GLUE, VALVE, DANGER] {
                    let found = contrast(ink.rgb(day), paper.rgb(day));
                    assert!(found >= 4.5, "{ink:?} sur {paper:?} : {found}");
                }
                assert!(contrast(OUTLINE.rgb(day), paper.rgb(day)) >= 3.0);
            }
            assert!(contrast(ON_PATCH.rgb(day), PATCH.rgb(day)) >= 4.5);
        }
    }
}
