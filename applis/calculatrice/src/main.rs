//! Calculatrice : de grosses touches, un résultat qui arrive tout de suite, et un ruban.

mod line;
mod number;
mod ribbon;
mod rich;

use std::{fs, path::PathBuf, process::ExitCode};

use appli::{
    canvas::{Canvas, Rect, WIDTH, at},
    file, icons,
    program::{Action, Event, Header, Program, Sign, System},
    text::{self, Face, Style},
    theme::{self, MARGIN},
    widgets::{Press, Touch},
};
use line::{Key, Line, Operation};
use number::Trouble;
use ribbon::{Page, Ribbon};

fn main() -> ExitCode {
    // L'interface lance l'appli dans le dossier de ses fichiers.
    appli::run(App::new(PathBuf::from(".")))
}

/// Fichier du calcul en cours.
const LINE: &str = "calcul";
/// Côté d'une touche, et espace entre deux.
const SIDE: f32 = 76.0;
const GAP: f32 = 8.0;
/// Doigts suivis : on tape souvent le signe suivant avant d'avoir levé le premier.
const FINGERS: usize = 5;
/// Vibration d'une touche, en millisecondes.
const CLICK: u16 = 15;
/// Largeur du calcul et du résultat.
const ROOM: f32 = WIDTH - 2.0 * MARGIN;

const KEYS: [Key; 19] = [
    Key::Clear,
    Key::Erase,
    Key::Percent,
    Key::Operation(Operation::Over),
    Key::Digit('7'),
    Key::Digit('8'),
    Key::Digit('9'),
    Key::Operation(Operation::Times),
    Key::Digit('4'),
    Key::Digit('5'),
    Key::Digit('6'),
    Key::Operation(Operation::Minus),
    Key::Digit('1'),
    Key::Digit('2'),
    Key::Digit('3'),
    Key::Operation(Operation::Plus),
    Key::Digit('0'),
    Key::Comma,
    Key::Equal,
];

const fn exactly(face: Face, size: f32, line: f32) -> Style {
    Style {
        face,
        size,
        line,
        spacing: 0.0,
        most: 1.0,
    }
}

/// Signe d'une touche.
const FIGURE: Style = exactly(Face::SemiBold, 32.0, 36.0);
/// Signe d'une opération.
const SIGN: Style = exactly(Face::ExtraBold, 32.0, 36.0);
/// Le calcul en cours.
const TYPED: Style = Style {
    most: 1.25,
    ..exactly(Face::SemiBold, 28.0, 36.0)
};
/// Hauteur gardée pour le résultat.
const RESULT: f32 = 88.0;

struct App {
    folder: PathBuf,
    line: Line,
    ribbon: Ribbon,
    /// L'écran du ruban, s'il est ouvert.
    page: Option<Page>,
    places: Vec<Rect>,
    fingers: [Press; FINGERS],
    /// Touches montrées pressées, et touche qui porte la pastille.
    pressed: Vec<usize>,
    marked: Option<usize>,
    /// Le calcul a changé, ou tout l'écran.
    changed: bool,
    redraw: bool,
}

impl App {
    fn new(folder: PathBuf) -> Self {
        let line = fs::read_to_string(folder.join(LINE)).ok();
        Self {
            line: line.and_then(|text| Line::load(&text)).unwrap_or_default(),
            ribbon: Ribbon::open(folder.join("ruban")),
            folder,
            page: None,
            places: Vec::new(),
            fingers: Default::default(),
            pressed: Vec::new(),
            marked: None,
            changed: true,
            redraw: true,
        }
    }

    fn show(&mut self, page: Option<Page>) {
        self.page = page;
        self.fingers = Default::default();
        self.redraw = true;
    }

    /// Calcule la place des touches, d'après le bas de l'écran.
    fn place(&mut self, height: f32) {
        let (mut x, mut y) = (MARGIN, height - MARGIN - 5.0 * SIDE - 4.0 * GAP);
        self.places.clear();
        for key in KEYS {
            let wide = key == Key::Digit('0');
            let w = if wide { 2.0 * SIDE + GAP } else { SIDE };
            self.places.push(Rect::new(x, y, w, SIDE));
            x += w + GAP;
            if x > WIDTH - MARGIN {
                (x, y) = (MARGIN, y + SIDE + GAP);
            }
        }
    }

    fn draw_keys(&mut self, canvas: &mut Canvas, full: bool) {
        let pressed: Vec<_> = self.fingers.iter().filter_map(Press::current).collect();
        let operation = self.line.operation().map(Key::Operation);
        let marked = KEYS.iter().position(|key| Some(*key) == operation);
        for (index, (key, place)) in KEYS.into_iter().zip(&self.places).enumerate() {
            let is_pressed = pressed.contains(&index);
            let same = is_pressed == self.pressed.contains(&index)
                && (marked == Some(index)) == (self.marked == Some(index));
            if same && !full {
                continue;
            }
            // La pastille déborde de la touche.
            canvas.fill(place.inset(-6.0), theme::BACKGROUND);
            draw_key(canvas, key, *place, is_pressed);
            if marked == Some(index) {
                let center = at(place.x + place.w - 10.0, place.y + 10.0);
                canvas.disc(center, 16.0, theme::BACKGROUND);
                canvas.disc(center, 10.0, theme::PATCH);
            }
        }
        (self.pressed, self.marked) = (pressed, marked);
    }

    /// Le calcul, son résultat, et les deux calculs d'avant.
    fn draw_line(&self, canvas: &mut Canvas) {
        let Some(top) = self.places.first().map(|place| place.y) else {
            return;
        };
        let right = WIDTH - MARGIN;
        canvas.fill(Rect::new(0.0, 0.0, WIDTH, top - 6.0), theme::BACKGROUND);
        let mut y = top - MARGIN - RESULT;
        let middle = y + RESULT / 2.0;
        match self.line.result() {
            Ok(result) => {
                let text = result.shown();
                let color = if self.line.is_fixed() {
                    theme::TEXT
                } else {
                    theme::TEXT_SOFT
                };
                let style = result_style(canvas, &text);
                let x = right - rich::width(canvas, style, &text);
                let place = at(x, middle - style.line / 2.0);
                rich::draw(canvas, place, style, color, &text);
            }
            Err(trouble) => {
                let sentence = match trouble {
                    Trouble::Zero => "Impossible de diviser par zéro",
                    Trouble::Large => "Ce nombre est trop grand",
                };
                let style = canvas.fitted(exactly(Face::SemiBold, 20.0, 24.0), sentence, ROOM);
                let x = right - canvas.measure(style, sentence);
                let place = at(x, middle - style.line / 2.0);
                canvas.text(place, style, theme::TEXT_SOFT, sentence);
            }
        }

        let style = canvas.sized(TYPED);
        y -= style.line;
        let (mut text, mut room) = (self.line.shown(), ROOM);
        if self.line.is_fixed() {
            text.push_str(" =");
        } else {
            let center = at(right - 5.0, y + style.line / 2.0 + 1.0);
            canvas.disc(center, 5.0, theme::PATCH);
            room -= 16.0;
        }
        let long = rich::width(canvas, style, &text);
        let style = style.exactly((room / long.max(1.0)).clamp(0.6, 1.0));
        let text = rich::tail(canvas, style, &text, room);
        let x = MARGIN + room - rich::width(canvas, style, &text);
        let place = at(x, y + (canvas.line(TYPED) - style.line) / 2.0);
        rich::draw(canvas, place, style, theme::TEXT, &text);

        // Le calcul fixé est déjà en grand : il ne se répète pas au-dessus.
        let entries = self.ribbon.entries().iter().rev();
        let skipped = usize::from(self.line.is_fixed());
        let line = canvas.line(text::BODY) + 4.0;
        y -= 8.0;
        for entry in entries.skip(skipped).take(2) {
            y -= line;
            if y < 0.0 {
                break;
            }
            let bold = Style {
                face: Face::SemiBold,
                ..text::BODY
            };
            let result = entry.result.shown();
            let x = right - rich::width(canvas, bold, &result);
            rich::draw(canvas, at(x, y), bold, theme::TEXT, &result);
            let text = format!("{} = ", entry.text);
            let text = rich::tail(canvas, text::BODY, &text, x - MARGIN);
            let x = x - rich::width(canvas, text::BODY, &text);
            rich::draw(canvas, at(x, y), text::BODY, theme::TEXT_SOFT, &text);
        }
    }

    fn save(&self) {
        let path = self.folder.join(LINE);
        if let Err(e) = file::replace(&path, self.line.save().as_bytes()) {
            eprintln!("{LINE} : {e}");
        }
    }
}

/// La plus grande des trois tailles où le résultat tient.
fn result_style(canvas: &mut Canvas, text: &str) -> Style {
    let sizes = [1.0, 56.0 / 88.0, 40.0 / 88.0].map(|factor| text::HOUR.exactly(factor));
    let fits = |style: &Style| rich::width(canvas, *style, text) <= ROOM;
    let [.., smallest] = sizes;
    if let Some(style) = sizes.into_iter().find(fits) {
        return style;
    }
    smallest.exactly(ROOM / rich::width(canvas, smallest, text))
}

fn draw_key(canvas: &mut Canvas, key: Key, place: Rect, pressed: bool) {
    let (paper, ink, style) = match (key, pressed) {
        (Key::Operation(_), true) => (theme::SURFACE_HIGH, theme::TEXT, SIGN),
        (Key::Equal, false) => (theme::PATCH, theme::ON_PATCH, SIGN),
        (Key::Operation(_), false) | (Key::Equal, true) => (theme::TEXT, theme::BACKGROUND, SIGN),
        (_, true) => (theme::TEXT, theme::BACKGROUND, FIGURE),
        (Key::Clear | Key::Erase | Key::Percent, false) => {
            (theme::SURFACE_HIGH, theme::TEXT, FIGURE)
        }
        (Key::Digit(_) | Key::Comma, false) => (theme::SURFACE, theme::TEXT, FIGURE),
    };
    canvas.rounded(place, theme::RADIUS, paper);
    let mut buffer = [0; 4];
    let sign = match key {
        Key::Digit(digit) => digit.encode_utf8(&mut buffer),
        Key::Comma => ",",
        Key::Percent => "%",
        Key::Operation(operation) => operation.sign(),
        Key::Clear => "C",
        Key::Equal => "=",
        Key::Erase => {
            let center = place.center();
            let corner = at(center.x - 14.0, center.y - 14.0);
            icons::draw(canvas, &icons::ERASE, corner, 28.0, ink);
            return;
        }
    };
    canvas.centered(place, style, ink, sign);
}

impl Program for App {
    fn header(&self) -> Header {
        let action = |label: &str| {
            Some(Action {
                sign: Sign::Word,
                label: label.to_owned(),
            })
        };
        let Some(page) = &self.page else {
            return Header {
                action: action("Ruban"),
                ..Header::new("Calculatrice")
            };
        };
        let erasable = !page.is_asking() && !self.ribbon.entries().is_empty();
        Header {
            title: "Ruban".to_owned(),
            action: action("Effacer").filter(|_| erasable),
            back: true,
        }
    }

    fn touch(&mut self, touch: Touch, system: &mut System) {
        if let Some(page) = &mut self.page {
            if let Some(number) = page.touch(touch, &mut self.ribbon) {
                self.line = Line::from_number(number);
                self.show(None);
            }
            return;
        }
        let Some(press) = self.fingers.get_mut(touch.finger) else {
            return;
        };
        let before = press.current();
        let chosen = press.handle(touch, &self.places);
        if before.is_none() && press.current().is_some() {
            system.vibrate(CLICK);
        }
        let Some(key) = chosen.and_then(|index| KEYS.get(index)) else {
            return;
        };
        if self.line.press(*key)
            && let Ok(result) = self.line.result()
        {
            self.ribbon.add(&self.line, result);
        }
        self.changed = true;
    }

    fn event(&mut self, event: Event, system: &mut System) {
        match (event, &mut self.page) {
            (Event::Show, _) => {
                if !self.line.is_empty() {
                    system.kept("Ton calcul est gardé.");
                }
            }
            (Event::Hide, page) => {
                if let Some(page) = page {
                    page.release();
                }
                self.fingers = Default::default();
                self.save();
            }
            (Event::Back, Some(page)) if page.is_asking() => page.cancel(),
            (Event::Back, Some(_)) => self.show(None),
            (Event::Action, Some(page)) => page.ask(),
            (Event::Action, None) => self.show(Some(Page::default())),
            _ => {}
        }
    }

    fn draw(&mut self, canvas: &mut Canvas, full: bool) {
        let full = full | std::mem::take(&mut self.redraw);
        if let Some(page) = &mut self.page {
            page.draw(canvas, &self.ribbon, full);
            return;
        }
        if full {
            canvas.clear(theme::BACKGROUND);
            self.place(canvas.height());
        }
        if std::mem::take(&mut self.changed) || full {
            self.draw_line(canvas);
        }
        self.draw_keys(canvas, full);
    }
}

#[cfg(test)]
mod tests {
    use std::{env, process};

    use appli::{
        canvas::Point,
        theme::{Look, Size},
        widgets::Phase,
    };

    use super::*;

    fn tap(app: &mut App, canvas: &mut Canvas, place: Point) {
        for phase in [Phase::Down, Phase::Up] {
            let touch = Touch {
                finger: 0,
                phase,
                at: place,
            };
            app.touch(touch, &mut System::default());
            app.draw(canvas, false);
        }
    }

    fn keys(app: &mut App, canvas: &mut Canvas, signs: &str) {
        for sign in signs.chars() {
            let index = "C<%/789*456-123+0,=".find(sign).unwrap_or(0);
            let place = app.places.get(index).map(|place| place.center());
            tap(app, canvas, place.unwrap_or(at(0.0, 0.0)));
        }
    }

    fn capture(canvas: &Canvas, name: &str) {
        if let Some(folder) = env::var_os("RUSTINE_CAPTURES") {
            let path = PathBuf::from(folder).join(format!("calcul-{name}.ppm"));
            assert!(canvas.save(&path).is_ok());
        }
    }

    #[test]
    fn calculates_remembers_and_erases() -> std::io::Result<()> {
        let folder = env::temp_dir().join(format!("rustine-calcul-{}", process::id()));
        fs::create_dir_all(&folder)?;
        let mut canvas = Canvas::new(720, 1384).map_err(std::io::Error::other)?;
        let mut app = App::new(folder.clone());
        let system = &mut System::default();
        app.draw(&mut canvas, true);
        capture(&canvas, "vide");
        keys(&mut app, &mut canvas, "48*12,5=600-15%");
        assert_eq!(
            app.line.result().map(number::Number::shown),
            Ok("510".to_owned())
        );
        capture(&canvas, "en-cours");
        keys(&mut app, &mut canvas, "=/3=");
        capture(&canvas, "fini");
        assert_eq!(app.ribbon.entries().len(), 3);

        // Arrêtée là, l'appli se rouvre sur le même calcul.
        app.event(Event::Hide, system);
        let again = App::new(folder.clone());
        assert_eq!(again.line, app.line);
        assert_eq!(again.ribbon.entries(), app.ribbon.entries());

        keys(&mut app, &mut canvas, "1/0");
        capture(&canvas, "erreur");
        keys(&mut app, &mut canvas, "=");
        assert!(!app.line.is_fixed());
        keys(&mut app, &mut canvas, "C999999999999*999999999999=*2+2/3");
        capture(&canvas, "long");
        keys(&mut app, &mut canvas, "=");
        capture(&canvas, "puissance");

        // Le ruban : hier en dessous, et un appui reprend un résultat.
        app.ribbon.add_yesterday("3,7 × 3", "11,1");
        app.event(Event::Action, system);
        app.draw(&mut canvas, false);
        assert!(app.header().back);
        capture(&canvas, "ruban");
        let look = Look {
            day: true,
            size: Size::Largest,
        };
        canvas.set_look(look);
        app.draw(&mut canvas, true);
        capture(&canvas, "ruban-jour-grand");
        tap(&mut app, &mut canvas, at(180.0, 80.0));
        assert!(app.page.is_none());
        assert_eq!(app.line.shown(), "600");
        keys(&mut app, &mut canvas, "-15%");
        capture(&canvas, "jour-grand");

        // La question arrive sur un ruban déjà affiché.
        app.event(Event::Action, system);
        app.draw(&mut canvas, false);
        app.event(Event::Action, system);
        app.draw(&mut canvas, false);
        capture(&canvas, "effacer");
        tap(&mut app, &mut canvas, at(270.0, 652.0));
        assert_eq!(app.ribbon.entries(), []);
        assert!(app.header().action.is_none());
        capture(&canvas, "ruban-vide");
        assert_eq!(App::new(folder.clone()).ribbon.entries(), []);
        fs::remove_dir_all(folder)
    }
}
