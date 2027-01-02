//! Gestes qui partent d'un bord de l'écran : revenir, et rentrer à l'accueil.
//!
//! Un doigt posé au bord attend un peu avant d'être confié à l'appli. S'il glisse vers le
//! milieu, c'est un geste. Sinon, l'appli le reçoit comme si de rien n'était.

use std::time::Duration;

use appli::canvas::Point;

use crate::app::TOP;

/// Largeur de la bande qui écoute, à gauche et en bas.
const LEFT: f32 = 16.0;
const BOTTOM: f32 = 12.0;
/// Mouvement qui suffit à reconnaître le geste. L'écran suit alors le doigt.
pub const BEGUN: f32 = 12.0;
/// Écart dans une autre direction qui rend le doigt à l'appli.
const ASTRAY: f32 = 12.0;
/// Un doigt immobile est confié à l'appli après ce temps : il tient peut-être une touche.
pub const PATIENCE: Duration = Duration::from_millis(250);

/// Un bord qui écoute.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Edge {
    /// Vers la droite : revenir.
    Left,
    /// Vers le haut : rentrer à l'accueil.
    Bottom,
}

/// Ce qu'on sait d'un doigt parti d'un bord.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    Unsure,
    Gesture,
    /// Ce n'est pas un geste : le doigt est pour l'appli.
    Ordinary,
}

impl Edge {
    /// Le bord touché, sur un écran de cette hauteur.
    pub fn at(point: Point, height: f32) -> Option<Self> {
        if point.y >= height - BOTTOM {
            Some(Self::Bottom)
        } else {
            (point.x < LEFT && point.y >= TOP).then_some(Self::Left)
        }
    }

    pub fn judge(self, start: Point, now: Point) -> Verdict {
        let (right, down) = (now.x - start.x, now.y - start.y);
        let (along, across) = match self {
            Self::Left => (right, down.abs()),
            Self::Bottom => (-down, right.abs()),
        };
        if along >= BEGUN && across < along {
            Verdict::Gesture
        } else if along < -ASTRAY || (across > ASTRAY && across > along) {
            Verdict::Ordinary
        } else {
            Verdict::Unsure
        }
    }
}

#[cfg(test)]
mod tests {
    use appli::canvas::at;

    use super::*;

    #[test]
    fn only_a_straight_slide_from_an_edge_is_a_gesture() {
        let edge = |x, y| Edge::at(at(x, y), 780.0);
        assert_eq!(edge(10.0, 400.0), Some(Edge::Left));
        assert_eq!(edge(10.0, 60.0), None, "la flèche de l'en-tête");
        assert_eq!(edge(16.0, 400.0), None);
        assert_eq!(edge(5.0, 775.0), Some(Edge::Bottom));
        let left = |x, y| Edge::Left.judge(at(4.0, 400.0), at(x, y));
        assert_eq!(left(12.0, 405.0), Verdict::Unsure);
        assert_eq!(left(30.0, 410.0), Verdict::Gesture);
        assert_eq!(left(10.0, 420.0), Verdict::Ordinary);
        let bottom = |x, y| Edge::Bottom.judge(at(200.0, 776.0), at(x, y));
        assert_eq!(bottom(210.0, 750.0), Verdict::Gesture);
        assert_eq!(bottom(240.0, 770.0), Verdict::Ordinary);
    }
}
