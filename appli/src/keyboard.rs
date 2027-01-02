//! Clavier AZERTY tactile, pour le terminal, pour du texte ou pour un mot de passe.

use std::time::{Duration, Instant};

use crate::{
    canvas::{Canvas, Point, Rect, WIDTH, at},
    icons::{self, Icon},
    text,
    theme::{self, Color},
    widgets::{Phase, Touch},
};

/// Hauteur du clavier.
pub const HEIGHT: f32 = 272.0;
const KEY_HEIGHT: f32 = 48.0;
const GAP: f32 = 4.0;
const PADDING: (f32, f32) = (4.0, 8.0);
/// Délai avant répétition, puis entre deux répétitions.
const REPEAT_AFTER: Duration = Duration::from_millis(400);
const REPEAT_EVERY: Duration = Duration::from_millis(60);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Key {
    Char(char),
    Escape,
    Tab,
    Control,
    Left,
    Up,
    Down,
    Right,
    Shift,
    Erase,
    /// Change de disposition.
    Switch(Layout),
    Space,
    Enter,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Layout {
    #[default]
    Letters,
    Digits,
    Accents,
    /// Les signes qui manquent au clavier d'un mot de passe.
    Symbols,
}

/// À quoi sert le clavier : sa première rangée en dépend.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Purpose {
    /// Touches spéciales et flèches.
    #[default]
    Terminal,
    /// Lettres accentuées.
    Prose,
    /// Chiffres.
    Password,
    /// Comme un mot de passe, avec une barre oblique à la place de l'espace.
    Address,
}

/// État de Maj et de Ctrl.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Modifier {
    #[default]
    Off,
    /// Pour la prochaine touche seulement.
    Once,
    Locked,
}

impl Modifier {
    fn next(self, lockable: bool) -> Self {
        match self {
            Self::Off => Self::Once,
            Self::Once if lockable => Self::Locked,
            Self::Once | Self::Locked => Self::Off,
        }
    }

    fn used(&mut self) {
        if *self == Self::Once {
            *self = Self::Off;
        }
    }
}

/// Le clavier et les touches enfoncées.
#[derive(Debug, Default)]
pub struct Keyboard {
    purpose: Purpose,
    layout: Layout,
    shift: Modifier,
    control: Modifier,
    /// Touche tenue par chaque doigt.
    held: Vec<(usize, Key)>,
    /// Touche répétée tant qu'elle est tenue, et prochain envoi.
    repeat: Option<(usize, Key, Instant)>,
}

impl Keyboard {
    /// Clavier pour écrire du texte : les lettres accentuées sont sur la première rangée.
    #[must_use]
    pub fn prose() -> Self {
        Self {
            purpose: Purpose::Prose,
            ..Self::default()
        }
    }

    /// Clavier pour un mot de passe : les chiffres sont sur la première rangée, et aucune
    /// touche n'est en couleur, car l'action principale est un bouton de l'écran.
    #[must_use]
    pub fn password() -> Self {
        Self {
            purpose: Purpose::Password,
            ..Self::default()
        }
    }

    /// Clavier pour une adresse internet.
    #[must_use]
    pub fn address() -> Self {
        Self {
            purpose: Purpose::Address,
            ..Self::default()
        }
    }

    /// Vrai si l'action principale est un bouton de l'écran.
    fn is_quiet(&self) -> bool {
        matches!(self.purpose, Purpose::Password | Purpose::Address)
    }

    /// Traite un toucher et renvoie ce qu'il faut envoyer au programme.
    pub fn handle(&mut self, touch: Touch, top: f32) -> Vec<u8> {
        match touch.phase {
            Phase::Down => {
                let Some(key) = self.key_at(touch.at, top) else {
                    return Vec::new();
                };
                self.held.push((touch.finger, key));
                if matches!(
                    key,
                    Key::Erase | Key::Left | Key::Right | Key::Up | Key::Down
                ) {
                    self.repeat = Some((touch.finger, key, Instant::now() + REPEAT_AFTER));
                }
                self.press(key)
            }
            Phase::Move => Vec::new(),
            Phase::Up => {
                self.held.retain(|(finger, _)| *finger != touch.finger);
                self.repeat = self.repeat.filter(|(finger, ..)| *finger != touch.finger);
                Vec::new()
            }
        }
    }

    /// Oublie les doigts posés, par exemple quand l'écran change.
    pub fn release(&mut self) {
        self.held.clear();
        self.repeat = None;
    }

    /// Prochaine répétition.
    #[must_use]
    pub fn deadline(&self) -> Option<Instant> {
        self.repeat.map(|(_, _, when)| when)
    }

    /// Répète la touche tenue si c'est l'heure.
    pub fn tick(&mut self) -> Vec<u8> {
        match &mut self.repeat {
            Some((_, key, when)) if *when <= Instant::now() => {
                *when = Instant::now() + REPEAT_EVERY;
                let key = *key;
                self.press(key)
            }
            _ => Vec::new(),
        }
    }

    fn press(&mut self, key: Key) -> Vec<u8> {
        let bytes: &[u8] = match key {
            Key::Char(c) => return self.type_character(c),
            Key::Space => return self.type_character(' '),
            Key::Escape => b"\x1b",
            Key::Tab => b"\t",
            Key::Left => b"\x1b[D",
            Key::Up => b"\x1b[A",
            Key::Down => b"\x1b[B",
            Key::Right => b"\x1b[C",
            Key::Erase => b"\x7f",
            Key::Enter => b"\r",
            Key::Control => {
                self.control = self.control.next(false);
                b""
            }
            Key::Shift => {
                self.shift = self.shift.next(true);
                b""
            }
            Key::Switch(layout) => {
                self.layout = layout;
                b""
            }
        };
        bytes.to_vec()
    }

    fn type_character(&mut self, c: char) -> Vec<u8> {
        let shifted = self.shift != Modifier::Off;
        let control = self.control != Modifier::Off;
        self.shift.used();
        self.control.used();
        if control {
            return match c {
                ' ' => vec![0],
                // Ctrl+C vaut 3, car C est la troisième lettre, en majuscule ou non.
                '@'..='~' => u8::try_from(c).map(|c| c & 0x1f).into_iter().collect(),
                _ => Vec::new(),
            };
        }
        let text: String = if shifted {
            c.to_uppercase().collect()
        } else {
            c.into()
        };
        text.into_bytes()
    }

    /// Touche sous le doigt. L'espace entre deux touches appartient à la plus proche.
    fn key_at(&self, point: Point, top: f32) -> Option<Key> {
        self.keys(top)
            .into_iter()
            .find(|(rect, _)| rect.inset(-GAP / 2.0).contains(point))
            .map(|(_, key)| key)
    }

    /// Toutes les touches affichées et leur place.
    fn keys(&self, top: f32) -> Vec<(Rect, Key)> {
        let characters = |row: &str| row.chars().map(|c| (1.0, Key::Char(c))).collect();
        let first = match self.purpose {
            Purpose::Prose => characters("éèêàâçùîô?"),
            Purpose::Password | Purpose::Address => characters("1234567890"),
            Purpose::Terminal => {
                let mut first = vec![(1.0, Key::Escape), (1.0, Key::Tab), (1.0, Key::Control)];
                first.extend("/-|".chars().map(|c| (1.0, Key::Char(c))));
                first.extend([Key::Left, Key::Up, Key::Down, Key::Right].map(|key| (1.0, key)));
                first
            }
        };
        let password = self.is_quiet();
        let wide = if self.purpose == Purpose::Address {
            Key::Char('/')
        } else {
            Key::Space
        };

        let (second, third, fourth, comma) = match self.layout {
            Layout::Letters => {
                let side = if password { '-' } else { ',' };
                ("azertyuiop", "qsdfghjklm", "wxcvbn'", side)
            }
            Layout::Digits => ("1234567890", "@#$%&*()=+", "!\":;<>?", '_'),
            Layout::Accents => ("[]{}\\^~`§°", "éèêëàâçùûî", "ôïœ€«»_", ','),
            Layout::Symbols => ("@#$%&*()+=", "!?:;\"/\\|_~", "<>[]{}`", ','),
        };
        let (left, switch) = match self.layout {
            Layout::Letters if password => (Key::Shift, Layout::Symbols),
            Layout::Letters => (Key::Shift, Layout::Digits),
            Layout::Digits => (Key::Switch(Layout::Accents), Layout::Letters),
            Layout::Accents => (Key::Switch(Layout::Digits), Layout::Letters),
            Layout::Symbols => (Key::Char('^'), Layout::Letters),
        };
        let mut fourth_row: Vec<(f32, Key)> = vec![(1.5, left)];
        fourth_row.extend(fourth.chars().map(|c| (1.0, Key::Char(c))));
        fourth_row.push((1.5, Key::Erase));
        let last = vec![
            (1.5, Key::Switch(switch)),
            (1.0, Key::Char(comma)),
            (4.5, wide),
            (1.0, Key::Char('.')),
            (2.0, Key::Enter),
        ];

        let mut keys = Vec::new();
        let mut y = top + PADDING.1;
        for row in [
            first,
            characters(second),
            characters(third),
            fourth_row,
            last,
        ] {
            let shares: f32 = row.iter().map(|(share, _)| share).sum();
            let gaps = row.iter().skip(1).fold(0.0, |sum, _| sum + GAP);
            let unit = (WIDTH - 2.0 * PADDING.0 - gaps) / shares;
            let mut x = PADDING.0;
            for (share, key) in row {
                let width = share * unit;
                keys.push((Rect::new(x, y, width, KEY_HEIGHT), key));
                x += width + GAP;
            }
            y += KEY_HEIGHT + GAP;
        }
        keys
    }

    /// Dessine tout le clavier, dont le haut est à `top`.
    pub fn draw(&self, canvas: &mut Canvas, top: f32) {
        canvas.fill(Rect::new(0.0, top, WIDTH, HEIGHT), theme::SURFACE);
        for (rect, key) in self.keys(top) {
            self.draw_key(canvas, rect, key);
        }
    }

    fn draw_key(&self, canvas: &mut Canvas, rect: Rect, key: Key) {
        let modifier = match key {
            Key::Shift => self.shift,
            Key::Control => self.control,
            _ => Modifier::Off,
        };
        let held = self.held.iter().any(|(_, held)| *held == key);
        let (paper, ink): (Color, Color) = if held || modifier == Modifier::Locked {
            (theme::TEXT, theme::BACKGROUND)
        } else {
            match key {
                Key::Char(_) => (theme::BACKGROUND, theme::TEXT),
                Key::Enter if !self.is_quiet() => (theme::PATCH, theme::ON_PATCH),
                _ => (theme::SURFACE_HIGH, theme::TEXT),
            }
        };
        canvas.rounded(rect, theme::RADIUS_SMALL, paper);
        let name = |canvas: &mut Canvas, label: &str| {
            canvas.centered(rect, text::KEY_NAME, ink, label);
        };
        let sign = |canvas: &mut Canvas, icon: Icon| {
            let center = rect.center();
            icons::draw(
                canvas,
                &icon,
                at(center.x - 10.0, center.y - 10.0),
                20.0,
                ink,
            );
        };
        match key {
            Key::Char(c) => {
                let label: String = if self.shift == Modifier::Off {
                    c.into()
                } else {
                    c.to_uppercase().collect()
                };
                canvas.centered(rect, text::KEY, ink, &label);
            }
            Key::Escape => name(canvas, "Éch"),
            Key::Tab => name(canvas, "Tab"),
            Key::Control => name(canvas, "Ctrl"),
            Key::Shift => name(canvas, "Maj"),
            Key::Switch(Layout::Letters) => name(canvas, "abc"),
            Key::Switch(Layout::Digits) => name(canvas, "123"),
            Key::Switch(Layout::Accents) => name(canvas, "é[ ]"),
            Key::Switch(Layout::Symbols) => name(canvas, "#+="),
            Key::Space => name(canvas, "Espace"),
            Key::Enter => name(canvas, "Entrée"),
            Key::Left => sign(canvas, icons::LEFT),
            Key::Up => sign(canvas, icons::UP),
            Key::Down => sign(canvas, icons::DOWN),
            Key::Right => sign(canvas, icons::RIGHT),
            Key::Erase => sign(canvas, icons::ERASE),
        }
        // Une pastille signale la touche active, comme partout dans Rustine.
        if modifier != Modifier::Off {
            canvas.disc(at(rect.x + rect.w - 7.0, rect.y + 7.0), 3.0, theme::PATCH);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Tape une suite de touches, désignées par leur place à l'écran.
    fn tap(keyboard: &mut Keyboard, keys: &[Key]) -> Vec<u8> {
        let mut sent = Vec::new();
        for key in keys {
            let places = keyboard.keys(500.0);
            let place = places.iter().find(|(_, k)| k == key);
            let at = place.map_or_default(|(rect, _)| rect.center());
            for phase in [Phase::Down, Phase::Up] {
                let touch = Touch {
                    finger: 0,
                    phase,
                    at,
                };
                sent.extend(keyboard.handle(touch, 500.0));
            }
        }
        sent
    }

    #[test]
    fn every_printable_ascii_character_can_be_typed() {
        let mut typed = Vec::new();
        for layout in [Layout::Letters, Layout::Digits, Layout::Accents] {
            for shift in [Modifier::Off, Modifier::Locked] {
                let mut keyboard = Keyboard {
                    layout,
                    shift,
                    ..Keyboard::default()
                };
                let keys: Vec<_> = keyboard.keys(500.0).into_iter().map(|(_, k)| k).collect();
                for key in keys {
                    if matches!(key, Key::Char(_) | Key::Space) {
                        typed.extend(tap(&mut keyboard, &[key]));
                    }
                }
            }
        }
        let missing: Vec<_> = (b' '..=b'~').filter(|c| !typed.contains(c)).collect();
        assert_eq!(String::from_utf8_lossy(&missing), "");
    }

    #[test]
    fn a_password_can_use_every_ascii_character() {
        let mut typed = Vec::new();
        for layout in [Layout::Letters, Layout::Symbols] {
            for shift in [Modifier::Off, Modifier::Locked] {
                let mut keyboard = Keyboard {
                    layout,
                    shift,
                    ..Keyboard::password()
                };
                for (_, key) in keyboard.keys(500.0) {
                    if matches!(key, Key::Char(_) | Key::Space) {
                        typed.extend(tap(&mut keyboard, &[key]));
                    }
                }
            }
        }
        let missing: Vec<_> = (b' '..=b'~').filter(|c| !typed.contains(c)).collect();
        assert_eq!(String::from_utf8_lossy(&missing), "");
    }

    #[test]
    fn modifiers_apply_once_or_until_unlocked() {
        let mut keyboard = Keyboard::default();
        let (a, c) = (Key::Char('a'), Key::Char('c'));
        assert_eq!(tap(&mut keyboard, &[Key::Shift, a, a]), b"Aa");
        let locked = [Key::Shift, Key::Shift, a, a, Key::Shift, a];
        assert_eq!(tap(&mut keyboard, &locked), b"AAa");
        assert_eq!(tap(&mut keyboard, &[Key::Control, c, c]), b"\x03c");
        assert_eq!(tap(&mut keyboard, &[Key::Control, Key::Control, c]), b"c");
    }

    #[test]
    fn keys_fill_the_width_without_overlap() {
        for layout in [Layout::Letters, Layout::Digits, Layout::Accents] {
            let keyboard = Keyboard {
                layout,
                ..Keyboard::default()
            };
            let keys = keyboard.keys(0.0);
            let right = keys.iter().map(|(r, _)| r.x + r.w).fold(0.0, f32::max);
            let bottom = keys.iter().map(|(r, _)| r.y + r.h).fold(0.0, f32::max);
            assert!((right - 356.0).abs() < 0.01 && (bottom - 264.0).abs() < 0.01);
            for (rect, key) in &keys {
                assert_eq!(keyboard.key_at(rect.center(), 0.0), Some(*key));
            }
        }
    }

    #[test]
    fn held_arrows_repeat_until_released() {
        let mut keyboard = Keyboard::default();
        let up = keyboard.keys(0.0).into_iter().find(|(_, k)| *k == Key::Up);
        let mut touch = Touch {
            finger: 1,
            phase: Phase::Down,
            at: up.map_or_default(|(rect, _)| rect.center()),
        };
        assert_eq!(keyboard.handle(touch, 0.0), b"\x1b[A");
        assert_eq!(keyboard.tick(), b"", "trop tôt");
        keyboard.repeat = keyboard.repeat.map(|(f, k, _)| (f, k, Instant::now()));
        assert_eq!(keyboard.tick(), b"\x1b[A");
        touch.phase = Phase::Up;
        keyboard.handle(touch, 0.0);
        assert_eq!(keyboard.deadline(), None);
    }
}
