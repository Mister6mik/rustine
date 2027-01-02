//! Le son du téléphone, sans bibliothèque : la carte ALSA du noyau, et quelques notes.

mod blend;
pub mod control;
mod pcm;
mod player;
mod speaker;
mod tone;

pub use player::Player;
pub use speaker::{CHOICE, Route, Speaker};
pub use tone::{LOUDEST, Sound};
