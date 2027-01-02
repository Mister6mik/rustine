//! Les écrans de la porte : ouverte, fermée, et pendant un envoi.

use appli::{
    canvas::{Canvas, Point, Rect, WIDTH, at},
    clock::Clock,
    dial, icons,
    icons::Icon,
    text::{self, Style},
    theme::{self, Color, MARGIN},
    units,
    widgets::{self, Kind, Press, TOUCH, Touch},
};

use crate::{door::Batch, shelf::Item};

const ROOM: f32 = WIDTH - 2.0 * MARGIN;
const POSTER: Rect = Rect::new(MARGIN, 8.0, ROOM, 150.0);
/// L'affiche garde ses couleurs, de jour comme de nuit.
const SKY: Color = Color::Exact([0x5c, 0xc8, 0xde]);
const INK: Color = Color::Exact([0x14, 0x17, 0x1a]);
const AHEAD: Color = Color::Exact([0x2f, 0x8e, 0xa3]);
const SPOT: Color = Color::Exact([0xff, 0x6b, 0x2c]);

const ADDRESS: Style = text::TITLE.exactly(1.0);
const CODE: Style = text::HOUR.exactly(72.0 / 88.0);
const COUNT: Style = text::TITLE.exactly(2.0);
const ROW: f32 = 64.0;

/// Pourquoi la porte est fermée.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Closed {
    /// L'utilisateur l'a voulu.
    Asked,
    /// Trop de codes faux.
    Tries,
    /// Pas de réseau où l'ouvrir.
    NoWifi,
    /// Le téléphone ne veut pas.
    Failed,
}

/// Ce que montre l'écran.
#[derive(Clone, Debug, PartialEq)]
pub enum Scene {
    Open {
        address: String,
        code: String,
        entered: bool,
        received: Vec<Item>,
    },
    Receiving(Batch),
    Closed(Closed),
}

/// Le dessin et son bouton.
#[derive(Default)]
pub struct View {
    press: Press,
    button: Option<Rect>,
    shown: Option<(Scene, bool)>,
}

/// L'icône qui va avec le nom d'un fichier.
pub fn icon(name: &str) -> Icon {
    let extension = name.rsplit_once('.').map_or("", |(_, end)| end);
    match extension.to_ascii_lowercase().as_str() {
        "mp3" | "flac" | "ogg" | "opus" | "wav" | "m4a" => icons::MUSIC,
        "epub" | "txt" | "pdf" | "md" => icons::BOOK,
        _ => icons::FILE,
    }
}

/// Part de l'envoi déjà là, sur 100.
fn percent(batch: &Batch) -> u8 {
    let share = |part: u64, whole: u64| part.saturating_mul(1000) / whole.max(1);
    let now = share(batch.bytes, batch.size).min(1000);
    let all = (u64::from(batch.done) * 1000 + now) / (u64::from(batch.total.max(1)) * 10);
    u8::try_from(all).unwrap_or(100).min(100)
}

/// Le grand nombre du cadran, et les mots dessous.
fn count(batch: &Batch) -> (String, &'static str) {
    if batch.total == 1 {
        return (format!("{}\u{a0}%", percent(batch)), "un fichier arrive");
    }
    (
        format!("{} sur {}", batch.done, batch.total),
        "fichiers reçus",
    )
}

/// Ce que l'écran verrouillé dit.
pub fn summary(batch: &Batch) -> String {
    let (count, words) = count(batch);
    if batch.total == 1 {
        return format!("{} arrive", batch.name);
    }
    format!("{count} {words}")
}

impl View {
    pub fn release(&mut self) {
        self.press = Press::default();
    }

    /// Vrai si le bouton est touché.
    pub fn touch(&mut self, touch: Touch) -> bool {
        let button: Vec<_> = self.button.into_iter().collect();
        self.press.handle(touch, &button).is_some()
    }

    pub fn draw(&mut self, canvas: &mut Canvas, scene: Scene, full: bool) {
        let pressed = self.press.current().is_some();
        let state = Some((scene, pressed));
        if !full && self.shown == state {
            return;
        }
        canvas.clear(theme::BACKGROUND);
        let place = Rect::new(MARGIN, canvas.height() - MARGIN - TOUCH, ROOM, TOUCH);
        let (kind, icon, label) = match state.as_ref().map(|(scene, _)| scene) {
            Some(Scene::Receiving(batch)) => {
                draw_batch(canvas, batch);
                (Kind::Secondary, None, "Arrêter")
            }
            Some(Scene::Closed(why)) => draw_closed(canvas, *why),
            Some(Scene::Open {
                address,
                code,
                entered,
                received,
            }) => {
                draw_poster(canvas, true);
                let y = draw_way(canvas, address, code);
                let bottom = place.y - MARGIN;
                draw_news(canvas, (y, bottom), *entered, received);
                (Kind::Secondary, None, "Fermer la porte")
            }
            None => return,
        };
        widgets::button(canvas, place, kind, icon, label, pressed);
        self.button = Some(place);
        self.shown = state;
    }
}

/// Un ordinateur, un téléphone, et le trajet entre les deux.
fn draw_poster(canvas: &mut Canvas, open: bool) {
    let put = |x: f32, y: f32| at(POSTER.x + x, POSTER.y + y);
    let block = |x: f32, y: f32, w: f32, h: f32| {
        let corner: Point = put(x, y);
        Rect::new(corner.x, corner.y, w, h)
    };
    canvas.rounded(POSTER, theme::RADIUS, SKY);
    canvas.rounded(block(8.0, 22.0, 120.0, 84.0), 10.0, INK);
    canvas.stroke(&[put(40.0, 124.0), put(96.0, 124.0)], 10.0, INK);
    canvas.rounded(block(252.0, 14.0, 58.0, 116.0), 12.0, INK);
    for (x, done) in [
        (150.0, true),
        (166.0, true),
        (182.0, true),
        (214.0, false),
        (230.0, false),
    ] {
        let color = if done && open { INK } else { AHEAD };
        canvas.disc(put(x, 66.0), 4.0, color);
    }
    if open {
        canvas.disc(put(198.0, 66.0), 13.0, SPOT);
    } else {
        canvas.disc(put(198.0, 66.0), 4.0, AHEAD);
    }
}

/// L'adresse et le code à taper. Renvoie le bas de ce qui est écrit.
fn draw_way(canvas: &mut Canvas, address: &str, code: &str) -> f32 {
    let soft = |canvas: &mut Canvas, y: f32, words: &str| {
        y + canvas.paragraph(at(MARGIN, y), text::BODY, theme::TEXT_SOFT, words, ROOM)
    };
    let mut y = POSTER.y + POSTER.h + 16.0;
    y = soft(canvas, y, "Sur l'ordinateur, ouvre cette adresse :");
    let style = canvas.fitted(ADDRESS, address, ROOM);
    canvas.text(at(MARGIN, y), style, theme::TEXT, address);
    y = soft(canvas, y + style.line + 12.0, "puis tape ce code :");
    let (left, right) = code.split_at_checked(2).unwrap_or((code, ""));
    canvas.text(at(MARGIN, y), CODE, theme::TEXT, &format!("{left} {right}"));
    y += CODE.line + 12.0;
    let words = "Les deux doivent être sur le même Wi-Fi. Rien n'est chiffré en chemin : \
                 évite les Wi-Fi publics.";
    y + canvas.paragraph(at(MARGIN, y), text::DETAIL, theme::TEXT_SOFT, words, ROOM)
}

/// Ce qui est arrivé depuis l'ouverture, autant que la place le permet.
fn draw_news(canvas: &mut Canvas, (top, bottom): (f32, f32), entered: bool, received: &[Item]) {
    let y = top + 16.0;
    if received.is_empty() {
        if entered {
            let words = "L'ordinateur est entré. Dépose tes fichiers dans sa page.";
            canvas.paragraph(at(MARGIN, y), text::BODY_STRONG, theme::TEXT, words, ROOM);
        }
        return;
    }
    let row = ROW.max(canvas.line(text::LABEL) + canvas.line(text::DETAIL) + 16.0);
    let mut place = Rect::new(MARGIN, y, ROOM, row);
    for (index, item) in received.iter().enumerate() {
        if index > 0 && place.y + place.h > bottom {
            return;
        }
        canvas.rounded(place, theme::RADIUS, theme::SURFACE);
        let middle = place.center().y;
        let (x, right) = (place.x + 52.0, place.x + place.w - 44.0);
        icons::draw(
            canvas,
            &icon(&item.name),
            at(place.x + 14.0, middle - 12.0),
            24.0,
            theme::TEXT,
        );
        icons::draw(
            canvas,
            &icons::DONE,
            at(right + 8.0, middle - 12.0),
            24.0,
            theme::TEXT,
        );
        let when = Clock::at(item.at).time();
        let detail = format!("Reçu à {when}, {}", units::size(item.size));
        draw_lines(
            canvas,
            (x, right, middle),
            &item.name,
            &detail,
            (theme::TEXT, theme::TEXT_SOFT),
        );
        place.y += row + 8.0;
    }
}

/// Un nom et sa précision, de part et d'autre de `middle`. Un nom trop long est coupé.
pub fn draw_lines(
    canvas: &mut Canvas,
    (x, right, middle): (f32, f32, f32),
    name: &str,
    detail: &str,
    (ink, soft): (Color, Color),
) {
    let label = canvas.sized(text::LABEL);
    let under = canvas.fitted(text::DETAIL, detail, right - x);
    let top = middle - f32::midpoint(label.line, under.line);
    let name = shorten(canvas, label, name, right - x);
    canvas.text(at(x, top), label, ink, &name);
    canvas.text(at(x, top + label.line), under, soft, detail);
}

/// Coupe au milieu : le début et l'extension sont ce qui fait reconnaître un fichier.
fn shorten(canvas: &mut Canvas, style: Style, name: &str, room: f32) -> String {
    if canvas.measure(style, name) <= room {
        return name.to_owned();
    }
    let letters: Vec<char> = name.chars().collect();
    let end: String = letters
        .iter()
        .skip(letters.len().saturating_sub(7))
        .collect();
    let mut start = String::new();
    for letter in &letters {
        if canvas.measure(style, &format!("{start}{letter}…{end}")) > room {
            break;
        }
        start.push(*letter);
    }
    format!("{}…{end}", start.trim_end())
}

fn draw_batch(canvas: &mut Canvas, batch: &Batch) {
    let center = at(WIDTH / 2.0, 210.0);
    dial::draw_points(canvas, center, Some(percent(batch)));
    let corner = at(center.x - 36.0, center.y - 88.0);
    icons::draw(canvas, &icons::INBOX, corner, 72.0, theme::TEXT);
    let band = |y: f32, h: f32| Rect::new(center.x - 115.0, y, 230.0, h);
    let (main, words) = count(batch);
    let style = canvas.fitted(COUNT, &main, 230.0);
    canvas.centered(band(center.y - 12.0, 64.0), style, theme::TEXT, &main);
    let style = canvas.fitted(text::BODY, words, 200.0);
    canvas.centered(band(center.y + 52.0, 28.0), style, theme::TEXT_SOFT, words);

    let line = canvas.sized(text::LABEL);
    let name = shorten(canvas, line, &batch.name, ROOM);
    let y = 400.0;
    canvas.centered(
        Rect::new(MARGIN, y, ROOM, line.line),
        line,
        theme::TEXT,
        &name,
    );
    let words = units::amount((batch.bytes, Some(batch.size)));
    let style = canvas.sized(text::BODY);
    let band = Rect::new(MARGIN, y + line.line, ROOM, style.line);
    canvas.centered(band, style, theme::TEXT_SOFT, &words);
}

fn draw_closed(canvas: &mut Canvas, why: Closed) -> (Kind, Option<Icon>, &'static str) {
    let (title, detail, label) = match why {
        Closed::Asked => (
            "La porte est fermée",
            "Plus aucun ordinateur ne peut entrer. Un nouveau code t'attend derrière ce bouton.",
            "Ouvrir la porte",
        ),
        Closed::Tries => (
            "La porte s'est fermée",
            "Quelqu'un a tapé cinq codes faux. Si c'était toi, rouvre-la : elle aura un nouveau \
             code.",
            "Ouvrir la porte",
        ),
        Closed::NoWifi => (
            "Pas de Wi-Fi",
            "Dépôt passe par le Wi-Fi, le même que celui de l'ordinateur.",
            "Choisir un Wi-Fi",
        ),
        Closed::Failed => (
            "La porte reste coincée",
            "Le téléphone n'a pas pu ouvrir Dépôt sur ce Wi-Fi.",
            "Réessayer",
        ),
    };
    draw_poster(canvas, false);
    let y = POSTER.y + POSTER.h + 24.0;
    let y = y + canvas.paragraph(at(MARGIN, y), text::TITLE, theme::TEXT, title, ROOM) + 8.0;
    canvas.paragraph(at(MARGIN, y), text::BODY, theme::TEXT_SOFT, detail, ROOM);
    (Kind::Main, None, label)
}
