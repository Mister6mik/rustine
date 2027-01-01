//! Réglages : batterie, place libre, Wi-Fi et luminosité.

use std::{path::Path, time::Instant};

use nix::sys::{statvfs::statvfs, utsname::uname};

use crate::{
    app::{App, TOP},
    packages::data_is_mounted,
    phone::{Phone, Stop, battery_state},
    wifi::Panel,
};
use appli::{
    canvas::{Canvas, Rect, WIDTH, at},
    icons::{self, Icon},
    protocol::Header,
    text,
    theme::{self, MARGIN},
    widgets::{self, GAUGE, Kind, Phase, Press, TOUCH, Touch},
};

/// Une section : son titre, puis sa jauge.
const SECTION: f32 = 28.0 + GAUGE + 24.0;

/// Ce qui est affiché. L'écran est redessiné quand cela change.
#[derive(Clone, Debug, PartialEq)]
struct Shown {
    battery: Option<(u32, bool)>,
    brightness: u8,
    pressed: Option<usize>,
}

/// L'écran des réglages.
#[derive(Default)]
pub struct Settings {
    shown: Option<Shown>,
    height: f32,
    /// Octets utilisés et total de `/data`, s'il existe.
    storage: Option<(u64, u64)>,
    /// Doigt posé sur la jauge de luminosité.
    sliding: Option<usize>,
    /// Zone à toucher de cette jauge, connue au premier dessin.
    slider: Rect,
    press: Press,
    /// « Wi-Fi », puis « Installer une version ».
    buttons: [Rect; 2],
    /// Écran Wi-Fi, s'il est ouvert.
    wifi: Option<Panel>,
}

impl App for Settings {
    fn name(&self) -> &'static str {
        "Réglages"
    }

    fn icon(&self) -> Icon {
        icons::SETTINGS
    }

    fn header(&self) -> Header {
        let panel = self.wifi.as_ref().map(Panel::header);
        panel.unwrap_or_else(|| Header::new(self.name()))
    }

    fn back(&mut self) -> bool {
        let Some(panel) = &mut self.wifi else {
            return false;
        };
        if !panel.back() {
            self.wifi = None;
            self.shown = None;
        }
        true
    }

    fn sleep(&mut self) {
        if let Some(panel) = &mut self.wifi {
            panel.release();
        }
    }

    fn deadline(&self) -> Option<Instant> {
        self.wifi.as_ref().map(Panel::deadline)
    }

    fn tick(&mut self) {
        if let Some(panel) = &mut self.wifi {
            panel.tick();
        }
    }

    fn open(&mut self) {
        self.storage = storage();
    }

    fn close(&mut self) {
        self.sliding = None;
        self.press = Press::default();
        self.wifi = None;
        self.shown = None;
    }

    fn touch(&mut self, touch: Touch, phone: &mut Phone) {
        if let Some(panel) = &mut self.wifi {
            panel.touch(touch, self.height);
            return;
        }
        match self.press.handle(touch, &self.buttons) {
            Some(0) => {
                self.sliding = None;
                self.wifi = Some(Panel::new());
                return;
            }
            Some(_) => phone.wanted_stop = Some(Stop::Fastboot),
            None => {}
        }
        if touch.phase == Phase::Down && self.sliding.is_none() && self.slider.contains(touch.at) {
            self.sliding = Some(touch.finger);
        }
        if self.sliding != Some(touch.finger) {
            return;
        }
        if touch.phase == Phase::Up {
            self.sliding = None;
            return;
        }
        // Entre 0 et 255 : la conversion est exacte à l'arrondi près.
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        phone.set_brightness((widgets::gauge_value(touch.at.x) * 255.0) as u8);
    }

    fn draw(&mut self, canvas: &mut Canvas, phone: &Phone, full: bool) {
        self.height = canvas.height();
        if let Some(panel) = &mut self.wifi {
            // L'écran vient d'être ouvert si celui des réglages était encore affiché.
            panel.draw(canvas, full || self.shown.take().is_some());
            return;
        }
        let shown = Shown {
            battery: phone
                .status
                .battery
                .as_ref()
                .map(|b| (b.percent, b.charging)),
            brightness: phone.brightness(),
            pressed: self.press.current(),
        };
        if !full && self.shown.as_ref() == Some(&shown) {
            return;
        }
        let height = canvas.height();
        canvas.fill(Rect::new(0.0, TOP, WIDTH, height - TOP), theme::BACKGROUND);
        let heading = |canvas: &mut Canvas, top: f32, title: &str| {
            canvas.text(at(MARGIN, top), text::DETAIL, theme::TEXT_SOFT, title);
            top + 24.0
        };

        let top = heading(canvas, TOP + 16.0, "Batterie");
        if let Some(battery) = &phone.status.battery {
            let percent = percent(battery.percent.into(), 100);
            let state = battery_state(battery).unwrap_or(("Sur batterie", theme::TEXT_SOFT));
            widgets::gauge(canvas, top, percent, &battery.label(), state);
        } else {
            canvas.text(at(MARGIN, top), text::BODY, theme::TEXT, "Aucune batterie.");
        }

        let top = heading(canvas, TOP + 16.0 + SECTION, "Mémoire de Rustine");
        if let Some((used, total)) = self.storage {
            let value = format!("{} utilisés", megabytes(used));
            let state = format!("sur {}", megabytes(total));
            let percent = percent(used, total);
            widgets::gauge(canvas, top, percent, &value, (&state, theme::TEXT_SOFT));
        } else {
            canvas.text(
                at(MARGIN, top),
                text::BODY,
                theme::TEXT,
                "Absente. Rien ne sera gardé.",
            );
        }

        let line = at(MARGIN, TOP + 16.0 + 2.0 * SECTION);
        let kernel = uname().map_or_else(
            |_| String::new(),
            |name| format!("Linux {}", name.release().to_string_lossy()),
        );
        let version = format!("Rustine {}, {kernel}", env!("CARGO_PKG_VERSION"));
        canvas.text(line, text::DETAIL, theme::TEXT_SOFT, &version);

        // Ce qui se touche est en bas, sous le pouce.
        let bottom = height - MARGIN - SECTION;
        let labels = [
            (icons::WIFI, "Wi-Fi"),
            (icons::USB, "Installer une version"),
        ];
        let install = bottom - 24.0 - TOUCH;
        self.buttons = [install - 12.0 - TOUCH, install]
            .map(|top| Rect::new(MARGIN, top, WIDTH - 2.0 * MARGIN, TOUCH));
        for (index, (place, (icon, label))) in self.buttons.iter().zip(labels).enumerate() {
            let pressed = shown.pressed == Some(index);
            widgets::button(canvas, *place, Kind::Secondary, Some(icon), label, pressed);
        }
        let top = heading(canvas, bottom, "Luminosité");
        let level = percent(shown.brightness.into(), 255);
        let state = ("Glisse pour régler", theme::TEXT_SOFT);
        widgets::gauge(canvas, top, level, &format!("{level} %"), state);
        self.slider = Rect::new(0.0, top + 20.0, WIDTH, 60.0);
        self.shown = Some(shown);
    }
}

fn percent(part: u64, whole: u64) -> u8 {
    let percent = part.saturating_mul(100).checked_div(whole).unwrap_or(0);
    u8::try_from(percent.min(100)).unwrap_or(100)
}

fn megabytes(bytes: u64) -> String {
    let tenths = bytes / 100_000;
    format!("{},{} Mo", tenths / 10, tenths % 10)
}

/// Octets utilisés et total de `/data`, si une partition y est montée.
fn storage() -> Option<(u64, u64)> {
    if !data_is_mounted() {
        return None;
    }
    let info = statvfs(Path::new("/data")).ok()?;
    // Ces types changent selon l'architecture.
    #[allow(clippy::useless_conversion)]
    let (size, total, free) = (
        u64::from(info.fragment_size()),
        u64::from(info.blocks()),
        u64::from(info.blocks_free()),
    );
    Some((total.saturating_sub(free) * size, total * size))
}

#[cfg(test)]
impl Settings {
    /// Réglages ouverts sur l'écran Wi-Fi, avec un état inventé.
    pub fn with_wifi(panel: Panel) -> Self {
        Self {
            wifi: Some(panel),
            ..Self::default()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{megabytes, percent};

    #[test]
    fn numbers_are_readable_and_bounded() {
        assert_eq!(megabytes(62_412_800), "62,4 Mo");
        assert_eq!(megabytes(0), "0,0 Mo");
        assert_eq!((percent(1, 3), percent(5, 0), percent(9, 3)), (33, 0, 100));
    }
}
