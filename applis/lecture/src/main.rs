//! Lecture : les livres reçus par Dépôt, sur une étagère, et une page sans rien autour.

mod book;
mod epub;
mod layout;
mod library;
mod markup;
mod panel;
mod plain;
mod reader;
mod shelf;

use std::{
    collections::BTreeMap,
    fs, io,
    path::{Path, PathBuf},
    process::ExitCode,
    time::{Duration, Instant},
};

use appli::{
    canvas::{Canvas, Rect, WIDTH, at},
    file,
    program::{Access, Action, Event, Header, Needs, Program, Sign, System},
    protocol::RECEIVED,
    text,
    theme::{self, MARGIN},
    widgets::{self, Kind, Press, TOUCH, Touch},
};
use layout::Setting;
use library::Library;
use panel::Panel;
use reader::{Place, Reader};
use serde::{Deserialize, Serialize};
use shelf::Shelf;

/// Temps entre deux regards sur les fils qui lisent.
const GLANCE: Duration = Duration::from_millis(100);
const REASON: &str = "Pour lire les livres reçus par Dépôt.";
/// Où on en est dans chaque livre.
const KEPT: &str = "marque-pages.json";

fn main() -> ExitCode {
    // L'interface lance l'appli dans le dossier de ses fichiers.
    appli::run(App::new(PathBuf::from(RECEIVED), PathBuf::from(".")))
}

/// De quoi reprendre au prochain lancement.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(default)]
struct Kept {
    /// Le fichier du livre en cours.
    current: Option<String>,
    places: BTreeMap<String, Place>,
    setting: Setting,
    speed: f32,
}

impl Default for Kept {
    fn default() -> Self {
        Self {
            current: None,
            places: BTreeMap::new(),
            setting: Setting::default(),
            speed: reader::SPEED,
        }
    }
}

/// Ce qui empêche de lire.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Obstacle {
    /// Ce Rustine ne sait pas partager les fichiers reçus.
    Old,
    Unasked,
    Refused,
    /// Les livres se lisent encore.
    Reading,
    /// Aucun livre.
    Empty,
}

enum Screen {
    Shelf(Shelf),
    Page,
    Panel(Panel),
}

struct App {
    folder: PathBuf,
    home: PathBuf,
    library: Library,
    access: Access,
    screen: Screen,
    /// Le livre ouvert.
    reader: Option<Reader>,
    kept: Kept,
    /// Le bouton qui lève l'obstacle.
    press: Press,
    help: Option<Rect>,
    told: Option<(Obstacle, bool)>,
    notice: Option<&'static str>,
    redraw: bool,
}

impl App {
    fn new(folder: PathBuf, home: PathBuf) -> Self {
        // Un fichier absent ou abîmé : on repart du début des livres.
        let kept = fs::read(home.join(KEPT)).unwrap_or_default();
        Self {
            library: Library::new(folder.clone(), home.clone()),
            kept: serde_json::from_slice(&kept).unwrap_or_default(),
            folder,
            home,
            access: Access::Unknown,
            screen: Screen::Shelf(Shelf::default()),
            reader: None,
            press: Press::default(),
            help: None,
            told: None,
            notice: None,
            redraw: true,
        }
    }

    fn show(&mut self, screen: Screen) {
        self.screen = screen;
        self.redraw = true;
    }

    fn obstacle(&self) -> Option<Obstacle> {
        // Sans accord, on ne voit que le dossier au-dessus : un Rustine trop ancien ne l'a pas.
        let known = self.folder.parent().is_some_and(Path::exists);
        match self.access {
            _ if !known => Some(Obstacle::Old),
            Access::Unknown => Some(Obstacle::Unasked),
            Access::Refused => Some(Obstacle::Refused),
            Access::Allowed => match self.library.volumes() {
                None => Some(Obstacle::Reading),
                // Un fichier refusé se dit sur l'étagère.
                Some([]) if self.library.refused().is_empty() => Some(Obstacle::Empty),
                Some(_) => None,
            },
        }
    }

    /// Ouvre un livre, ou le montre s'il l'est déjà.
    fn open(&mut self, file: &str) {
        self.notice = None;
        if self.reader.as_ref().is_some_and(|open| open.file == file) {
            self.show(Screen::Page);
        } else {
            self.library.open(file);
        }
        self.redraw = true;
    }

    /// Relève ce que les fils ont lu.
    fn follow(&mut self) {
        if self.library.look() {
            self.redraw = true;
            // Le fichier du livre ouvert a pu partir.
            let volumes = self.library.volumes().unwrap_or_default();
            let gone = |open: &Reader| volumes.iter().all(|volume| volume.file != open.file);
            if self.reader.as_ref().is_some_and(gone) {
                self.reader = None;
                self.show(Screen::Shelf(Shelf::default()));
            }
        }
        let Some((file, book)) = self.library.opened() else {
            return;
        };
        self.redraw = true;
        let Some(book) = book else {
            self.notice = Some("Ce livre ne s'ouvre pas.");
            return;
        };
        let place = self.kept.places.get(&file).copied().unwrap_or_default();
        let (setting, speed) = (self.kept.setting, self.kept.speed);
        self.reader = Some(Reader::new(file, book, place, setting, speed));
        self.show(Screen::Page);
        self.save();
    }

    fn save(&mut self) {
        let Some(reader) = &self.reader else {
            return;
        };
        let mut kept = self.kept.clone();
        kept.current = Some(reader.file.clone());
        kept.places.insert(reader.file.clone(), reader.place);
        (kept.setting, kept.speed) = (reader.setting, reader.speed);
        if kept == self.kept {
            return;
        }
        let text = serde_json::to_vec(&kept).map_err(io::Error::from);
        match text.and_then(|text| file::replace(&self.home.join(KEPT), &text)) {
            Ok(()) => self.kept = kept,
            Err(e) => eprintln!("marque-pages : {e}"),
        }
    }

    fn draw_obstacle(&mut self, canvas: &mut Canvas, obstacle: Obstacle, full: bool) {
        let told = Some((obstacle, self.press.current().is_some()));
        if !full && self.told == told {
            return;
        }
        self.told = told;
        let (title, detail, button) = match obstacle {
            Obstacle::Old => (
                "Rustine 24 est nécessaire",
                "Cette version ne sait pas encore partager les fichiers reçus. La nouvelle se \
                 trouve dans les Réglages, à la ligne Version de Rustine.",
                None,
            ),
            Obstacle::Unasked => (
                "Tes livres sont dans les fichiers reçus",
                "Rustine attend ton accord.",
                Some("Demander l'accès"),
            ),
            Obstacle::Refused => (
                "Les fichiers reçus sont refusés à Lecture",
                "Tu peux les autoriser dans les Réglages, à la ligne Accès aux fichiers.",
                None,
            ),
            Obstacle::Reading => (
                "Je range tes livres",
                "La première fois prend un moment.",
                None,
            ),
            Obstacle::Empty => (
                "Aucun livre",
                "Envoie avec Dépôt des livres en EPUB sans verrou, ou en texte.",
                Some("Ouvrir Dépôt"),
            ),
        };
        canvas.clear(theme::BACKGROUND);
        let room = WIDTH - 2.0 * MARGIN;
        let mut x = MARGIN + 6.0;
        for (color, width, height) in [(0, 58.0, 206.0), (1, 44.0, 176.0), (3, 50.0, 190.0)] {
            let place = Rect::new(x, MARGIN + 220.0 - height, width, height);
            shelf::draw_spine(canvas, place, color, "");
            x += width + 4.0;
        }
        let board = [at(MARGIN + 3.0, 242.0), at(MARGIN + room - 3.0, 242.0)];
        canvas.stroke(&board, 6.0, theme::LINE);
        let mut y = 272.0;
        y += canvas.paragraph(at(MARGIN, y), text::TITLE, theme::TEXT, title, room) + 8.0;
        canvas.paragraph(at(MARGIN, y), text::BODY, theme::TEXT_SOFT, detail, room);
        let place = Rect::new(MARGIN, canvas.height() - MARGIN - TOUCH, room, TOUCH);
        self.help = button.map(|_| place);
        if let Some(label) = button {
            let pressed = self.press.current().is_some();
            widgets::button(canvas, place, Kind::Main, None, label, pressed);
        }
    }
}

impl Program for App {
    fn header(&self) -> Header {
        let word = |label: &str| {
            Some(Action {
                sign: Sign::Word,
                label: label.to_owned(),
            })
        };
        let (title, action) = match (&self.screen, &self.reader) {
            (Screen::Page, Some(reader)) => {
                let label = if reader.can_return() { "Revenir" } else { "Aa" };
                (reader.title(), word(label))
            }
            (Screen::Panel(_), Some(reader)) => (&*reader.book.title, None),
            _ => {
                let action = self.obstacle().is_none().then(|| word("Ajouter"));
                return Header {
                    action: action.flatten(),
                    ..Header::new("Lecture")
                };
            }
        };
        Header {
            back: true,
            action,
            ..Header::new(title)
        }
    }

    fn needs(&self) -> Needs {
        Needs {
            // Une page se lit plus longtemps que l'écran ne reste allumé.
            awake: matches!(self.screen, Screen::Page),
            ..Needs::default()
        }
    }

    fn touch(&mut self, touch: Touch, system: &mut System) {
        let obstacle = self.obstacle();
        match (&mut self.screen, &mut self.reader) {
            (Screen::Page, Some(reader)) => {
                if reader.touch(touch) {
                    self.save();
                }
            }
            (Screen::Panel(panel), Some(reader)) => {
                if panel.touch(touch, reader) {
                    self.show(Screen::Page);
                    self.save();
                }
            }
            (Screen::Shelf(rack), _) if obstacle.is_none() => {
                let file = match rack.touch(touch) {
                    None => return,
                    Some(shelf::Wish::Resume) => self.kept.current.clone(),
                    Some(shelf::Wish::Open(index)) => {
                        let volume = self.library.volumes().and_then(|all| all.get(index));
                        volume.map(|volume| volume.file.clone())
                    }
                };
                if let Some(file) = file {
                    self.open(&file);
                }
            }
            _ => {
                let help = self
                    .help
                    .filter(|help| self.press.handle(touch, &[*help]).is_some());
                match obstacle {
                    Some(Obstacle::Unasked) if help.is_some() => system.ask_files(REASON),
                    Some(Obstacle::Empty) if help.is_some() => system.open_depot(),
                    _ => {}
                }
            }
        }
    }

    fn event(&mut self, event: Event, system: &mut System) {
        self.access = system.files();
        match event {
            Event::Show => {
                match self.obstacle() {
                    Some(Obstacle::Old | Obstacle::Refused) => {}
                    Some(Obstacle::Unasked) => system.ask_files(REASON),
                    _ => self.library.refresh(),
                }
                if let Some(reader) = &mut self.reader {
                    reader.release();
                }
            }
            Event::Hide => {
                self.press = Press::default();
                if let Some(reader) = &mut self.reader {
                    reader.release();
                }
                match &mut self.screen {
                    Screen::Shelf(rack) => rack.release(),
                    Screen::Panel(panel) => panel.release(),
                    Screen::Page => {}
                }
                self.save();
            }
            Event::Close => self.save(),
            Event::FilesRefused => self.redraw = true,
            Event::Back => {
                self.save();
                match self.screen {
                    Screen::Panel(_) => self.show(Screen::Page),
                    _ => self.show(Screen::Shelf(Shelf::default())),
                }
            }
            Event::Action => match (&self.screen, &mut self.reader) {
                (Screen::Page, Some(reader)) if reader.can_return() => {
                    reader.go_back();
                    self.save();
                }
                (Screen::Page, Some(_)) => self.show(Screen::Panel(Panel::default())),
                _ => system.open_depot(),
            },
            _ => {}
        }
    }

    fn deadline(&self) -> Option<Instant> {
        self.library.is_busy().then(|| Instant::now() + GLANCE)
    }

    fn tick(&mut self, system: &mut System) {
        self.access = system.files();
        self.follow();
    }

    fn draw(&mut self, canvas: &mut Canvas, full: bool) {
        let full = full | std::mem::take(&mut self.redraw);
        let obstacle = self.obstacle();
        match (&mut self.screen, &mut self.reader) {
            (Screen::Page, Some(reader)) => reader.draw(canvas, full),
            (Screen::Panel(panel), Some(reader)) => {
                let excerpt = reader.excerpt();
                panel.draw(canvas, reader, &excerpt, full);
            }
            (Screen::Shelf(rack), _) if obstacle.is_none() => {
                let current = self.kept.current.as_deref();
                rack.draw(canvas, &self.library, current, self.notice, full);
            }
            _ => self.draw_obstacle(canvas, obstacle.unwrap_or(Obstacle::Empty), full),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::{env, process, thread};

    use appli::{
        canvas::Point,
        theme::{Look, Size},
        widgets::Phase,
    };
    use library::{Card, Volume};

    use super::*;

    struct Bench {
        app: App,
        canvas: Canvas,
    }

    impl Bench {
        fn new(name: &str) -> io::Result<Self> {
            let home = env::temp_dir().join(format!("rustine-lecture-{name}-{}", process::id()));
            let _ = fs::remove_dir_all(&home);
            fs::create_dir_all(home.join("recus"))?;
            Self::open(home, Access::Allowed)
        }

        fn open(home: PathBuf, access: Access) -> io::Result<Self> {
            let mut bench = Self {
                app: App::new(home.join("recus"), home),
                canvas: Canvas::new(720, 1384).map_err(io::Error::other)?,
            };
            bench.app.access = access;
            bench.event(Event::Show);
            Ok(bench)
        }

        fn event(&mut self, event: Event) {
            let access = self.app.access;
            self.app.event(event, &mut System::with_access(access));
            self.settle();
        }

        fn settle(&mut self) {
            for _ in 0..4000 {
                self.app.follow();
                if !self.app.library.is_busy() {
                    break;
                }
                thread::sleep(Duration::from_millis(1));
            }
            self.app.draw(&mut self.canvas, false);
        }

        fn touch(&mut self, at: Point, phase: Phase) {
            let touch = Touch {
                finger: 0,
                phase,
                at,
            };
            self.app.touch(touch, &mut System::default());
            self.settle();
        }

        fn tap(&mut self, x: f32, y: f32) {
            self.touch(at(x, y), Phase::Down);
            self.touch(at(x, y), Phase::Up);
        }

        fn place(&self) -> (String, usize) {
            let reader = self.app.reader.as_ref();
            let place = reader.map(|open| (open.title().to_owned(), open.place.letter));
            place.unwrap_or_default()
        }

        fn looks(&mut self, name: &str) {
            for (day, size, suffix) in [
                (true, Size::Normal, "-jour"),
                (false, Size::Largest, "-grand"),
                (false, Size::Normal, ""),
            ] {
                self.canvas.set_look(Look { day, size });
                self.app.draw(&mut self.canvas, true);
                if let Some(folder) = env::var_os("RUSTINE_CAPTURES") {
                    let path = PathBuf::from(folder).join(format!("lecture-{name}{suffix}.ppm"));
                    assert!(self.canvas.save(&path).is_ok());
                }
            }
        }
    }

    const BOTTOM: f32 = 652.0;
    const DOTS: f32 = 636.0;

    #[test]
    fn a_book_is_read_and_remembered() -> io::Result<()> {
        let mut bench = Bench::new("lit")?;
        assert_eq!(bench.app.obstacle(), Some(Obstacle::Empty));
        bench.looks("vide");
        let home = bench.app.home.clone();
        epub::sample::write(&home.join("recus/phare.epub"), false)?;
        epub::sample::write(&home.join("recus/cadenas.epub"), true)?;
        bench.event(Event::Show);
        bench.looks("refus");
        bench.tap(50.0, 200.0);
        assert_eq!(bench.place(), ("Le phare".to_owned(), 0));
        bench.tap(300.0, 300.0);
        assert_eq!(bench.place(), ("La lampe".to_owned(), 0));
        bench.looks("debut");
        bench.tap(300.0, 300.0);
        let (title, letter) = bench.place();
        assert!(title == "La lampe" && letter > 200, "{title} {letter}");
        // Reculer ramène au début, puis à la fin du chapitre d'avant.
        bench.tap(40.0, 300.0);
        bench.tap(40.0, 300.0);
        assert_eq!(bench.place(), ("Le phare".to_owned(), 0));
        // Glisser tourne aussi la page.
        bench.touch(at(300.0, 300.0), Phase::Down);
        bench.touch(at(200.0, 310.0), Phase::Up);
        assert_eq!(bench.place(), ("La lampe".to_owned(), 0));

        // Le dernier point finit le livre, et on peut en revenir.
        bench.touch(at(300.0, DOTS), Phase::Down);
        bench.touch(at(330.0, DOTS), Phase::Move);
        bench.looks("points");
        bench.touch(at(330.0, DOTS), Phase::Up);
        assert_eq!(bench.place().0, "L’aube");
        bench.looks("fin");
        bench.event(Event::Action);
        assert_eq!(bench.place(), ("La lampe".to_owned(), 0));
        bench.tap(300.0, 300.0);
        let kept = bench.place();
        bench.event(Event::Hide);

        let mut again = Bench::open(home.clone(), Access::Allowed)?;
        again.looks("etagere");
        again.tap(180.0, BOTTOM);
        assert_eq!(again.place(), kept);
        // Le livre s'en va.
        fs::remove_file(home.join("recus/phare.epub"))?;
        again.event(Event::Show);
        assert!(again.app.reader.is_none());
        fs::remove_dir_all(home)
    }

    #[test]
    fn letters_grow_without_losing_the_place() -> io::Result<()> {
        let mut bench = Bench::new("taille")?;
        let home = bench.app.home.clone();
        epub::sample::write(&home.join("recus/phare.epub"), false)?;
        bench.event(Event::Show);
        bench.tap(50.0, 200.0);
        bench.tap(300.0, 300.0);
        bench.tap(300.0, 300.0);
        let before = bench.place();
        bench.event(Event::Action);
        bench.looks("reglages");
        for _ in 0..3 {
            bench.tap(310.0, 40.0);
        }
        bench.looks("reglages-grands");
        bench.event(Event::Back);
        let after = bench.place();
        assert!(after.0 == before.0 && after.1 <= before.1 && after.1 > 0);
        bench.looks("grandes-lettres");
        // Un autre chapitre, par la liste.
        bench.event(Event::Action);
        bench.tap(100.0, 527.0);
        assert_eq!(bench.place(), ("L’aube".to_owned(), 0));
        fs::remove_dir_all(home)
    }

    #[test]
    fn it_says_what_it_needs() -> io::Result<()> {
        let bench = Bench::new("accord")?;
        let home = bench.app.home.clone();
        let mut bench = Bench::open(home.clone(), Access::Unknown)?;
        assert_eq!(bench.app.obstacle(), Some(Obstacle::Unasked));
        bench.looks("accord");
        bench.app.access = Access::Refused;
        bench.looks("interdit");
        fs::remove_dir_all(home)?;
        assert_eq!(bench.app.obstacle(), Some(Obstacle::Old));
        bench.looks("ancien");
        Ok(())
    }

    #[test]
    fn a_full_shelf_to_look_at() -> io::Result<()> {
        let mut bench = Bench::new("pleine")?;
        let volumes = [
            ("Vingt mille lieues sous les mers", 870_000),
            ("Le Horla", 60_000),
            ("Germinal", 1_050_000),
            ("Candide", 180_000),
            ("Les Trois Mousquetaires", 1_350_000),
            ("Cyrano de Bergerac", 220_000),
            ("Notre-Dame de Paris", 1_050_000),
            ("Carmen", 110_000),
            ("Les Fleurs du mal", 190_000),
        ]
        .map(|(title, letters)| Volume {
            file: format!("{title}.epub"),
            card: Card {
                title: title.to_owned(),
                author: String::new(),
                letters,
            },
        });
        bench.app.kept.current = volumes.first().map(|volume| volume.file.clone());
        bench.app.library.pretend(volumes.to_vec());
        bench.looks("pleine");
        bench.touch(at(100.0, 200.0), Phase::Down);
        bench.looks("tiree");
        fs::remove_dir_all(&bench.app.home)
    }
}
