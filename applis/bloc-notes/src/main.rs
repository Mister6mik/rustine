//! Bloc-notes : une liste de notes, et une page pour écrire.

mod editor;
mod list;
mod store;

use std::{fs, io, path::PathBuf, process::ExitCode, time::Instant};

use appli::{
    canvas::Canvas,
    program::{Action, Event, Header, Needs, Program, Sign, System},
    theme,
    widgets::Touch,
};
use editor::Editor;
use list::{Choice, List};
use store::Store;

fn main() -> ExitCode {
    // L'interface lance l'appli dans le dossier de ses fichiers.
    appli::run(App::new(PathBuf::from(".")))
}

/// Fichier qui dit quelle note est ouverte, pour la rouvrir après un arrêt.
const OPEN: &str = "ouverte";

struct App {
    store: Store,
    /// Dossier des notes.
    folder: PathBuf,
    list: List,
    /// Note ouverte, ou la liste.
    editor: Option<Editor>,
    /// L'écran a changé : tout est à redessiner.
    redraw: bool,
}

impl App {
    fn new(folder: PathBuf) -> Self {
        let store = Store::new(folder.clone());
        let list = List::new(store.notes());
        let open = fs::read_to_string(folder.join(OPEN)).ok();
        let editor = open.and_then(|name| {
            let text = store.read(&name).ok()?;
            Some(Editor::new(name, text))
        });
        Self {
            store,
            folder,
            list,
            editor,
            redraw: true,
        }
    }

    /// Retient quelle note est ouverte. Une note vide n'a pas encore de fichier.
    fn remember(&self) {
        let file = self.folder.join(OPEN);
        let kept = match &self.editor {
            Some(editor) => fs::write(file, editor.name()),
            None => match fs::remove_file(file) {
                Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
                _ => Ok(()),
            },
        };
        if let Err(e) = kept {
            eprintln!("{OPEN} : {e}");
        }
    }

    fn close_editor(&mut self) {
        if let Some(editor) = &mut self.editor {
            editor.save(&self.store);
            // Tant que la note n'est pas enregistrée, la quitter la perdrait.
            if editor.is_unsaved() {
                return;
            }
        }
        self.editor = None;
        self.remember();
        self.list = List::new(self.store.notes());
        self.redraw = true;
    }
}

impl Program for App {
    fn header(&self) -> Header {
        let Some(editor) = &self.editor else {
            return Header::new("Bloc-notes");
        };
        Header {
            title: "Note".to_owned(),
            action: (!editor.is_asking()).then(|| Action {
                sign: Sign::Trash,
                label: "Effacer".to_owned(),
            }),
            back: true,
        }
    }

    fn touch(&mut self, touch: Touch, _system: &mut System) {
        if let Some(editor) = &mut self.editor {
            if editor.touch(touch) {
                let erased = self.store.erase(editor.name());
                if let Err(e) = erased {
                    editor.report(&e);
                    return;
                }
                editor.forget();
                self.close_editor();
            }
            return;
        }
        let opened = match self.list.touch(touch) {
            Some(Choice::New) => Editor::new(self.store.new_name(), String::new()),
            Some(Choice::Open(name)) => match self.store.read(&name) {
                Ok(text) => Editor::new(name, text),
                Err(e) => {
                    eprintln!("{name} : {e}");
                    return;
                }
            },
            None => return,
        };
        self.editor = Some(opened);
        self.remember();
        self.redraw = true;
    }

    fn needs(&self) -> Needs {
        let writing = (self.editor.as_ref()).is_some_and(|editor| !editor.is_asking());
        Needs {
            keyboard: writing,
            ..Needs::default()
        }
    }

    fn event(&mut self, event: Event, system: &mut System) {
        if matches!(event, Event::Show) && !self.store.notes().is_empty() {
            system.kept("Tes notes sont gardées.");
        }
        match (event, &mut self.editor) {
            (Event::Hide, Some(editor)) => {
                editor.save(&self.store);
                editor.release();
            }
            (Event::Hide, None) => self.list.release(),
            (Event::Back, Some(editor)) if editor.is_asking() => editor.cancel(),
            (Event::Back, Some(_)) => self.close_editor(),
            (Event::Action, Some(editor)) => editor.ask(),
            // Les dates relatives ont pu changer.
            (Event::Show, None) => self.list = List::new(self.store.notes()),
            _ => {}
        }
    }

    fn deadline(&self) -> Option<Instant> {
        self.editor.as_ref().and_then(Editor::deadline)
    }

    fn tick(&mut self, _system: &mut System) {
        if let Some(editor) = &mut self.editor {
            editor.tick(&self.store);
        }
    }

    fn draw(&mut self, canvas: &mut Canvas, full: bool) {
        let redraw = std::mem::take(&mut self.redraw);
        if redraw && !full {
            canvas.clear(theme::BACKGROUND);
        }
        match &mut self.editor {
            Some(editor) => editor.draw(canvas, full || redraw),
            None => self.list.draw(canvas, full || redraw),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::{env, fs, process};

    use appli::{
        canvas::{Point, at},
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

    fn capture(canvas: &Canvas, name: &str) {
        if let Some(folder) = env::var_os("RUSTINE_CAPTURES") {
            let path = PathBuf::from(folder).join(format!("notes-{name}.ppm"));
            assert!(canvas.save(&path).is_ok());
        }
    }

    #[test]
    fn writes_reopens_and_erases_a_note() -> std::io::Result<()> {
        let folder = env::temp_dir().join(format!("rustine-notes-{}", process::id()));
        fs::create_dir_all(&folder)?;
        let mut canvas = Canvas::new(720, 1384).map_err(std::io::Error::other)?;
        let system = &mut System::default();
        let mut app = App::new(folder.clone());
        app.draw(&mut canvas, true);
        capture(&canvas, "vide");

        // « Nouvelle note », puis « é », « a », Entrée et « z ».
        tap(&mut app, &mut canvas, at(180.0, 652.0));
        assert!(app.header().back);
        for x in [20.0, 57.0] {
            let row = if x < 30.0 { 452.0 } else { 504.0 };
            tap(&mut app, &mut canvas, at(x, row));
        }
        tap(&mut app, &mut canvas, at(320.0, 660.0));
        tap(&mut app, &mut canvas, at(57.0, 504.0));
        app.event(Event::Hide, system);
        // Arrêtée là, l'appli se rouvre sur la même note.
        assert!(App::new(folder.clone()).editor.is_some());
        let files: Vec<_> = app.store.notes();
        assert_eq!(files.len(), 1);
        let name = files.first().map_or("", |note| &note.name);
        assert_eq!(app.store.read(name)?, "éz\nz");

        let text = "Idées pour Rustine\nUn thème Jour pour la terrasse, avec des couleurs très claires.\nTetris après Snake";
        app.store.write(name, text)?;
        app.editor = Some(Editor::new(name.to_owned(), text.to_owned()));
        app.draw(&mut canvas, true);
        capture(&canvas, "ecriture");
        app.event(Event::Action, system);
        app.draw(&mut canvas, false);
        assert_eq!(app.header().action, None);
        capture(&canvas, "effacement");
        app.event(Event::Back, system);
        app.event(Event::Back, system);
        assert!(app.editor.is_none());
        app.store.write("note-9", "Courses")?;
        app.event(Event::Show, system);
        app.draw(&mut canvas, true);
        capture(&canvas, "liste");

        // Ouvre la première note, et l'efface.
        tap(&mut app, &mut canvas, at(100.0, 40.0));
        app.event(Event::Action, system);
        app.draw(&mut canvas, false);
        tap(&mut app, &mut canvas, at(270.0, 652.0));
        assert!(app.editor.is_none());
        assert_eq!(app.store.notes().len(), 1);
        fs::remove_dir_all(folder)
    }
}
