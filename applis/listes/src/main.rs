//! Listes : des choses à faire, qui descendent quand elles sont cochées.

mod board;
mod foot;
mod page;
mod store;
mod writer;

use std::{
    path::{Path, PathBuf},
    process::ExitCode,
    time::{Duration, Instant},
};

use appli::{
    canvas::Canvas,
    program::{Action, Event, Header, Needs, Program, Sign, System},
    widgets::Touch,
};
use board::Board;
use foot::Notice;
use page::Page;
use store::{List, MOST_LISTS, Store};
use writer::{Purpose, Writer};

/// Enregistrer attend la fin du mouvement, pour ne pas le saccader.
const PAUSE: Duration = Duration::from_millis(500);
/// Après un échec, avant de réessayer.
const RETRY: Duration = Duration::from_secs(10);

fn main() -> ExitCode {
    // L'interface lance l'appli dans le dossier de ses fichiers.
    appli::run(App::new(&PathBuf::from(".")))
}

/// Ce qui peut être rendu : une phrase, et les listes d'avant.
struct Undo {
    words: String,
    lists: Vec<List>,
}

struct App {
    store: Store,
    lists: Vec<List>,
    /// Liste ouverte.
    open: Option<usize>,
    board: Board,
    page: Page,
    writer: Option<Writer>,
    undo: Option<Undo>,
    /// Dernier enregistrement raté.
    error: Option<String>,
    save_at: Option<Instant>,
    redraw: bool,
}

impl App {
    fn new(folder: &Path) -> Self {
        let store = Store::new(folder);
        let lists = store.read();
        Self {
            store,
            lists,
            open: None,
            board: Board::default(),
            page: Page::default(),
            writer: None,
            undo: None,
            error: None,
            save_at: None,
            redraw: true,
        }
    }

    fn current(&mut self) -> Option<&mut List> {
        self.lists.get_mut(self.open?)
    }

    /// Les listes ont changé : ce qui pouvait être rendu ne l'est plus.
    fn changed(&mut self) {
        self.undo = None;
        self.save_at = Some(Instant::now() + PAUSE);
        self.redraw = true;
    }

    /// Change les listes, en gardant de quoi revenir en arrière.
    fn risk(&mut self, words: String, change: impl FnOnce(&mut Self)) {
        let lists = self.lists.clone();
        change(self);
        self.changed();
        self.undo = Some(Undo { words, lists });
    }

    fn save(&mut self) {
        if self.save_at.take().is_none() {
            return;
        }
        let before = self.error.take();
        if let Err(e) = self.store.write(&self.lists) {
            eprintln!("listes : {e}");
            self.error = Some("Pas enregistré".to_owned());
            self.save_at = Some(Instant::now() + RETRY);
        }
        self.redraw |= before != self.error;
    }

    /// L'action de la phrase du bas : réessayer, ou annuler.
    fn answer_notice(&mut self) {
        if self.error.is_some() {
            self.save();
        } else if let Some(undo) = self.undo.take() {
            self.lists = undo.lists;
            self.changed();
        }
    }

    fn write(&mut self, purpose: Purpose) {
        let text = match purpose {
            Purpose::NewList | Purpose::Add => None,
            Purpose::RenameList => self.current().map(|list| list.name.clone()),
            Purpose::Rename(item) => self
                .current()
                .and_then(|list| list.items.get(item))
                .map(|item| item.name.clone()),
        };
        self.writer = Some(Writer::new(purpose, &text.unwrap_or_default()));
        self.redraw = true;
    }

    /// Entrée a été touchée. Un nom vide ne change rien.
    fn written(&mut self, purpose: Purpose, text: &str) {
        if text.is_empty() {
            self.writer = None;
            self.redraw = true;
            return;
        }
        match purpose {
            Purpose::NewList => {
                let color = store::next_color(&self.lists);
                self.open = Some(self.lists.len());
                self.lists.push(List::new(text, color));
                self.page = Page::default();
                self.changed();
                self.write(Purpose::Add);
            }
            Purpose::Add => {
                if self.current().is_some_and(|list| list.add(text)) {
                    self.changed();
                } else if let Some(writer) = &mut self.writer {
                    writer.refuse(text);
                }
            }
            Purpose::RenameList => {
                if let Some(list) = self.current() {
                    text.clone_into(&mut list.name);
                }
                self.writer = None;
                self.changed();
            }
            Purpose::Rename(item) => {
                if let Some(item) = self.current().and_then(|list| list.items.get_mut(item)) {
                    text.clone_into(&mut item.name);
                }
                self.writer = None;
                self.changed();
            }
        }
    }

    fn touch_board(&mut self, touch: Touch) {
        let before = self.board.state();
        let choice = self.board.touch(touch);
        self.redraw |= before != self.board.state();
        match choice {
            Some(board::Choice::New) if self.lists.len() < MOST_LISTS => {
                self.write(Purpose::NewList);
            }
            Some(board::Choice::Open(index)) => {
                self.open = Some(index);
                self.page = Page::default();
                self.redraw = true;
            }
            Some(board::Choice::Notice) => self.answer_notice(),
            _ => {}
        }
    }

    fn touch_page(&mut self, touch: Touch, system: &mut System) {
        let before = self.page.state();
        let choice = self.page.touch(touch);
        self.redraw |= before != self.page.state();
        match choice {
            Some(page::Choice::Check(item)) => self.check(item, system),
            Some(page::Choice::Rename(item)) => self.write(Purpose::Rename(item)),
            Some(page::Choice::Remove(item)) => {
                let Some(name) = self
                    .current()
                    .and_then(|list| list.items.get(item))
                    .map(|item| item.name.clone())
                else {
                    return;
                };
                self.risk(format!("Supprimé : {name}"), |app| {
                    if let Some(list) = app.current() {
                        list.items.remove(item);
                    }
                });
            }
            Some(page::Choice::Add) => self.write(Purpose::Add),
            Some(page::Choice::Restart) => {
                self.risk("Liste recommencée".to_owned(), |app| {
                    if let Some(list) = app.current() {
                        list.restart();
                    }
                });
            }
            Some(page::Choice::RenameList) => self.write(Purpose::RenameList),
            Some(page::Choice::RemoveList) => {
                let Some(index) = self.open.take() else {
                    return;
                };
                let name = self.lists.get(index).map(|list| list.name.clone());
                let words = format!("Supprimée : {}", name.unwrap_or_default());
                self.risk(words, |app| {
                    app.lists.remove(index);
                });
            }
            Some(page::Choice::Notice) => self.answer_notice(),
            None => {}
        }
    }

    fn check(&mut self, index: usize, system: &mut System) {
        let Some(list) = self.open.and_then(|open| self.lists.get_mut(open)) else {
            return;
        };
        self.page.animate(list, index);
        let Some(item) = list.items.get_mut(index) else {
            return;
        };
        item.done = !item.done;
        // La dernière ligne cochée se sent un peu plus.
        system.vibrate(if list.is_finished() { 60 } else { 20 });
        self.changed();
    }

    fn back(&mut self) {
        if self.writer.take().is_none() {
            if self.page.editing {
                self.page.editing = false;
            } else {
                self.open = None;
            }
        }
        self.page.release();
        self.redraw = true;
    }
}

impl Program for App {
    fn header(&self) -> Header {
        if let Some(writer) = &self.writer {
            return Header {
                title: writer.purpose.title().to_owned(),
                action: None,
                back: true,
            };
        }
        let Some(list) = self.open.and_then(|open| self.lists.get(open)) else {
            return Header::new("Listes");
        };
        let label = if self.page.editing {
            "Terminé"
        } else {
            "Modifier"
        };
        Header {
            title: list.name.clone(),
            action: Some(Action {
                sign: Sign::Word,
                label: label.to_owned(),
            }),
            back: true,
        }
    }

    fn touch(&mut self, touch: Touch, system: &mut System) {
        if let Some(writer) = &mut self.writer {
            let purpose = writer.purpose;
            if let Some(text) = writer.touch(touch) {
                self.written(purpose, &text);
            }
        } else if self.open.is_some() {
            self.touch_page(touch, system);
        } else {
            self.touch_board(touch);
        }
    }

    fn event(&mut self, event: Event, system: &mut System) {
        match event {
            Event::Show if !self.lists.is_empty() => system.kept("Tes listes sont gardées."),
            Event::Hide | Event::Close => {
                self.save();
                self.board.release();
                self.page.release();
                if let Some(writer) = &mut self.writer {
                    writer.release();
                }
                self.redraw = true;
            }
            Event::Back => self.back(),
            Event::Action => {
                self.page.editing = !self.page.editing;
                self.page.release();
                self.redraw = true;
            }
            _ => {}
        }
    }

    fn needs(&self) -> Needs {
        Needs {
            keyboard: self.writer.is_some(),
            ..Needs::default()
        }
    }

    fn deadline(&self) -> Option<Instant> {
        let writer = self.writer.as_ref().and_then(Writer::deadline);
        let times = [self.save_at, self.page.deadline(), writer];
        times.into_iter().flatten().min()
    }

    fn tick(&mut self, _system: &mut System) {
        if let Some(writer) = &mut self.writer {
            writer.tick();
        }
        if self.save_at.is_some_and(|when| when <= Instant::now()) {
            self.save();
        }
        self.redraw |= self.page.is_moving();
    }

    fn draw(&mut self, canvas: &mut Canvas, full: bool) {
        let redraw = std::mem::take(&mut self.redraw) || full;
        let list = self.open.and_then(|open| self.lists.get(open));
        if let Some(writer) = &mut self.writer {
            let items = match writer.purpose {
                Purpose::Add => list.map_or(&[][..], |list| &list.items),
                _ => &[],
            };
            let written = items.iter().filter(|item| !item.done);
            writer.draw(canvas, written.map(|item| &*item.name), redraw);
            return;
        }
        if !redraw {
            return;
        }
        let notice: Notice<'_> = match (&self.error, &self.undo) {
            (Some(error), _) => Some((error, "Réessayer")),
            (None, Some(undo)) => Some((&undo.words, "Annuler")),
            (None, None) => None,
        };
        match list {
            Some(list) => self.page.draw(canvas, list, notice),
            None => self.board.draw(canvas, &self.lists, notice),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::{env, fs, io, process, thread};

    use appli::{
        canvas::{Point, at},
        theme::{Look, Size},
        widgets::Phase,
    };

    use super::*;

    const LISTS: &str = "# 0 Courses\n[x] Lait\n[ ] Tomates\n[x] Citrons\n[ ] Pain de campagne\n[x] Farine\n[ ] Café en grains\n[ ] Savon\n[ ] Piles\n# 1 Vacances\n[x] Billets\n[ ] Réserver la chambre du premier étage\n[ ] Arroser\n# 2 Valise\n[x] Brosse à dents\n[x] Chargeur\n# 3 À lire\n";

    struct Bench {
        folder: PathBuf,
        app: App,
        canvas: Canvas,
    }

    impl Bench {
        fn new(name: &str, text: &str) -> io::Result<Self> {
            let folder = env::temp_dir().join(format!("rustine-listes-{name}-{}", process::id()));
            fs::create_dir_all(&folder)?;
            fs::write(folder.join("listes.txt"), text)?;
            let mut bench = Self {
                app: App::new(&folder),
                folder,
                canvas: Canvas::new(720, 1384).map_err(io::Error::other)?,
            };
            bench.app.draw(&mut bench.canvas, true);
            Ok(bench)
        }

        fn tap(&mut self, place: Point) {
            for phase in [Phase::Down, Phase::Up] {
                let touch = Touch {
                    finger: 0,
                    phase,
                    at: place,
                };
                self.app.touch(touch, &mut System::default());
                self.app.draw(&mut self.canvas, false);
            }
        }

        fn event(&mut self, event: Event) {
            self.app.event(event, &mut System::default());
            self.app.draw(&mut self.canvas, false);
        }

        /// Attend la fin du mouvement et de l'enregistrement.
        fn settle(&mut self) {
            while self.app.deadline().is_some() {
                thread::sleep(Duration::from_millis(5));
                self.app.tick(&mut System::default());
                self.app.draw(&mut self.canvas, false);
            }
        }

        fn looks(&self, name: &str) -> io::Result<()> {
            match env::var_os("RUSTINE_CAPTURES") {
                Some(folder) => self
                    .canvas
                    .save(&PathBuf::from(folder).join(format!("listes-{name}.ppm"))),
                None => Ok(()),
            }
        }

        fn file(&self) -> io::Result<String> {
            fs::read_to_string(self.folder.join("listes.txt"))
        }
    }

    #[test]
    fn checks_finishes_and_restarts() -> io::Result<()> {
        let mut bench = Bench::new("cocher", LISTS)?;
        bench.looks("cartes")?;
        bench.tap(at(90.0, 90.0));
        assert_eq!(bench.app.header().title, "Courses");
        bench.looks("courses")?;
        // La première ligne restante, cinq fois : chacune laisse sa place à la suivante.
        for left in [4, 3, 2, 1, 0] {
            bench.tap(at(150.0, 100.0));
            if left == 4 {
                thread::sleep(Duration::from_millis(170));
                bench.app.tick(&mut System::default());
                bench.app.draw(&mut bench.canvas, false);
                bench.looks("mouvement")?;
            }
            bench.settle();
            assert_eq!(bench.app.current().map(|list| list.left()), Some(left));
        }
        assert!(bench.file()?.starts_with("# 0 Courses\n[x] Lait\n[x] Tom"));
        bench.looks("fini")?;
        bench.tap(at(260.0, 652.0)); // « Recommencer »
        assert_eq!(bench.app.current().map(|list| list.left()), Some(8));
        bench.looks("recommencee")?;
        bench.tap(at(300.0, 592.0)); // « Annuler »
        assert_eq!(bench.app.current().map(|list| list.left()), Some(0));
        bench.event(Event::Back);
        bench.looks("cartes-fini")?;
        assert!(bench.app.open.is_none());
        fs::remove_dir_all(&bench.folder)
    }

    #[test]
    fn writes_renames_and_removes() -> io::Result<()> {
        let mut bench = Bench::new("ecrire", "")?;
        bench.looks("aucune")?;
        bench.tap(at(180.0, 652.0)); // « Nouvelle liste »
        assert!(bench.app.needs().keyboard);
        bench.looks("nouvelle")?;
        let enter = at(320.0, 660.0);
        bench.tap(at(20.0, 504.0)); // « a »
        bench.tap(enter);
        // La liste existe, et se remplit : « z », « é », puis rien.
        for key in [at(57.0, 504.0), at(20.0, 452.0)] {
            bench.tap(key);
            bench.tap(enter);
        }
        bench.looks("ajouter")?;
        bench.tap(enter);
        bench.settle();
        assert_eq!(bench.file()?, "# 0 A\n[ ] Z\n[ ] É\n");
        bench.event(Event::Action);
        bench.looks("modifier")?;
        bench.tap(at(150.0, 100.0)); // renomme « Z »
        bench.tap(at(57.0, 504.0));
        bench.tap(enter);
        bench.tap(at(320.0, 160.0)); // supprime « É »
        bench.looks("supprime")?;
        bench.event(Event::Hide);
        assert_eq!(bench.file()?, "# 0 A\n[ ] Zz\n");
        bench.tap(at(300.0, 592.0)); // « Annuler »
        bench.tap(at(260.0, 652.0)); // supprime la liste
        assert!(bench.app.lists.is_empty() && bench.app.open.is_none());
        bench.looks("liste-supprimee")?;
        bench.tap(at(300.0, 592.0));
        bench.event(Event::Close);
        assert_eq!(bench.file()?, "# 0 A\n[ ] Zz\n[ ] É\n");
        fs::remove_dir_all(&bench.folder)
    }

    #[test]
    fn a_full_list_gives_the_words_back() -> io::Result<()> {
        let text = "# 0 Tout\n".to_owned() + &"[ ] x\n".repeat(store::MOST_ITEMS);
        let mut bench = Bench::new("pleine", &text)?;
        bench.app.open = Some(0);
        bench.app.write(Purpose::Add);
        bench.app.draw(&mut bench.canvas, true);
        bench.tap(at(20.0, 504.0)); // « a »
        bench.tap(at(320.0, 660.0)); // « Entrée »
        bench.looks("pleine")?;
        assert!(bench.app.writer.is_some() && bench.app.save_at.is_none());
        // Le mot est resté : Entrée le propose encore.
        let kept = (bench.app.writer.as_ref()).is_some_and(|writer| writer.text() == "A");
        assert!(kept);
        fs::remove_dir_all(&bench.folder)
    }

    #[test]
    fn a_full_disk_is_said_and_retried() -> io::Result<()> {
        let mut bench = Bench::new("plein", LISTS)?;
        fs::remove_dir_all(&bench.folder)?;
        bench.tap(at(90.0, 90.0));
        bench.tap(at(150.0, 100.0));
        bench.event(Event::Hide);
        assert!(bench.app.error.is_some());
        bench.looks("erreur")?;
        fs::create_dir_all(&bench.folder)?;
        bench.tap(at(290.0, 592.0)); // « Réessayer »
        assert!(bench.app.error.is_none() && bench.file()?.contains("[x] Tomates"));
        fs::remove_dir_all(&bench.folder)
    }

    #[test]
    fn stays_readable_by_day_and_in_large() -> io::Result<()> {
        let text = LISTS.to_owned() + &"[ ] Livre\n".repeat(30);
        let mut bench = Bench::new("grand", &text)?;
        for (day, size, name) in [
            (true, Size::Normal, "jour"),
            (false, Size::Largest, "grand"),
        ] {
            bench.canvas.set_look(Look { day, size });
            bench.app.draw(&mut bench.canvas, true);
            bench.looks(&format!("cartes-{name}"))?;
            bench.tap(at(260.0, 90.0));
            bench.looks(&format!("vacances-{name}"))?;
            bench.event(Event::Back);
        }
        bench.app.open = Some(3);
        bench.app.draw(&mut bench.canvas, true);
        bench.looks("longue")?;
        fs::remove_dir_all(&bench.folder)
    }
}
