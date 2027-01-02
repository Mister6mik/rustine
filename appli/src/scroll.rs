//! Une page plus haute que l'écran, que le doigt fait défiler.

use crate::{
    canvas::{Point, Rect, at},
    widgets::{Phase, Touch},
};

/// Le doigt peut trembler d'autant sans faire défiler.
const SLACK: f32 = 8.0;

/// Doigt posé sur la page.
#[derive(Clone, Copy, Debug)]
struct Drag {
    finger: usize,
    /// Où il s'est posé.
    start: Point,
    /// Défilement à ce moment.
    offset: f32,
    moved: bool,
}

/// Défilement d'une page, et doigt qui la touche.
#[derive(Debug, Default)]
pub struct Scroll {
    offset: f32,
    drag: Option<Drag>,
}

impl Scroll {
    /// De combien la page est remontée.
    #[must_use]
    pub fn offset(&self) -> f32 {
        self.offset
    }

    /// Point de la page tenu par un doigt qui ne la fait pas défiler : l'élément dessous est à
    /// montrer pressé.
    #[must_use]
    pub fn held(&self) -> Option<Point> {
        let drag = self.drag.filter(|drag| !drag.moved)?;
        Some(at(drag.start.x, drag.start.y + drag.offset))
    }

    /// Oublie le doigt, par exemple quand la page est cachée.
    pub fn release(&mut self) {
        self.drag = None;
    }

    /// Remonte la page d'autant. À l'écran de s'arrêter à sa fin.
    pub fn jump(&mut self, offset: f32) {
        self.offset = offset.max(0.0);
    }

    /// Suit un doigt posé dans `window`, sur une page haute de `height`. Renvoie le point de
    /// la page qu'un simple appui a touché.
    pub fn touch(&mut self, touch: Touch, window: Rect, height: f32) -> Option<Point> {
        match (touch.phase, self.drag) {
            (Phase::Down, None) if window.contains(touch.at) => {
                self.drag = Some(Drag {
                    finger: touch.finger,
                    start: touch.at,
                    offset: self.offset,
                    moved: false,
                });
            }
            (Phase::Move, Some(mut drag)) if drag.finger == touch.finger => {
                let distance = touch.at.y - drag.start.y;
                drag.moved |= distance.abs() > SLACK || (touch.at.x - drag.start.x).abs() > SLACK;
                self.drag = Some(drag);
                if drag.moved {
                    self.offset = (drag.offset - distance).clamp(0.0, (height - window.h).max(0.0));
                }
            }
            (Phase::Up, Some(drag)) if drag.finger == touch.finger => {
                let held = self.held();
                self.drag = None;
                return held;
            }
            _ => {}
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_drag_scrolls_and_a_tap_chooses() {
        let window = Rect::new(0.0, 0.0, 360.0, 100.0);
        let mut scroll = Scroll::default();
        let mut finger = |phase, y| {
            let touch = Touch {
                finger: 0,
                phase,
                at: at(50.0, y),
            };
            (scroll.touch(touch, window, 150.0), scroll.offset())
        };
        finger(Phase::Down, 90.0);
        assert_eq!(finger(Phase::Move, 60.0), (None, 30.0));
        // La page s'arrête à sa fin, et ce glissement n'est pas un appui.
        assert_eq!(finger(Phase::Move, 10.0), (None, 50.0));
        assert_eq!(finger(Phase::Up, 10.0), (None, 50.0));
        finger(Phase::Down, 20.0);
        finger(Phase::Move, 23.0);
        assert_eq!(finger(Phase::Up, 23.0), (Some(at(50.0, 70.0)), 50.0));
    }
}
