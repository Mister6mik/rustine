//! Ce que l'interface attend d'une appli.
//!
//! L'interface dessine la barre d'état et l'en-tête : on peut ainsi toujours sortir.
//! L'appli occupe le reste. Une future appli `.rustine`, qui tourne dans son propre
//! programme, n'aura qu'à fournir ce trait.

use std::{os::fd::BorrowedFd, time::Instant};

use crate::{canvas::Canvas, icons::Icon, phone::Phone, widgets::Touch};

/// Encoche du Wiko : zone invisible, centrée en haut de l'écran.
#[cfg(test)]
pub const NOTCH_WIDTH: f32 = 96.0;
const NOTCH_HEIGHT: f32 = 32.0;

/// Hauteur de la barre d'état, qui occupe les deux côtés de l'encoche.
pub const BAR: f32 = NOTCH_HEIGHT.max(32.0);

/// Haut de la zone d'une appli, sous la barre d'état et l'en-tête (56).
pub const TOP: f32 = BAR + 56.0;

/// Une appli de l'écran d'accueil.
pub trait App {
    fn name(&self) -> &'static str;
    fn icon(&self) -> Icon;

    /// Vrai si l'appli travaille même cachée : sa tuile porte alors une pastille.
    ///
    /// Une appli affichée qui cesse de tourner ramène à l'accueil.
    fn is_running(&self) -> bool {
        false
    }

    /// L'appli va être affichée.
    fn open(&mut self) {}

    /// L'appli n'est plus affichée.
    fn close(&mut self) {}

    fn touch(&mut self, touch: Touch, phone: &mut Phone);

    /// Dessine ce qui a changé, ou tout si `full`. La zone est alors déjà effacée.
    fn draw(&mut self, canvas: &mut Canvas, phone: &Phone, full: bool);

    /// Moment où `tick` doit être appelé.
    fn deadline(&self) -> Option<Instant> {
        None
    }

    fn tick(&mut self) {}

    /// Descripteur à surveiller : `read` est appelé quand il est lisible.
    fn descriptor(&self) -> Option<BorrowedFd<'_>> {
        None
    }

    fn read(&mut self) {}
}
