//! Familles d'applis : elles rangent la liste complète, et donnent sa couleur à chaque icône.

use appli::{
    canvas::{Canvas, Rect, at},
    icons::{self, Icon},
    theme::{self, Color},
};

/// Les deux encres d'une icône posée sur une couleur.
pub const INK: Color = Color::Exact([0x14, 0x17, 0x1a]);

/// Jaune, bleu et rose du design system, les mêmes de nuit et de jour.
pub const YELLOW: Color = Color::Exact([0xff, 0xd2, 0x3f]);
pub const BLUE: Color = Color::Exact([0x5c, 0xc8, 0xde]);
pub const PINK: Color = Color::Exact([0xff, 0xa3, 0xb1]);
/// Presque blanc, et plus sombre de jour : il se perdrait sur un fond clair.
pub const WHITE: Color = Color::Theme([0xee, 0xf2, 0xf4], [0xc3, 0xce, 0xd4]);
const GREY: Color = Color::Exact([0xaa, 0xb5, 0xbd]);

/// Une famille d'applis.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Family {
    Daily,
    Listen,
    Play,
    Phone,
    Others,
}

impl Family {
    /// Toutes, dans l'ordre de la liste complète.
    pub const ALL: [Self; 5] = [
        Self::Daily,
        Self::Listen,
        Self::Play,
        Self::Phone,
        Self::Others,
    ];

    pub const fn name(self) -> &'static str {
        match self {
            Self::Daily => "Quotidien",
            Self::Listen => "Écouter et lire",
            Self::Play => "Jouer et créer",
            Self::Phone => "Téléphone",
            Self::Others => "Autres",
        }
    }

    /// Le fond de ses icônes.
    pub const fn paper(self) -> Color {
        match self {
            Self::Daily => YELLOW,
            Self::Listen => BLUE,
            Self::Play => PINK,
            Self::Phone => WHITE,
            Self::Others => GREY,
        }
    }

    /// La famille que dit le paquet d'une appli. Celles d'avant les familles n'en disent rien :
    /// on connaît les nôtres.
    pub fn of(id: &str, declared: &str) -> Self {
        match declared {
            "quotidien" => Self::Daily,
            "ecouter" => Self::Listen,
            "jouer" => Self::Play,
            "telephone" => Self::Phone,
            "" => match id {
                "horloge" | "reveil" | "meteo" | "calculatrice" | "bloc-notes" | "listes"
                | "dictaphone" => Self::Daily,
                "musique" | "radio" | "lecture" | "rythme" => Self::Listen,
                "snake" | "rapiece" | "demineur" => Self::Play,
                "magasin" | "depot" => Self::Phone,
                _ => Self::Others,
            },
            _ => Self::Others,
        }
    }
}

/// Une icône sur sa couleur.
pub fn tile(canvas: &mut Canvas, place: Rect, icon: &Icon, paper: Color) {
    canvas.rounded(place, theme::RADIUS.min(place.w * 0.28), paper);
    // Des unités entières : l'icône reste nette.
    let side = 2.0 * (place.w * 0.25).round();
    let center = place.center();
    let corner = at(center.x - side / 2.0, center.y - side / 2.0);
    icons::draw(canvas, icon, corner, side, INK);
}

/// La pastille d'une appli ouverte mord le coin de son icône, comme dans le logo.
pub fn dot(canvas: &mut Canvas, place: Rect, behind: Color) {
    let corner = at(place.x + place.w, place.y);
    canvas.disc(corner, 9.0, behind);
    canvas.disc(corner, 5.0, theme::PATCH);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_app_says_its_family_and_ours_are_known() {
        assert_eq!(Family::of("radio", ""), Family::Listen);
        assert_eq!(Family::of("radio", "jouer"), Family::Play);
        assert_eq!(Family::of("radio", "cuisine"), Family::Others);
        assert_eq!(Family::of("inconnue", ""), Family::Others);
    }
}
