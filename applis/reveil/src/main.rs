//! Réveil : le temps qu'il reste à dormir, et la liste des réveils.
//!
//! L'appli ne sonne pas elle-même. Elle confie ses réveils au système, qui s'en charge même si
//! elle est fermée ou si le téléphone a redémarré.

mod editor;
mod list;
mod ring;

use std::{
    fs, io,
    path::PathBuf,
    process::ExitCode,
    time::{Instant, UNIX_EPOCH},
};

use appli::{
    canvas::{Canvas, Point, Rect, WIDTH, at},
    clock::Clock,
    file, icons,
    program::{Event, Header, Program, System},
    scroll::Scroll,
    text::{self, Style},
    theme::{self, MARGIN},
    widgets::{self, Kind, Press, SWITCH, TOUCH, Touch},
};
use editor::{Choice, Editor};
use list::{Entry, List};

const FILE: &str = "reveils";
/// Heure proposée pour un nouveau réveil : 7 h.
const FIRST: u16 = 7 * 60;

const CENTER: Point = at(WIDTH / 2.0, 148.0);
const BIG: Style = text::HOUR.exactly(0.64);
/// Un point du cadran vaut ce nombre de secondes : le tour fait douze heures.
const POINT: i64 = 720;
const LIST_TOP: f32 = 304.0;
const ROW: f32 = 80.0;
const ROOM: f32 = WIDTH - 2.0 * MARGIN;
/// Place du bouton, marges comprises.
const FOOT: f32 = TOUCH + 2.0 * MARGIN;
const TIME: Style = Style {
    size: 40.0,
    line: 40.0,
    spacing: -0.02,
    ..text::TITLE.exactly(1.0)
};

fn main() -> ExitCode {
    appli::run(App::new(PathBuf::from(FILE)))
}

fn now() -> i64 {
    let elapsed = UNIX_EPOCH.elapsed().unwrap_or_default();
    i64::try_from(elapsed.as_secs()).unwrap_or_default()
}

/// Ce que montre le cadran.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Dial {
    figures: String,
    caption: String,
    position: Option<u16>,
}

/// Temps restant avant `at`, qui vient d'un réveil repoussé si `snoozed`.
fn dial(at: Option<i64>, snoozed: bool, now: i64) -> Dial {
    let Some(at) = at else {
        return Dial {
            figures: "Libre".to_owned(),
            caption: "aucun réveil prévu".to_owned(),
            position: None,
        };
    };
    let left = (at - now).max(0);
    let minutes = (left + 59) / 60;
    let figures = match (minutes / 60, minutes % 60) {
        (0, minutes) => format!("{minutes}\u{a0}min"),
        (24.., _) => Clock::at(at).weekday_name().to_owned(),
        (hours, minutes) => format!("{hours}\u{a0}h\u{a0}{minutes:02}"),
    };
    let caption = if minutes >= 24 * 60 {
        format!("à {}", Clock::at(at).time())
    } else if snoozed {
        "encore un peu".to_owned()
    } else if (60..14 * 60).contains(&minutes) && Clock::at(at).hour() < 12 {
        "de sommeil".to_owned()
    } else {
        "avant la sonnerie".to_owned()
    };
    let position = u16::try_from((left + POINT / 2) / POINT).unwrap_or(u16::MAX);
    Dial {
        figures,
        caption,
        position: Some(position.min(60)),
    }
}

/// Une ligne sous le cadran.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Row {
    time: String,
    words: String,
    /// Interrupteur, sauf pour le réveil repoussé.
    on: Option<bool>,
}

#[derive(Clone, Debug, PartialEq)]
struct Shown {
    dial: Dial,
    rows: Vec<Row>,
    offset: f32,
    held: Option<usize>,
    button: bool,
}

struct App {
    /// L'heure qu'il est. Les essais en choisissent une.
    now: fn() -> i64,
    file: PathBuf,
    list: List,
    /// Moment où le réveil repoussé sonnera.
    snoozed: Option<i64>,
    editor: Option<Editor>,
    visible: bool,
    scroll: Scroll,
    press: Press,
    height: f32,
    shown: Option<Shown>,
    redraw: bool,
}

impl App {
    fn new(file: PathBuf) -> Self {
        let list = match fs::read_to_string(&file) {
            Ok(text) => List::parse(&text),
            Err(e) => {
                if e.kind() != io::ErrorKind::NotFound {
                    eprintln!("{FILE} : {e}");
                }
                List::default()
            }
        };
        Self {
            now,
            file,
            list,
            snoozed: None,
            editor: None,
            visible: false,
            scroll: Scroll::default(),
            press: Press::default(),
            height: 692.0,
            shown: None,
            redraw: true,
        }
    }

    /// Garde les réveils, et les confie au système.
    fn save(&self, system: &mut System) {
        system.set_alarms(self.list.active());
        if let Err(e) = file::replace(&self.file, self.list.to_text().as_bytes()) {
            eprintln!("{FILE} : {e}");
        }
    }

    /// Fait ce que demande l'écran de réglage.
    fn edit(&mut self, choice: Choice, system: &mut System) {
        let Some(editor) = &mut self.editor else {
            return;
        };
        match (choice, editor.index) {
            // Un nouveau réveil n'existe qu'une fois ajouté.
            (Choice::Changed, None) => return,
            (Choice::Changed, Some(index)) => {
                editor.entry.arm((self.now)());
                if let Some(entry) = self.list.0.get_mut(index) {
                    *entry = editor.entry;
                }
            }
            (Choice::Remove, Some(index)) => {
                if index < self.list.0.len() {
                    self.list.0.remove(index);
                }
                self.close_editor();
            }
            (Choice::Add | Choice::Remove, _) => {
                editor.entry.arm((self.now)());
                self.list.0.push(editor.entry);
                self.close_editor();
            }
        }
        self.save(system);
    }

    fn close_editor(&mut self) {
        self.editor = None;
        self.list.sort();
        self.redraw = true;
    }

    fn rows(&self, now: i64) -> Vec<Row> {
        let snoozed = self.snoozed.map(|at| Row {
            time: Clock::at(at).time(),
            words: "Repoussé. Touche pour l'annuler".to_owned(),
            on: None,
        });
        let entries = self.list.0.iter().map(|entry| Row {
            time: entry.time(),
            words: entry.words(now),
            on: Some(entry.on),
        });
        snoozed.into_iter().chain(entries).collect()
    }

    fn window(&self) -> Rect {
        Rect::new(0.0, 0.0, WIDTH, self.height - FOOT)
    }

    fn button(&self) -> Rect {
        Rect::new(MARGIN, self.height - MARGIN - TOUCH, ROOM, TOUCH)
    }

    /// Agit sur la ligne touchée : l'interrupteur à droite, le réglage ailleurs.
    fn tap(&mut self, place: Point, system: &mut System) {
        let Some(mut row) = row_at(place, self.rows((self.now)()).len()) else {
            return;
        };
        if self.snoozed.is_some() {
            if row == 0 {
                self.snoozed = None;
                system.forget_snooze();
                return;
            }
            row -= 1;
        }
        let Some(entry) = self.list.0.get_mut(row) else {
            return;
        };
        if place.x < WIDTH - MARGIN - SWITCH.0 - 28.0 {
            self.editor = Some(Editor::new(*entry, Some(row)));
            self.redraw = true;
            return;
        }
        if entry.on {
            entry.on = false;
        } else {
            entry.arm((self.now)());
        }
        self.save(system);
    }

    fn draw_list(&mut self, canvas: &mut Canvas, full: bool) {
        let now = (self.now)();
        let rows = self.rows(now);
        let next = self.snoozed.into_iter().chain(self.list.next(now)).min();
        let wanted = Shown {
            dial: dial(next, next.is_some() && next == self.snoozed, now),
            held: self
                .scroll
                .held()
                .and_then(|place| row_at(place, rows.len())),
            rows,
            offset: self.scroll.offset(),
            button: self.press.current().is_some(),
        };
        if !full && self.shown.as_ref() == Some(&wanted) {
            return;
        }
        canvas.clear(theme::BACKGROUND);
        let window = self.window();
        canvas.clipped(window.y, window.y + window.h, |canvas| {
            draw_dial(canvas, wanted.offset, &wanted.dial);
            draw_rows(canvas, LIST_TOP - wanted.offset, &wanted);
        });
        let kind = if self.list.is_full() {
            Kind::Disabled
        } else if self.list.0.is_empty() {
            Kind::Main
        } else {
            Kind::Secondary
        };
        let label = "Ajouter un réveil";
        let icon = Some(icons::ADD);
        widgets::button(canvas, self.button(), kind, icon, label, wanted.button);
        self.shown = Some(wanted);
    }
}

/// Ligne sous ce point de la page.
fn row_at(place: Point, count: usize) -> Option<usize> {
    let mut top = LIST_TOP;
    (0..count).find(|_| {
        let row = Rect::new(MARGIN, top, ROOM, ROW);
        top += ROW;
        row.contains(place)
    })
}

/// Hauteur de la page, marge comprise.
fn page_height(rows: usize) -> f32 {
    LIST_TOP + (0..rows).map(|_| ROW).sum::<f32>() + MARGIN
}

fn draw_dial(canvas: &mut Canvas, offset: f32, dial: &Dial) {
    let center = at(CENTER.x, CENTER.y - offset);
    ring::draw(canvas, center, 60, 5, dial.position);
    let style = canvas.fitted(BIG, &dial.figures, 212.0);
    let band = Rect::new(center.x - 110.0, center.y - 42.0, 220.0, 56.0);
    canvas.centered(band, style, theme::TEXT, &dial.figures);
    let style = canvas.fitted(text::BODY, &dial.caption, 190.0);
    let band = Rect::new(center.x - 100.0, center.y + 18.0, 200.0, 28.0);
    canvas.centered(band, style, theme::TEXT, &dial.caption);
}

fn draw_rows(canvas: &mut Canvas, top: f32, shown: &Shown) {
    let mut y = top;
    if !shown.rows.is_empty() {
        let height = (shown.rows.iter()).map(|_| ROW).sum();
        let card = Rect::new(MARGIN, y, ROOM, height);
        canvas.rounded(card, theme::RADIUS, theme::SURFACE);
    }
    for (index, row) in shown.rows.iter().enumerate() {
        let place = Rect::new(MARGIN, y, ROOM, ROW);
        let held = shown.held == Some(index);
        if held {
            canvas.rounded(place, theme::RADIUS, theme::TEXT);
        } else if index > 0 && shown.held != Some(index - 1) {
            canvas.fill(Rect::new(MARGIN, y, ROOM, 1.0), theme::LINE);
        }
        let (ink, soft) = match (held, row.on) {
            (true, _) => (theme::BACKGROUND, theme::BACKGROUND),
            (_, Some(false)) => (theme::TEXT_SOFT, theme::TEXT_SOFT),
            _ => (theme::TEXT, theme::TEXT_SOFT),
        };
        let left = MARGIN + 16.0;
        let space = if row.on.is_some() {
            SWITCH.0 + 16.0
        } else {
            0.0
        };
        let style = canvas.fitted(text::DETAIL, &row.words, ROOM - 32.0 - space);
        let block = TIME.line + style.line;
        let first = y + (ROW - block) / 2.0;
        canvas.text(at(left, first), TIME, ink, &row.time);
        canvas.text(at(left, first + TIME.line), style, soft, &row.words);
        if let Some(on) = row.on {
            let corner = at(MARGIN + ROOM - 16.0 - SWITCH.0, y + (ROW - SWITCH.1) / 2.0);
            widgets::switch(canvas, corner, on);
        }
        y += ROW;
    }
}

impl Program for App {
    fn header(&self) -> Header {
        let Some(editor) = &self.editor else {
            return Header::new("Réveil");
        };
        let title = if editor.index.is_some() {
            "Réglage"
        } else {
            "Nouveau réveil"
        };
        Header {
            back: true,
            ..Header::new(title)
        }
    }

    fn touch(&mut self, touch: Touch, system: &mut System) {
        if let Some(editor) = &mut self.editor {
            if let Some(choice) = editor.touch(touch, self.height, system) {
                self.edit(choice, system);
            }
            return;
        }
        if self.press.handle(touch, &[self.button()]).is_some() && !self.list.is_full() {
            self.editor = Some(Editor::new(Entry::new(FIRST), None));
            self.redraw = true;
            return;
        }
        let height = page_height(self.rows((self.now)()).len());
        if let Some(place) = self.scroll.touch(touch, self.window(), height) {
            self.tap(place, system);
        }
    }

    fn event(&mut self, event: Event, system: &mut System) {
        match event {
            Event::Show => {
                self.visible = true;
                self.list.retire((self.now)());
                // Redit à chaque fois : le système répond s'il y a un réveil repoussé.
                system.set_alarms(self.list.active());
                if !self.list.0.is_empty() {
                    system.kept("Tes réveils sont gardés.");
                }
            }
            Event::Hide => {
                self.visible = false;
                self.scroll.release();
                self.press = Press::default();
                if let Some(editor) = &mut self.editor {
                    editor.release();
                }
            }
            Event::Snoozed(at) => self.snoozed = at,
            Event::Back => self.close_editor(),
            _ => {}
        }
    }

    fn deadline(&self) -> Option<Instant> {
        self.visible
            .then(|| Instant::now() + Clock::until_next_minute())
    }

    fn tick(&mut self, system: &mut System) {
        if self.visible && self.editor.is_none() && self.list.retire((self.now)()) {
            self.save(system);
        }
    }

    fn draw(&mut self, canvas: &mut Canvas, full: bool) {
        self.height = canvas.height();
        let full = std::mem::take(&mut self.redraw) || full;
        if let Some(editor) = &mut self.editor {
            editor.draw(canvas, (self.now)(), full);
        } else {
            self.draw_list(canvas, full);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::{env, process};

    use appli::widgets::Phase;

    use super::*;

    const EVENING: i64 = 1_798_843_380; // vendredi 1er janvier 2027, 23:43

    fn capture(canvas: &Canvas, name: &str) {
        if let Some(folder) = env::var_os("RUSTINE_CAPTURES") {
            let path = PathBuf::from(folder).join(format!("reveil-{name}.ppm"));
            assert!(canvas.save(&path).is_ok());
        }
    }

    fn slide(app: &mut App, canvas: &mut Canvas, from: Point, to: Point) {
        for (phase, at) in [(Phase::Down, from), (Phase::Move, to), (Phase::Up, to)] {
            let touch = Touch {
                finger: 0,
                phase,
                at,
            };
            app.touch(touch, &mut System::default());
            app.draw(canvas, false);
        }
    }

    fn tap(app: &mut App, canvas: &mut Canvas, place: Point) {
        slide(app, canvas, place, place);
    }

    #[test]
    fn the_dial_counts_the_night() {
        let seen = |left| {
            let Dial {
                figures, caption, ..
            } = dial(Some(EVENING + left), false, EVENING);
            format!("{figures} {caption}").replace('\u{a0}', " ")
        };
        assert_eq!(seen(7 * 3600 + 32 * 60), "7 h 32 de sommeil");
        assert_eq!(seen(61), "2 min avant la sonnerie");
        assert_eq!(seen(15 * 3600), "15 h 00 avant la sonnerie");
        assert_eq!(seen(2 * 86_400), "Dimanche à 23:43");
        let position = |left| dial(Some(EVENING + left), false, EVENING).position;
        assert_eq!(position(7 * 3600 + 32 * 60), Some(38));
        assert_eq!((position(0), position(86_400)), (Some(0), Some(60)));
        assert_eq!(dial(None, false, EVENING).position, None);
    }

    #[test]
    fn adds_changes_and_removes_an_alarm() -> Result<(), Box<dyn std::error::Error>> {
        let file = env::temp_dir().join(format!("rustine-reveil-{}", process::id()));
        let mut canvas = Canvas::new(720, 1384)?;
        let canvas = &mut canvas;
        let mut app = App::new(file.clone());
        app.event(Event::Show, &mut System::default());
        app.draw(canvas, true);
        capture(canvas, "vide");

        let button = app.button().center();
        tap(&mut app, canvas, button);
        capture(canvas, "nouveau");
        assert!(app.header().back);
        // La pastille va de 7 h à 6 h, puis le cadran passe aux minutes.
        let hour = |hour| ring::place(CENTER, ring::RADIUS, hour, 24);
        slide(&mut app, canvas, hour(7), hour(6));
        slide(
            &mut app,
            canvas,
            ring::place(CENTER, ring::RADIUS, 0, 60),
            ring::place(CENTER, ring::RADIUS, 45, 60),
        );
        for x in [40.0, 85.0, 130.0, 180.0, 226.0] {
            tap(&mut app, canvas, at(x, 360.0));
        }
        capture(canvas, "reglage");
        assert!(app.list.0.is_empty(), "pas encore ajouté");
        tap(&mut app, canvas, button);
        let first = |app: &App| app.list.0.first().map(|entry| (entry.time(), entry.on));
        assert_eq!(first(&app), Some(("06:45".to_owned(), true)));
        let words = app.list.0.first().map(|entry| entry.words(now()));
        assert_eq!(words.as_deref(), Some("Du lundi au vendredi"));

        // L'interrupteur, puis un réglage, qui rallume.
        let row = LIST_TOP + ROW / 2.0;
        tap(&mut app, canvas, at(300.0, row));
        assert_eq!(first(&app), Some(("06:45".to_owned(), false)));
        assert_eq!(App::new(file.clone()).list, app.list);
        tap(&mut app, canvas, at(80.0, row));
        tap(&mut app, canvas, at(300.0, 360.0));
        app.event(Event::Back, &mut System::default());
        app.draw(canvas, false);
        assert_eq!(first(&app), Some(("06:45".to_owned(), true)));

        app.event(Event::Snoozed(Some(now() + 500)), &mut System::default());
        app.list.0.push(Entry {
            on: false,
            ..Entry::new(570)
        });
        app.draw(canvas, false);
        capture(canvas, "liste");
        tap(&mut app, canvas, at(80.0, row));
        assert_eq!(app.snoozed, None);
        tap(&mut app, canvas, at(80.0, row));
        tap(&mut app, canvas, button);
        assert_eq!(first(&app), Some(("09:30".to_owned(), false)));

        let mut night = Entry::new(435);
        night.alarm.days = 0b011_1111;
        let mut late = Entry::new(570);
        late.alarm.days = 0b100_0000;
        late.on = false;
        app.list.0 = vec![night, late];
        app.now = || EVENING;
        app.draw(canvas, true);
        capture(canvas, "nuit");
        app.now = now;

        // Une longue liste défile, et s'arrête à vingt.
        for hour in 1..19 {
            app.list.0.push(Entry::new(hour * 60));
        }
        app.draw(canvas, true);
        slide(&mut app, canvas, at(180.0, 500.0), at(180.0, 100.0));
        assert!(app.scroll.offset() > 300.0 && app.list.is_full());
        capture(canvas, "longue");
        tap(&mut app, canvas, button);
        assert!(app.editor.is_none());
        canvas.set_look(theme::Look {
            day: true,
            size: theme::Size::Largest,
        });
        app.scroll = Scroll::default();
        app.draw(canvas, true);
        capture(canvas, "grand");
        tap(&mut app, canvas, at(80.0, row));
        app.draw(canvas, true);
        capture(canvas, "grand-reglage");
        Ok(fs::remove_file(file)?)
    }
}
