//! Haut de l'écran : barre d'état, en-tête des applis et volume.

use appli::{
    canvas::{Canvas, Rect, WIDTH, at},
    icons,
    protocol::{Header, Sign},
    text,
    theme::{self, Color, MARGIN},
    widgets::{self, TOUCH},
};

use crate::{
    app::{BAR, TOP},
    phone::{self, Antenna, Status},
};

/// Début de l'encoche du Wiko.
const NOTCH: f32 = WIDTH / 2.0 - 48.0;

/// Zone de la flèche retour, dans l'en-tête. Elle déborde vers les bords de l'écran.
pub const BACK: Rect = Rect::new(0.0, BAR, 56.0, 56.0);

/// Fond et encre : ceux du système, ou ceux de la pastille pour une alarme.
pub fn colors(alarm: bool) -> (Color, Color) {
    if alarm {
        (theme::PATCH, theme::ON_PATCH)
    } else {
        (theme::BACKGROUND, theme::TEXT)
    }
}

/// Flèche retour, nom et action de l'appli. Renvoie la place de l'action.
///
/// `pressed` vaut 0 pour la flèche, 1 pour l'action. Une alarme n'a pas de flèche : elle
/// attend une réponse.
pub fn header(canvas: &mut Canvas, header: &Header, pressed: Option<usize>, alarm: bool) -> Rect {
    let (background, text_color) = colors(alarm);
    canvas.fill(Rect::new(0.0, BAR, WIDTH, TOP - BAR), background);
    let ink = |canvas: &mut Canvas, element: usize, zone: Rect, normal| {
        if pressed == Some(element) {
            canvas.rounded(zone, theme::RADIUS, text_color);
            background
        } else {
            normal
        }
    };
    let mut left = MARGIN;
    if !alarm {
        let zone = Rect::new(4.0, BAR + 4.0, TOUCH, TOUCH);
        let color = ink(canvas, 0, zone, text_color);
        icons::draw(canvas, &icons::BACK, at(16.0, BAR + 16.0), 24.0, color);
        left = 52.0;
    }
    let middle = BAR + 28.0;
    let mut room = WIDTH - MARGIN - left;

    let mut place = Rect::default();
    if let Some(action) = &header.action {
        let width = canvas.measure(text::LABEL, &action.label);
        let icon = action.sign.icon();
        let space = if icon.is_some() { 24.0 } else { 0.0 };
        let start = WIDTH - MARGIN - width - space;
        place = Rect::new(start - 12.0, BAR + 4.0, WIDTH - start + 8.0, TOUCH);
        let normal = match action.sign {
            Sign::Trash if !alarm => theme::DANGER,
            _ => text_color,
        };
        let color = ink(canvas, 1, place, normal);
        if let Some(icon) = icon {
            icons::draw(canvas, &icon, at(start, middle - 10.0), 20.0, color);
        }
        let top = middle - canvas.line(text::LABEL) / 2.0;
        let origin = at(start + space, top);
        canvas.text(origin, text::LABEL, color, &action.label);
        room = place.x - 8.0 - left;
    }
    let style = canvas.fitted(text::TITLE, &header.title, room);
    let title = at(left, middle - style.line / 2.0);
    canvas.text(title, style, text_color, &header.title);
    place
}

/// À gauche l'heure, ou `name` quand elle est déjà en grand. À droite l'état. Une pastille
/// suit l'heure tant qu'une alerte n'est pas lue. `paper` change le fond et l'encre.
pub fn status(
    canvas: &mut Canvas,
    status: &Status,
    name: Option<&str>,
    unread: bool,
    paper: Option<(Color, Color)>,
) {
    let (background, ink) = paper.unwrap_or_else(|| colors(false));
    // Sur la pastille ou une affiche, une seule encre est lisible.
    let tint = |color| if paper.is_some() { ink } else { color };
    canvas.fill(Rect::new(0.0, 0.0, WIDTH, BAR), background);
    let left = name.map_or_else(|| status.clock.time(), str::to_owned);
    canvas.text(at(MARGIN, 6.0), text::STATUS, ink, &left);
    let mut x = MARGIN + canvas.measure(text::STATUS, &left) + 8.0;
    if unread {
        let radius = 5.0;
        canvas.disc(at(x + radius, 16.0), radius, tint(theme::PATCH));
        x += 2.0 * radius + 6.0;
    }
    if status.wifi {
        icons::draw(canvas, &icons::WIFI, at(x, 6.0), 20.0, ink);
        x += 24.0;
    }
    // Entre l'heure et l'encoche, il reste peu de place, et le micro passe avant le signal.
    let room = NOTCH - 20.0 - if status.microphone { 24.0 } else { 0.0 };
    if status.mobile != Antenna::Off && x <= room {
        let mobile = match status.mobile {
            Antenna::Found(level) => Some(level),
            Antenna::Off | Antenna::Alone => None,
        };
        signal(canvas, (x, 6.0), 20.0, mobile, ink, tint(theme::TEXT_SOFT));
        x += 24.0;
    }
    // Personne n'est écouté à son insu.
    if status.microphone {
        let color = tint(theme::PATCH);
        icons::draw(canvas, &icons::MICROPHONE, at(x, 6.0), 20.0, color);
    }

    // L'encoche du Wiko cache le milieu : l'état se résume à droite, sans mot. Les
    // icônes l'accompagnent, et les réglages l'écrivent en toutes lettres.
    let mut right = WIDTH - MARGIN;
    if let Some(battery) = &status.battery {
        let color = tint(phone::battery_state(battery).map_or(ink, |(_, color)| color));
        let label = battery.label();
        right -= canvas.measure(text::STATUS, &label);
        canvas.text(at(right, 6.0), text::STATUS, color, &label);
        right -= 24.0;
        icons::draw(canvas, &icons::BATTERY, at(right, 6.0), 20.0, color);
        right -= 28.0;
    } else {
        right -= 20.0;
    }
    // Deux icônes au plus : une batterie faible passe avant l'USB.
    let low = status.battery.as_ref().is_some_and(phone::is_low);
    if low {
        icons::draw(
            canvas,
            &icons::ALERT,
            at(right, 6.0),
            20.0,
            tint(theme::GLUE),
        );
    } else if status.usb {
        icons::draw(
            canvas,
            &icons::USB,
            at(right, 6.0),
            20.0,
            tint(theme::VALVE),
        );
    }
}

/// La force du signal : quatre barres, et une pastille sur la dernière. Sans réseau, une carte
/// barrée.
pub fn signal(
    canvas: &mut Canvas,
    (x, y): (f32, f32),
    side: f32,
    level: Option<u8>,
    ink: Color,
    soft: Color,
) {
    let unit = side / 20.0;
    let Some(level) = level else {
        icons::draw(canvas, &icons::SIM, at(x, y), side, soft);
        let slash = [
            at(x + 2.0 * unit, y + 2.0 * unit),
            at(x + 18.0 * unit, y + 18.0 * unit),
        ];
        canvas.stroke(&slash, 2.0 * unit, ink);
        return;
    };
    let mut left = x + 2.5 * unit;
    for (rank, height) in (1_u8..).zip([5.0, 8.0, 11.0, 12.0]) {
        let color = if rank <= level { ink } else { soft };
        // Une barre absente se voit à peine, mais garde sa place.
        let width = if rank <= level { 2.5 } else { 1.0 } * unit;
        let height = height * unit;
        let bar = Rect::new(left - width / 2.0, y + 17.0 * unit - height, width, height);
        canvas.rounded(bar, width / 2.0, color);
        if rank == 4 {
            canvas.disc(at(left, y + 3.5 * unit), 2.0 * unit, color);
        }
        left += 5.0 * unit;
    }
}

/// Hauteur de la bande du volume hors d'une appli, au-dessus de l'heure.
pub const LEVEL: f32 = 48.0;

/// Volume, montré un instant à la place de l'en-tête.
pub fn level(canvas: &mut Canvas, percent: u8, height: f32) {
    canvas.fill(Rect::new(0.0, BAR, WIDTH, height), theme::BACKGROUND);
    let track = Rect::new(MARGIN, BAR + 36.0, WIDTH - 2.0 * MARGIN, 8.0);
    let value = match percent {
        0 => "Silencieux".to_owned(),
        _ => format!("{percent} %"),
    };
    let style = canvas.fitted(text::DETAIL, "Volume", track.w / 2.0);
    let top = track.y - 6.0 - style.line;
    canvas.text(at(MARGIN, top), style, theme::TEXT, "Volume");
    let start = WIDTH - MARGIN - canvas.measure(style, &value);
    canvas.text(at(start, top), style, theme::TEXT, &value);
    widgets::level(canvas, track, percent);
}
