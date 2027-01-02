//! Rythme : quatre sons, huit cases, et la pastille qui bat la mesure.

mod beat;
mod engine;
mod grid;
mod pads;
mod sound;

use std::{
    path::{Path, PathBuf},
    process::ExitCode,
    time::{Duration, Instant},
};

use appli::{
    audio::Output,
    canvas::Canvas,
    program::{Action, Event, Header, Media, Needs, Program, Sign, System},
    widgets::Touch,
};
use beat::{Book, Pattern};
use engine::Engine;
use grid::Grid;
use pads::Pads;

/// Après un changement, le temps d'en faire un autre avant d'enregistrer.
const PAUSE: Duration = Duration::from_secs(1);
/// Entre deux regards sur la mesure, quand la suite n'est pas encore connue.
const LOOK: Duration = Duration::from_millis(20);
/// Hauteur de la mesure, au-dessus de la grille.
const BEAT: f32 = 20.0;

fn main() -> ExitCode {
    let engine = Output::take().map(Engine::start);
    // L'interface lance l'appli dans le dossier de ses fichiers.
    appli::run(App::new(Path::new("."), engine))
}

struct App {
    file: PathBuf,
    book: Book,
    /// Le motif d'avant « Vider ».
    cleared: Option<Pattern>,
    engine: Option<Engine>,
    playing: bool,
    /// Le téléphone sait que l'appli fait du bruit.
    loud: bool,
    grid: Grid,
    /// Les touches, à la place de la grille.
    pads: Option<Pads>,
    /// Case affichée sous la pastille.
    shown: Option<usize>,
    save_at: Option<Instant>,
    redraw: bool,
}

impl App {
    fn new(folder: &Path, engine: Option<Engine>) -> Self {
        let file = folder.join("motifs");
        let book = Book::read(&file);
        if let Some(engine) = &engine {
            engine.set_pattern(book.current());
        }
        Self {
            file,
            book,
            cleared: None,
            engine,
            playing: false,
            loud: false,
            grid: Grid::default(),
            pads: None,
            shown: None,
            save_at: None,
            redraw: true,
        }
    }

    /// Le motif ouvert a changé.
    fn changed(&mut self) {
        if let Some(engine) = &self.engine {
            engine.set_pattern(self.book.current());
        }
        self.save_at = Some(Instant::now() + PAUSE);
        self.redraw = true;
    }

    fn save(&mut self) {
        if self.save_at.take().is_some() {
            self.book.write(&self.file);
        }
    }

    /// Prévient le téléphone avant le premier son : une appli qui jouait se met en pause.
    fn speak(&mut self, system: &mut System) {
        if self.engine.is_some() && !self.loud {
            self.loud = true;
            system.set_media(Media::Playing);
        }
    }

    fn set_playing(&mut self, playing: bool, system: &mut System) {
        let Some(engine) = &self.engine else { return };
        engine.set_playing(playing);
        self.playing = playing;
        self.redraw = true;
        if playing {
            self.speak(system);
        }
    }

    fn hit(&mut self, voice: usize, system: &mut System) {
        if let Some(engine) = &self.engine {
            engine.hit(voice);
        }
        self.speak(system);
    }

    /// Se tait : l'appli est cachée, ou une autre joue.
    fn hush(&mut self, system: &mut System) {
        if let Some(engine) = &self.engine {
            engine.sleep();
        }
        if std::mem::take(&mut self.loud) {
            system.set_media(Media::Off);
        }
        self.playing = false;
        self.redraw = true;
    }

    fn touch_grid(&mut self, touch: Touch, system: &mut System) {
        let before = self.grid.pressed();
        let choice = self.grid.touch(touch, &self.book.current());
        self.redraw |= before != self.grid.pressed();
        match choice {
            Some(grid::Choice::Set { voice, step, on }) => {
                self.cleared = None;
                self.book.change(|pattern| pattern.set(voice, step, on));
                // À l'arrêt, on entend ce qu'on pose.
                if on && !self.playing {
                    self.hit(voice, system);
                }
                self.changed();
            }
            Some(grid::Choice::Speed(speed)) if speed != self.book.current().speed => {
                self.book.change(|pattern| pattern.speed = speed);
                self.changed();
            }
            Some(grid::Choice::Pattern(index)) => {
                self.cleared = None;
                self.book.chosen = index;
                self.changed();
            }
            Some(grid::Choice::Clear) => {
                let old = self.book.current();
                if let Some(cleared) = self.cleared.take() {
                    self.book.change(|pattern| *pattern = cleared);
                } else if !old.is_empty() {
                    self.cleared = Some(old);
                    self.book.change(|pattern| pattern.steps = [0; beat::STEPS]);
                }
                self.changed();
            }
            Some(grid::Choice::Toggle) => self.set_playing(!self.playing, system),
            _ => {}
        }
    }

    fn touch_pads(&mut self, touch: Touch, system: &mut System) {
        let Some(pads) = &mut self.pads else { return };
        let before = pads.pressed();
        let choice = pads.touch(touch);
        self.redraw |= before != pads.pressed();
        match choice {
            Some(pads::Choice::Hit(voice)) => {
                let engine = self.engine.as_ref().filter(|_| self.playing);
                let step = engine.and_then(|engine| engine.nearest(Instant::now()));
                if let Some(step) = step.and_then(|step| pads.played.get_mut(step)) {
                    *step |= 1 << voice;
                }
                self.hit(voice, system);
            }
            Some(pads::Choice::Toggle) => self.set_playing(!self.playing, system),
            Some(pads::Choice::Keep) => {
                let played = std::mem::take(&mut pads.played);
                // Le bouton est éteint tant que rien n'est joué.
                if played.iter().all(|step| *step == 0) {
                    return;
                }
                self.cleared = None;
                self.book.change(|pattern| {
                    for (step, new) in pattern.steps.iter_mut().zip(played) {
                        *step |= new;
                    }
                });
                self.changed();
            }
            None => {}
        }
    }
}

impl Program for App {
    fn header(&self) -> Header {
        let (title, label) = match self.pads {
            Some(_) => ("Jouer", "Grille"),
            None => ("Rythme", "Jouer"),
        };
        Header {
            title: title.to_owned(),
            action: Some(Action {
                sign: Sign::Word,
                label: label.to_owned(),
            }),
            back: self.pads.is_some(),
        }
    }

    fn touch(&mut self, touch: Touch, system: &mut System) {
        if self.pads.is_some() {
            self.touch_pads(touch, system);
        } else {
            self.touch_grid(touch, system);
        }
    }

    fn event(&mut self, event: Event, system: &mut System) {
        match event {
            Event::Hide | Event::Close => {
                self.grid.release();
                if let Some(pads) = &mut self.pads {
                    pads.release();
                }
                self.hush(system);
                self.save();
            }
            Event::Play(false) => self.hush(system),
            Event::Action | Event::Back => {
                self.grid.release();
                self.pads = match self.pads {
                    Some(_) => None,
                    None => Some(Pads::default()),
                };
                self.redraw = true;
            }
            _ => {}
        }
    }

    fn needs(&self) -> Needs {
        Needs {
            // Une frappe près du bord n'est pas un geste.
            whole_screen: self.pads.is_some(),
            awake: self.playing,
            ..Needs::default()
        }
    }

    fn deadline(&self) -> Option<Instant> {
        let engine = self.engine.as_ref().filter(|_| self.playing);
        let now = Instant::now();
        let beat = engine.map(|engine| engine.next(now).unwrap_or(now + LOOK));
        beat.into_iter().chain(self.save_at).min()
    }

    fn tick(&mut self, _system: &mut System) {
        if self.save_at.is_some_and(|when| when <= Instant::now()) {
            self.save();
        }
    }

    fn draw(&mut self, canvas: &mut Canvas, full: bool) {
        let engine = self.engine.as_ref();
        let step = engine.and_then(|engine| engine.step(Instant::now()));
        let all = std::mem::take(&mut self.redraw) || full;
        if !all && step == self.shown {
            return;
        }
        self.shown = step;
        let playing = engine.map(|_| self.playing);
        let y = if let Some(pads) = &mut self.pads {
            if all {
                pads.draw(canvas, &self.book.current(), playing);
            }
            pads::BEAT
        } else {
            if all {
                let kept = self.cleared.is_some();
                self.grid.draw(canvas, &self.book, kept, playing);
            }
            BEAT
        };
        grid::draw_beat(canvas, y, step);
    }
}

#[cfg(test)]
mod tests {
    use std::{
        env,
        fs::{self, File},
        io::{self, Read},
        os::fd::OwnedFd,
        process, thread,
    };

    use appli::{
        canvas::at,
        theme::{Look, Size},
        widgets::Phase,
    };

    use super::*;

    struct Bench {
        folder: PathBuf,
        app: App,
        canvas: Canvas,
    }

    impl Bench {
        fn new(name: &str) -> io::Result<Self> {
            let folder = env::temp_dir().join(format!("rustine-rythme-{name}-{}", process::id()));
            fs::create_dir_all(&folder)?;
            // Un haut-parleur qui joue à la bonne vitesse, ou presque.
            let (mut reader, writer) = io::pipe()?;
            thread::spawn(move || {
                let mut block = [0; 4096];
                while reader.read_exact(&mut block).is_ok() {
                    thread::sleep(Duration::from_millis(21));
                }
            });
            let output = Output::new(File::from(OwnedFd::from(writer)));
            let mut bench = Self {
                app: App::new(&folder, Some(Engine::start(output))),
                folder,
                canvas: Canvas::new(720, 1384).map_err(io::Error::other)?,
            };
            bench.app.draw(&mut bench.canvas, true);
            Ok(bench)
        }

        fn touch(&mut self, finger: usize, phase: Phase, (x, y): (f32, f32)) {
            let touch = Touch {
                finger,
                phase,
                at: at(x, y),
            };
            self.app.touch(touch, &mut System::default());
            self.app.draw(&mut self.canvas, false);
        }

        fn tap(&mut self, place: (f32, f32)) {
            self.touch(0, Phase::Down, place);
            self.touch(0, Phase::Up, place);
        }

        fn event(&mut self, event: Event) {
            self.app.event(event, &mut System::default());
            self.app.draw(&mut self.canvas, false);
        }

        fn until(&mut self, ready: impl Fn(&App) -> bool) {
            for _ in 0..1000 {
                self.app.draw(&mut self.canvas, false);
                if ready(&self.app) {
                    return;
                }
                thread::sleep(Duration::from_millis(5));
            }
            assert!(ready(&self.app), "trop long");
        }

        fn looks(&self, name: &str) -> io::Result<()> {
            match env::var_os("RUSTINE_CAPTURES") {
                Some(folder) => self
                    .canvas
                    .save(&PathBuf::from(folder).join(format!("rythme-{name}.ppm"))),
                None => Ok(()),
            }
        }
    }

    const LEFT: (f32, f32) = (90.0, 652.0);
    const RIGHT: (f32, f32) = (270.0, 652.0);

    #[test]
    fn a_grid_is_painted_cleared_and_kept() -> io::Result<()> {
        let mut bench = Bench::new("grille")?;
        let first = bench.app.book.current();
        // Le doigt glisse sur quatre cases de la caisse, dont une déjà posée.
        bench.touch(0, Phase::Down, (75.0, 90.0));
        for x in [120.0, 160.0, 200.0] {
            bench.touch(0, Phase::Move, (x, 90.0));
        }
        bench.touch(0, Phase::Up, (200.0, 90.0));
        assert!((0..5).all(|step| bench.app.book.current().has(0, step)));
        bench.tap(LEFT); // « Vider »
        assert!(bench.app.book.current().is_empty());
        bench.looks("vide")?;
        // « Garder » sans avoir rien joué ne fait pas oublier ce qui a été vidé.
        bench.event(Event::Action);
        bench.tap(RIGHT);
        bench.event(Event::Back);
        bench.tap(LEFT); // « Rétablir »
        assert!(!bench.app.book.current().is_empty());
        bench.tap((76.0, 592.0)); // motif 2
        assert_eq!(bench.app.book.current().speed, 96);
        bench.tap((340.0, 540.0)); // au bout de la vitesse
        assert_eq!(bench.app.book.current().speed, 180);
        bench.event(Event::Hide);
        let kept = Book::read(&bench.app.file);
        assert_eq!(kept, bench.app.book);
        assert!(kept.chosen == 1 && kept.patterns[0] != first);
        fs::remove_dir_all(&bench.folder)
    }

    #[test]
    fn it_beats_and_keeps_what_is_played() -> io::Result<()> {
        let mut bench = Bench::new("jouer")?;
        bench.tap(RIGHT); // « Lancer »
        bench.until(|app| app.shown == Some(4));
        assert!(bench.app.needs().awake && bench.app.loud);
        bench.looks("grille")?;
        bench.event(Event::Action);
        assert_eq!(bench.app.header().title, "Jouer");
        bench.until(|app| app.shown == Some(1));
        // Deux doigts en même temps.
        bench.touch(0, Phase::Down, (270.0, 300.0));
        bench.touch(1, Phase::Down, (270.0, 100.0));
        bench.looks("touches")?;
        bench.touch(0, Phase::Up, (270.0, 300.0));
        bench.touch(1, Phase::Up, (270.0, 100.0));
        bench.tap(RIGHT); // « Garder »
        let steps = bench.app.book.current().steps;
        let new = steps
            .iter()
            .skip(1)
            .take(2)
            .any(|step| step & 0b1010 == 0b1010);
        assert!(new, "{steps:?}");
        bench.event(Event::Play(false));
        assert!(!bench.app.playing && bench.app.deadline() > Some(Instant::now()));
        bench.looks("touches-arret")?;
        fs::remove_dir_all(&bench.folder)
    }

    #[test]
    fn stays_readable_by_day_and_in_large() -> io::Result<()> {
        let mut bench = Bench::new("aspect")?;
        for (day, size, name) in [
            (true, Size::Normal, "jour"),
            (false, Size::Largest, "grand"),
        ] {
            bench.canvas.set_look(Look { day, size });
            bench.app.draw(&mut bench.canvas, true);
            bench.looks(&format!("grille-{name}"))?;
            bench.event(Event::Action);
            bench.looks(&format!("touches-{name}"))?;
            bench.event(Event::Back);
        }
        bench.app.engine = None;
        bench.app.draw(&mut bench.canvas, true);
        bench.looks("ancien")?;
        fs::remove_dir_all(&bench.folder)
    }
}
