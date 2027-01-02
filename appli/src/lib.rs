//! Tout ce qu'il faut pour écrire une appli Rustine.
//!
//! Une appli est un programme à part, qui dessine dans la zone sous l'en-tête : 360 unités
//! de large, et 692 de haut sur le Wiko. Elle fournit le trait [`Program`](program::Program), puis appelle
//! [`run`]. L'interface de Rustine se sert des mêmes outils de dessin.
//!
//! ```no_run
//! use appli::{canvas::{Canvas, at}, program::{Header, Program, System}, text, theme};
//!
//! struct Hello;
//!
//! impl Program for Hello {
//!     fn header(&self) -> Header {
//!         Header::new("Bonjour")
//!     }
//!     fn draw(&mut self, canvas: &mut Canvas, _full: bool) {
//!         canvas.clear(theme::BACKGROUND);
//!         canvas.text(at(16.0, 16.0), text::TITLE, theme::TEXT, "Bonjour !");
//!     }
//! }
//!
//! fn main() -> std::process::ExitCode {
//!     appli::run(Hello)
//! }
//! ```

pub mod alarm;
pub mod audio;
pub mod canvas;
pub mod clock;
pub mod dial;
pub mod dialog;
mod emoji;
pub mod file;
pub mod icons;
pub mod keyboard;
pub mod program;
pub mod protocol;
pub mod scroll;
pub mod text;
pub mod theme;
pub mod units;
pub mod widgets;

pub use program::run;
