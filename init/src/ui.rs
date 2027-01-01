//! Première interface : dessin au doigt, luminosité et bouton Power.
//!
//! - Chaque doigt laisse un trait de sa couleur.
//! - Volume + et − règlent la luminosité.
//! - Power éteint l'écran, puis le rallume sur le logo. Appui long : arrêt du téléphone.

use std::{
    fs,
    path::{Path, PathBuf},
    thread,
    time::{Duration, Instant},
};

use nix::{
    errno::Errno,
    poll::{PollFd, PollFlags, PollTimeout, poll},
    sys::signal::{Signal, kill},
    unistd::Pid,
};

use crate::{
    alive,
    input::{Button, Event, FINGERS, Inputs},
    log::log,
    screen::{Display, Rgb},
};

/// Durée d'appui sur Power avant l'arrêt.
const LONG_PRESS: Duration = Duration::from_millis(1500);
/// Attente maximale entre deux recherches de nouveaux périphériques.
const IDLE: Duration = Duration::from_secs(1);
const BRIGHTNESS_STEP: u8 = 32;
/// Luminosité la plus basse au réglage : l'écran doit rester lisible.
const BRIGHTNESS_MIN: u8 = 16;
/// Rayon du trait, en pixels.
const BRUSH: u32 = 18;
/// Couleurs de l'identité : rustine, valve, colle, danger, texte.
const COLORS: [Rgb; 5] = [
    [0xff, 0x6b, 0x2c],
    [0x5c, 0xc8, 0xde],
    [0xff, 0xd2, 0x3f],
    [0xff, 0xa3, 0xb1],
    [0xee, 0xf2, 0xf4],
];

/// Lance l'interface sans retarder le démarrage : un pilote d'écran ou de tactile
/// bloqué n'arrête pas PID 1.
pub fn start() {
    let spawned = thread::Builder::new().name("interface".into()).spawn(run);
    if let Err(e) = spawned {
        log(&format!("interface impossible : {e}"));
    }
}

fn run() {
    let display = Display::open(Path::new("/dev/fb0"))
        .inspect(|display| log(&format!("ecran : {}", display.description())))
        .inspect_err(|e| log(&format!("ecran : {e}")))
        .ok();
    let mut ui = Ui {
        display,
        backlights: alive::backlights(Path::new("/sys/class")),
        last: [None; FINGERS],
        asleep: None,
        power_since: None,
        touched: false,
    };
    ui.draw(Display::logo);
    let mut inputs = Inputs::default();
    loop {
        inputs.rescan();
        let timeout = ui.power_since.map_or(IDLE, |since| {
            LONG_PRESS.saturating_sub(since.elapsed()).min(IDLE)
        });
        wait(&inputs, timeout);
        for event in inputs.read() {
            ui.handle(event);
        }
        ui.refresh();
        ui.check_long_press();
    }
}

/// Attend un événement ou la fin du délai.
fn wait(inputs: &Inputs, timeout: Duration) {
    let mut watched: Vec<_> = inputs
        .descriptors()
        .map(|fd| PollFd::new(fd, PollFlags::POLLIN))
        .collect();
    // Arrondi au-dessus, sinon la dernière milliseconde tournerait à vide.
    let timeout = PollTimeout::try_from(timeout + Duration::from_millis(1))
        .unwrap_or(PollTimeout::from(1000_u16));
    match poll(&mut watched, timeout) {
        Ok(_) | Err(Errno::EINTR) => {}
        Err(e) => {
            log(&format!("attente du tactile : {e}"));
            thread::sleep(IDLE);
        }
    }
}

struct Ui {
    display: Option<Display>,
    backlights: Vec<PathBuf>,
    /// Dernier point dessiné par chaque doigt encore posé.
    last: [Option<(u32, u32)>; FINGERS],
    /// Luminosité à rétablir si l'écran est éteint.
    asleep: Option<u8>,
    power_since: Option<Instant>,
    touched: bool,
}

impl Ui {
    fn handle(&mut self, event: Event) {
        match event {
            Event::Touch { finger, x, y } => self.touch(finger, x, y),
            Event::Release { finger } => {
                if let Some(last) = self.last.get_mut(finger) {
                    *last = None;
                }
            }
            Event::Button {
                button: Button::Power,
                pressed: true,
            } => self.power_since = Some(Instant::now()),
            Event::Button {
                button: Button::Power,
                pressed: false,
            } => {
                // Absent si l'appui long a déjà été traité.
                if self.power_since.take().is_some() {
                    self.toggle_screen();
                }
            }
            Event::Button {
                button,
                pressed: true,
            } => self.adjust_brightness(button == Button::VolumeUp),
            Event::Button { pressed: false, .. } => {}
        }
    }

    fn touch(&mut self, finger: usize, x: u32, y: u32) {
        let (Some(display), None) = (&mut self.display, self.asleep) else {
            return;
        };
        let point = display.locate(x, y);
        if !self.touched {
            self.touched = true;
            log(&format!("premier toucher en {},{}", point.0, point.1));
        }
        let Some(last) = self.last.get_mut(finger) else {
            return;
        };
        let from = last.replace(point).unwrap_or(point);
        let color = COLORS
            .get(finger % COLORS.len())
            .copied()
            .unwrap_or_default();
        for (x, y) in segment(from, point, BRUSH / 2) {
            display.disc(x, y, BRUSH, color);
        }
    }

    fn adjust_brightness(&mut self, up: bool) {
        if self.asleep.is_some() {
            return;
        }
        let level = read_level(&self.backlights);
        let level = if up {
            level.saturating_add(BRIGHTNESS_STEP)
        } else {
            level.saturating_sub(BRIGHTNESS_STEP).max(BRIGHTNESS_MIN)
        };
        write_level(&self.backlights, level);
        log(&format!("luminosite {level}"));
    }

    fn toggle_screen(&mut self) {
        if let Some(level) = self.asleep.take() {
            self.draw(Display::logo);
            write_level(&self.backlights, level);
            log("ecran rallume");
        } else {
            self.asleep = Some(read_level(&self.backlights).max(BRIGHTNESS_MIN));
            self.last = [None; FINGERS];
            write_level(&self.backlights, 0);
            log("ecran eteint");
        }
    }

    fn check_long_press(&mut self) {
        if self
            .power_since
            .is_some_and(|since| since.elapsed() >= LONG_PRESS)
        {
            self.power_since = None;
            write_level(&self.backlights, 0);
            log("appui long sur Power");
            // Même chemin que la commande `poweroff` : PID 1 reçoit SIGUSR2.
            if let Err(e) = kill(Pid::this(), Signal::SIGUSR2) {
                log(&format!("arret impossible : {e}"));
            }
        }
    }

    fn refresh(&mut self) {
        self.draw(Display::refresh);
    }

    /// Dessine, et renonce à l'écran après une erreur plutôt que de la répéter.
    fn draw(&mut self, action: impl FnOnce(&mut Display) -> std::io::Result<()>) {
        if let Some(display) = &mut self.display
            && let Err(e) = action(display)
        {
            log(&format!("ecran perdu : {e}"));
            self.display = None;
        }
    }
}

/// Points régulièrement espacés d'un trait, extrémité comprise.
fn segment(from: (u32, u32), to: (u32, u32), spacing: u32) -> impl Iterator<Item = (u32, u32)> {
    let longest = from.0.abs_diff(to.0).max(from.1.abs_diff(to.1));
    let steps = (longest / spacing.max(1)).saturating_add(1);
    let between = move |a: u32, b: u32, i: u32| {
        let (a, b, i, steps) = (i64::from(a), i64::from(b), i64::from(i), i64::from(steps));
        u32::try_from(a + (b - a) * i / steps).unwrap_or(0)
    };
    (1..=steps).map(move |i| (between(from.0, to.0, i), between(from.1, to.1, i)))
}

fn read_level(backlights: &[PathBuf]) -> u8 {
    backlights
        .iter()
        .find_map(|path| fs::read_to_string(path).ok()?.trim().parse().ok())
        .unwrap_or(128)
}

fn write_level(backlights: &[PathBuf], level: u8) {
    for path in backlights {
        // Rien de mieux à faire qu'ignorer un écran qui refuse.
        let _ = fs::write(path, level.to_string());
    }
}

#[cfg(test)]
mod tests {
    use std::{env, fs, path::PathBuf, process};

    use super::*;

    fn ui(name: &str) -> (Ui, PathBuf) {
        let path = env::temp_dir().join(format!("rustine-ui-{name}-{}", process::id()));
        let _ = fs::write(&path, "200\n");
        let ui = Ui {
            display: None,
            backlights: vec![path.clone()],
            last: [None; FINGERS],
            asleep: None,
            power_since: None,
            touched: false,
        };
        (ui, path)
    }

    fn press(ui: &mut Ui, button: Button) {
        for pressed in [true, false] {
            ui.handle(Event::Button { button, pressed });
        }
    }

    #[test]
    fn buttons_set_brightness_and_sleep() -> std::io::Result<()> {
        let (mut ui, path) = ui("boutons");
        press(&mut ui, Button::VolumeUp);
        press(&mut ui, Button::VolumeUp);
        assert_eq!(fs::read_to_string(&path)?, "255");
        press(&mut ui, Button::VolumeDown);
        assert_eq!(fs::read_to_string(&path)?, "223");
        press(&mut ui, Button::Power);
        assert_eq!(fs::read_to_string(&path)?, "0");
        press(&mut ui, Button::VolumeUp);
        assert_eq!(fs::read_to_string(&path)?, "0", "écran éteint");
        press(&mut ui, Button::Power);
        assert_eq!(fs::read_to_string(&path)?, "223");
        for _ in 0..20 {
            press(&mut ui, Button::VolumeDown);
        }
        assert_eq!(fs::read_to_string(&path)?, "16", "jamais noir au réglage");
        fs::remove_file(path)
    }

    #[test]
    fn segments_have_no_gap_and_reach_the_end() {
        let points: Vec<_> = segment((0, 50), (100, 0), 9).collect();
        assert_eq!(points.last(), Some(&(100, 0)));
        let mut previous = (0_u32, 50_u32);
        for point in points {
            assert!(previous.0.abs_diff(point.0) <= 9 && previous.1.abs_diff(point.1) <= 9);
            previous = point;
        }
        assert_eq!(segment((5, 5), (5, 5), 9).collect::<Vec<_>>(), [(5, 5)]);
    }
}
