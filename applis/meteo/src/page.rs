//! L'écran d'une ville : son affiche, le prochain changement, 24 heures et 7 jours.

use appli::{
    canvas::{Canvas, Point, Rect, WIDTH, at},
    clock::Clock,
    icons::{self, Icon},
    scroll::Scroll,
    text::{self, Style},
    theme::{self, MARGIN},
    widgets::{self, Kind, TOUCH, Touch},
};

use crate::{
    forecast::{Day, Forecast, Hour, degrees},
    sky::{self, FIGURE, Sky},
};

/// Espace entre deux parties.
const GAP: f32 = 16.0;
const ROOM: f32 = WIDTH - 2.0 * MARGIN;
/// Hauteur du graphique, et ses repères : températures, pied de la pluie, heures.
const CHART: f32 = 140.0;
const WARM: f32 = 24.0;
const COLD: f32 = 58.0;
const FOOT: f32 = 114.0;
const CLOCKS: f32 = 120.0;
/// Écart entre deux heures, et place de la première.
const HOUR: f32 = 13.39;
const FIRST: f32 = 10.0;
/// Hauteur d'un jour, et barre de ses températures.
const DAY: f32 = 48.0;
const BAR: f32 = 84.0;
/// Au-delà, une prévision ne vaut plus rien, en secondes.
pub const STALE: i64 = 24 * 3600;

/// Ce qui empêche de mettre à jour.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Obstacle {
    /// Internet est refusé à l'appli, ou la question attend encore.
    Refused,
    Unasked,
    /// La dernière demande a échoué.
    Offline,
}

/// Ce que montre l'écran.
#[derive(Clone, Copy)]
pub struct View<'a> {
    pub forecast: Option<&'a Forecast>,
    /// Quand la prévision est arrivée.
    pub received: i64,
    pub obstacle: Option<Obstacle>,
    pub now: i64,
}

/// Défilement de l'écran, et place de son bouton.
#[derive(Default)]
pub struct Page {
    scroll: Scroll,
    window: Rect,
    height: f32,
    button: Option<Rect>,
    shown: Option<(f32, Option<Point>)>,
}

impl Page {
    /// Vrai si le bouton est touché.
    pub fn touch(&mut self, touch: Touch) -> bool {
        let point = self.scroll.touch(touch, self.window, self.height);
        let button = self.button;
        point.is_some_and(|point| button.is_some_and(|button| button.contains(point)))
    }

    pub fn release(&mut self) {
        self.scroll.release();
    }

    pub fn draw(&mut self, canvas: &mut Canvas, view: View<'_>, full: bool) {
        let state = (self.scroll.offset(), self.scroll.held());
        if !full && self.shown == Some(state) {
            return;
        }
        self.shown = Some(state);
        self.window = Rect::new(0.0, 0.0, WIDTH, canvas.height());
        canvas.clear(theme::BACKGROUND);
        let offset = self.scroll.offset();
        self.button = None;
        let mut y = 8.0;
        let View { now, received, .. } = view;
        let fresh = view.forecast.filter(|_| now - received < STALE);
        let Some((forecast, moment)) =
            fresh.and_then(|forecast| Some((forecast, forecast.moment(now)?)))
        else {
            y += self.draw_notice(canvas, view, y);
            self.height = y + MARGIN;
            return;
        };
        let corner = at(MARGIN, y - offset);
        moment
            .sky
            .draw_poster(canvas, corner, forecast, moment, now);
        y += sky::HEIGHT + GAP;
        if view.obstacle.is_some() {
            y += self.draw_notice(canvas, view, y) + GAP;
        } else if let Some((icon, sentence)) = forecast.news(now) {
            y += draw_sentence(canvas, y - offset, &icon, &sentence, "") + GAP;
        }
        draw_chart(canvas, y - offset, &forecast.hours(now));
        y += CHART + GAP;
        let days = forecast.days(now);
        y += draw_days(canvas, y - offset, &days, moment.temperature) + GAP;
        let time = Clock::at(received).time();
        let source = format!("Mis à jour à {time}. Données Open-Meteo.com");
        let place = at(MARGIN, y - offset);
        y += canvas.paragraph(place, text::DETAIL, theme::TEXT_SOFT, &source, ROOM);
        self.height = y + MARGIN;
    }

    /// Ce qui manque, et le bouton qui peut y remédier. Renvoie la hauteur.
    fn draw_notice(&mut self, canvas: &mut Canvas, view: View<'_>, top: f32) -> f32 {
        let offset = self.scroll.offset();
        let usable = view.now - view.received < STALE && view.forecast.is_some();
        let received = format!("Prévision reçue à {}", Clock::at(view.received).time());
        let (title, detail, button) = match view.obstacle {
            None => ("Recherche de la météo", "", None),
            Some(Obstacle::Offline) => (
                "Pas d'internet",
                if usable { received.as_str() } else { "" },
                Some("Réessayer"),
            ),
            Some(Obstacle::Unasked) => (
                "La météo vient d'internet",
                "Rustine attend ton accord.",
                Some("Demander l'accès"),
            ),
            Some(Obstacle::Refused) => (
                "Internet est refusé à la météo",
                "Tu peux l'autoriser dans les Réglages, à la ligne Accès à internet.",
                None,
            ),
        };
        let icon = if view.obstacle.is_some() {
            icons::ALERT
        } else {
            icons::CLOUD
        };
        let mut height = draw_sentence(canvas, top - offset, &icon, title, detail);
        if let Some(label) = button {
            height += GAP;
            let place = Rect::new(MARGIN, top + height, ROOM, TOUCH);
            let pressed = self
                .scroll
                .held()
                .is_some_and(|point| place.contains(point));
            let shown = Rect {
                y: place.y - offset,
                ..place
            };
            widgets::button(canvas, shown, Kind::Secondary, None, label, pressed);
            self.button = Some(place);
            height += TOUCH;
        }
        height
    }
}

/// Une icône et une phrase, avec une précision facultative. Renvoie la hauteur.
fn draw_sentence(canvas: &mut Canvas, y: f32, icon: &Icon, title: &str, detail: &str) -> f32 {
    let left = MARGIN + 36.0;
    let room = WIDTH - MARGIN - left;
    let mut height = canvas.paragraph(at(left, y), text::LABEL, theme::TEXT, title, room);
    if !detail.is_empty() {
        let place = at(left, y + height);
        height += canvas.paragraph(place, text::DETAIL, theme::TEXT_SOFT, detail, room);
    }
    let middle = if detail.is_empty() {
        canvas.line(text::LABEL) / 2.0
    } else {
        height / 2.0
    };
    icons::draw(
        canvas,
        icon,
        at(MARGIN, y + middle - 12.0),
        24.0,
        theme::TEXT,
    );
    height.max(24.0)
}

/// Un point par heure pour la température, une barre pour la pluie.
fn draw_chart(canvas: &mut Canvas, top: f32, hours: &[Hour]) {
    let warmest = hours.iter().map(|hour| hour.temperature);
    let (most, least) = (
        warmest.clone().fold(f32::MIN, f32::max),
        warmest.fold(f32::MAX, f32::min),
    );
    let span = (most - least).max(1.0);
    let height = |hour: &Hour| top + WARM + (most - hour.temperature) / span * (COLD - WARM);
    let mut x = MARGIN + FIRST;
    let (mut high, mut low) = (None, None);
    for (index, hour) in hours.iter().enumerate() {
        if hour.rain > 0.05 {
            // Une averse forte remplit la place. En dessous, la barre reste visible.
            let size = 6.0 + 22.0 * (hour.rain / 4.0).sqrt().min(1.0);
            let foot = top + FOOT;
            canvas.stroke(&[at(x, foot - size), at(x, foot)], 7.0, theme::VALVE);
        }
        let center = at(x, height(hour));
        let labelled = index % 6 == 0;
        match (index, labelled) {
            (0, _) => canvas.disc(center, 9.0, theme::PATCH),
            (_, true) => canvas.disc(center, 4.0, theme::TEXT),
            (_, false) => canvas.disc(center, 3.0, theme::TEXT),
        }
        if labelled {
            let label = format!("{} h", hour.clock);
            write(canvas, center.x, top + CLOCKS, text::STATUS, &label);
        }
        // Le premier des plus chauds, et le premier des plus froids.
        if high.is_none() && hour.temperature >= most {
            high = Some((center, hour.temperature));
        }
        if low.is_none() && hour.temperature <= least {
            low = Some((center, hour.temperature));
        }
        x += HOUR;
    }
    if let Some((center, temperature)) = high {
        let label = degrees(temperature);
        write(canvas, center.x, center.y - 26.0, FIGURE, &label);
    }
    if let Some((center, temperature)) = low.filter(|low| Some(*low) != high) {
        let label = degrees(temperature);
        write(canvas, center.x, center.y + 6.0, FIGURE, &label);
    }
}

/// Un repère du graphique, centré sur `x` sans sortir de l'écran.
fn write(canvas: &mut Canvas, x: f32, y: f32, style: Style, label: &str) {
    let width = canvas.measure(style, label);
    let left = (x - width / 2.0).clamp(MARGIN + 2.0, WIDTH - MARGIN - width);
    let color = if style.face == FIGURE.face {
        theme::TEXT
    } else {
        theme::TEXT_SOFT
    };
    canvas.text(at(left, y), style, color, label);
}

/// Une ligne par jour, et des barres à la même échelle. Renvoie la hauteur.
fn draw_days(canvas: &mut Canvas, top: f32, days: &[Day], current: f32) -> f32 {
    let line = canvas.line(text::LABEL);
    let height = DAY.max(line + 20.0);
    let most = days.iter().map(|day| day.high).fold(f32::MIN, f32::max);
    let least = days.iter().map(|day| day.low).fold(f32::MAX, f32::min);
    let span = (most - least).max(1.0);
    let all: f32 = days.iter().map(|_| height).sum();
    canvas.rounded(
        Rect::new(MARGIN, top, ROOM, all),
        theme::RADIUS,
        theme::SURFACE,
    );

    let widest = |canvas: &mut Canvas, style, texts: Vec<String>| {
        let widths = texts.iter().map(|text| canvas.measure(style, text));
        widths.fold(0.0, f32::max)
    };
    let light = Style {
        face: text::Face::Regular,
        ..text::LABEL
    };
    let names = days.iter().map(|day| day.name.to_owned()).collect();
    let names = widest(canvas, text::LABEL, names).max(48.0);
    let lows = widest(
        canvas,
        light,
        days.iter().map(|day| degrees(day.low)).collect(),
    );
    let highs = days.iter().map(|day| degrees(day.high)).collect();
    let highs = widest(canvas, text::LABEL, highs);
    let (left, right) = (2.0 * MARGIN, WIDTH - 2.0 * MARGIN);
    let icon = left + names + 8.0;
    // La barre prend la place qui reste entre les deux températures.
    let (start, end) = (icon + 24.0 + 12.0 + lows + 16.0, right - highs - 16.0);
    let start = start.max(end - BAR - 12.0);
    let bar = end - start;
    let mut y = top;
    for (index, day) in days.iter().enumerate() {
        if index > 0 {
            canvas.fill(Rect::new(MARGIN, y, ROOM, 1.0), theme::LINE);
        }
        let (middle, words) = (y + height / 2.0, y + (height - line) / 2.0);
        canvas.text(at(left, words), text::LABEL, theme::TEXT, day.name);
        icons::draw(
            canvas,
            &day.sky.icon(),
            at(icon, middle - 12.0),
            24.0,
            theme::TEXT,
        );
        let low = degrees(day.low);
        let x = start - 16.0 - canvas.measure(light, &low);
        canvas.text(at(x, words), light, theme::TEXT_SOFT, &low);
        let high = degrees(day.high);
        let x = right - canvas.measure(text::LABEL, &high);
        canvas.text(at(x, words), text::LABEL, theme::TEXT, &high);

        let place = |temperature: f32| at(start + (temperature - least) / span * bar, middle);
        canvas.stroke(
            &[at(start, middle), at(end, middle)],
            8.0,
            theme::SURFACE_HIGH,
        );
        canvas.stroke(&[place(day.low), place(day.high)], 8.0, theme::TEXT);
        if index == 0 {
            let center = place(current.clamp(least, most));
            canvas.disc(center, 8.0, theme::SURFACE);
            canvas.disc(center, 5.0, theme::PATCH);
        }
        y += height;
    }
    all
}

/// Le temps d'une ville en deux mots, pour la liste des villes.
pub fn summary(forecast: Option<&Forecast>, received: i64, now: i64) -> Option<(Sky, f32)> {
    let moment = forecast.filter(|_| now - received < STALE)?.moment(now)?;
    Some((moment.sky, moment.temperature))
}
