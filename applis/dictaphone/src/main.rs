//! Dictaphone : un appui, et ça enregistre, même écran éteint.

mod deck;
mod list;
mod naming;
mod playback;
mod recorder;
mod shelf;
mod tape;

use std::{
    io,
    path::Path,
    process::ExitCode,
    time::{Duration, Instant},
};

use appli::{
    audio::{Input, Output},
    canvas::Canvas,
    clock::{self, Clock},
    program::{Access, Action, Activity, Event, Header, Media, Needs, Program, Sign, System},
    widgets::Touch,
};
use deck::Deck;
use list::{List, Notice};
use naming::Naming;
use playback::Playback;
use recorder::{End, Live, Recorder};
use shelf::{Clip, Shelf};

/// Entre deux images de la voix.
const FRAME: Duration = Duration::from_millis(40);
/// Entre deux regards sur ce qui joue.
const GLANCE: Duration = Duration::from_millis(250);
/// Le même, quand personne ne regarde.
const DOZE: Duration = Duration::from_secs(2);

const REASON: &str = "Pour enregistrer quand tu appuies sur le micro.";
const LOST: &str = "Cet enregistrement n'a pas pu être gardé.";

fn main() -> ExitCode {
    let recorder = Input::take().map(Recorder::start);
    let playback = Output::take().map(Playback::start);
    // L'interface lance l'appli dans le dossier de ses fichiers.
    appli::run(App::new(Path::new("voix"), recorder, playback))
}

/// Une phrase en bas de la liste.
enum Word {
    Said(String),
    /// Un enregistrement supprimé, qui peut encore revenir.
    Removed(Clip),
}

struct App {
    shelf: Shelf,
    /// `None` sans l'accord de l'utilisateur.
    recorder: Option<Recorder>,
    playback: Option<Playback>,
    /// `None` si ce Rustine ne sait pas confier son micro.
    access: Option<Access>,
    /// Le début de l'enregistrement en cours.
    take: Option<i64>,
    /// Celui qui s'écoute.
    playing: Option<i64>,
    list: List,
    deck: Deck,
    naming: Option<Naming>,
    word: Option<Word>,
    visible: bool,
    redraw: bool,
    /// Seule la voix avance : le reste de l'écran est déjà juste.
    moving: bool,
}

impl App {
    fn new(folder: &Path, recorder: Option<Recorder>, playback: Option<Playback>) -> Self {
        Self {
            shelf: Shelf::open(folder),
            recorder,
            playback,
            access: None,
            take: None,
            playing: None,
            list: List::default(),
            deck: Deck::default(),
            naming: None,
            word: None,
            visible: false,
            redraw: true,
            moving: false,
        }
    }

    fn say(&mut self, words: &str) {
        self.forget_word();
        self.word = Some(Word::Said(words.to_owned()));
        self.redraw = true;
    }

    /// Oublie la phrase du bas. Ce qui pouvait revenir est effacé.
    fn forget_word(&mut self) {
        if let Some(Word::Removed(clip)) = self.word.take()
            && let Err(e) = self.shelf.erase(&clip)
        {
            eprintln!("effacer : {e}");
        }
        self.redraw = true;
    }

    fn live(&self) -> Option<Live> {
        self.take?;
        self.recorder.as_ref()?.live()
    }

    fn record(&mut self, system: &mut System) {
        self.forget_word();
        let recorder = match (self.access, &self.recorder) {
            (Some(Access::Allowed), Some(recorder)) => recorder,
            (Some(Access::Unknown), _) => {
                system.ask_microphone(REASON);
                return;
            }
            (Some(Access::Refused), _) => {
                self.say(
                    "Le micro est refusé. Les Réglages l'autorisent, à la ligne Accès au micro.",
                );
                return;
            }
            _ => {
                self.say("Il faut Rustine 25. Elle est dans les Réglages, à la ligne Version.");
                return;
            }
        };
        let start = self.shelf.free(clock::seconds());
        match recorder.record(&self.shelf.path(start)) {
            Ok(()) => {
                self.stop_playing(system);
                self.take = Some(start);
                self.deck = Deck::default();
                system.listen(true);
                system.vibrate(20);
            }
            Err(e) if e.kind() == io::ErrorKind::StorageFull => {
                self.say("Il n'y a plus assez de place pour enregistrer.");
            }
            Err(e) => {
                eprintln!("enregistrer : {e}");
                self.say("L'enregistrement n'a pas pu commencer.");
            }
        }
        self.redraw = true;
    }

    /// Termine l'enregistrement en cours, et le garde ou non.
    fn finish(&mut self, keep: bool, system: &mut System) {
        let (Some(start), Some(recorder)) = (self.take.take(), &self.recorder) else {
            return;
        };
        system.listen(false);
        self.redraw = true;
        let done = if keep {
            recorder.finish().and_then(|()| self.shelf.add(start))
        } else {
            recorder.discard()
        };
        if let Err(e) = done {
            eprintln!("terminer : {e}");
            if keep {
                self.say(LOST);
            }
        }
    }

    fn pause(&mut self, paused: bool, system: &mut System) {
        if let Some(recorder) = &self.recorder {
            recorder.pause(paused);
            // En pause, le micro s'éteint pour de vrai.
            system.listen(!paused);
            self.deck.deaf = false;
            self.redraw = true;
        }
    }

    fn follow_deck(&mut self, choice: deck::Choice, system: &mut System) {
        match choice {
            deck::Choice::Ask => self.deck.asking = true,
            deck::Choice::Discard(false) => self.deck.asking = false,
            deck::Choice::Discard(true) => self.finish(false, system),
            deck::Choice::Keep => {
                system.vibrate(20);
                self.finish(true, system);
            }
            deck::Choice::Pause => {
                let paused = self.live().is_some_and(|live| live.paused);
                self.pause(!paused, system);
            }
            deck::Choice::Rewire => {
                system.rewire();
                if let Some(recorder) = &self.recorder {
                    recorder.rewired();
                }
                self.pause(false, system);
            }
        }
        self.redraw = true;
    }

    fn follow_list(&mut self, choice: list::Choice, system: &mut System) {
        match choice {
            list::Choice::Record => self.record(system),
            list::Choice::Play(start) if self.playing == Some(start) => self.stop_playing(system),
            list::Choice::Play(start) => {
                self.forget_word();
                let Some(playback) = &self.playback else {
                    return;
                };
                playback.play(&self.shelf.path(start), 0);
                if self.playing.replace(start).is_none() {
                    system.set_media(Media::Playing);
                }
            }
            list::Choice::Rename(start) => {
                self.forget_word();
                let clip = self.shelf.clips.iter().find(|clip| clip.start == start);
                let Some(clip) = clip.cloned() else {
                    return;
                };
                let date = Clip { name: None, ..clip };
                self.naming = Some(Naming::new(start, clip.name.as_deref(), date.title()));
            }
            list::Choice::Notice => match self.word.take() {
                Some(Word::Removed(clip)) => self.shelf.put_back(clip),
                word => self.word = word,
            },
        }
        self.redraw = true;
    }

    fn stop_playing(&mut self, system: &mut System) {
        if self.playing.take().is_some() {
            if let Some(playback) = &self.playback {
                playback.stop();
            }
            system.set_media(Media::Off);
            self.redraw = true;
        }
    }

    fn remove(&mut self, start: i64, system: &mut System) {
        if self.playing == Some(start) {
            self.stop_playing(system);
        }
        self.forget_word();
        self.word = self.shelf.take(start).map(Word::Removed);
    }

    /// L'enregistrement s'est arrêté tout seul : ce qui est écrit est gardé.
    fn look(&mut self, system: &mut System) {
        if let Some(end) = self.live().and_then(|live| live.end) {
            self.finish(true, system);
            self.say(match end {
                End::Full => "Gardé. Il n'y a plus de place pour la suite.",
                End::Long => "Gardé. Un enregistrement dure trois heures au plus.",
                End::Broken => "Arrêté : la suite n'a pas pu s'écrire.",
            });
        }
        if let Some(playback) = &self.playback
            && self.playing.is_some()
            && playback.place().is_none()
        {
            self.stop_playing(system);
        }
    }
}

impl Program for App {
    fn header(&self) -> Header {
        let mut header = Header::new("Dictaphone");
        if self.naming.is_some() {
            "Renommer".clone_into(&mut header.title);
            header.back = true;
            header.action = Some(Action {
                sign: Sign::Trash,
                label: "Supprimer".to_owned(),
            });
        }
        header
    }

    fn activity(&self) -> Option<Activity> {
        if let (Some(start), Some(live)) = (self.take, self.live()) {
            let state = if live.paused {
                "En pause, commencé"
            } else {
                "J'enregistre depuis"
            };
            let joint = if live.paused { " à " } else { " " };
            return Some(Activity {
                name: "Dictaphone".to_owned(),
                detail: format!("{state}{joint}{}", Clock::at(start).time()),
                loss: "L'enregistrement s'arrêtera là, et sera gardé.".to_owned(),
            });
        }
        let playing = self.playing?;
        let clip = self.shelf.clips.iter().find(|clip| clip.start == playing)?;
        Some(Activity {
            name: clip.title(),
            detail: "Dictaphone".to_owned(),
            loss: String::new(),
        })
    }

    fn touch(&mut self, touch: Touch, system: &mut System) {
        if let Some(naming) = &mut self.naming {
            self.redraw = true;
            let start = naming.start;
            if let Some(name) = naming.touch(touch) {
                self.naming = None;
                if let Err(e) = self.shelf.rename(start, &name) {
                    eprintln!("noms : {e}");
                    self.say("Ce nom n'a pas pu être gardé.");
                }
            }
        } else if self.take.is_some() {
            let before = self.deck.pressed();
            let choice = self.deck.touch(touch);
            self.redraw |= before != self.deck.pressed();
            if let Some(choice) = choice {
                self.follow_deck(choice, system);
            }
        } else {
            let before = self.list.state();
            let choice = self.list.touch(touch);
            self.redraw |= before != self.list.state();
            if let Some(choice) = choice {
                self.follow_list(choice, system);
            }
        }
    }

    fn event(&mut self, event: Event, system: &mut System) {
        self.access = system.microphone();
        match event {
            Event::Show => {
                self.visible = true;
                self.redraw = true;
                system.kept("Tes enregistrements sont gardés.");
            }
            Event::Hide => {
                self.visible = false;
                self.list.release();
                self.deck.release();
                if let Some(naming) = &mut self.naming {
                    naming.release();
                }
                self.forget_word();
            }
            Event::Close => {
                self.finish(true, system);
                self.forget_word();
            }
            Event::Back => self.naming = None,
            Event::Action => {
                if let Some(naming) = self.naming.take() {
                    self.remove(naming.start, system);
                }
            }
            Event::MicrophoneRefused => {
                self.say("Sans le micro, rien ne s'enregistre. Les Réglages l'autorisent, à la ligne Accès au micro.");
            }
            Event::Deaf if self.take.is_some() => {
                self.pause(true, system);
                self.deck.deaf = true;
            }
            Event::Play(false) => self.stop_playing(system),
            _ => {}
        }
        self.redraw = true;
    }

    fn needs(&self) -> Needs {
        Needs {
            keyboard: self.naming.is_some(),
            ..Needs::default()
        }
    }

    fn deadline(&self) -> Option<Instant> {
        let recording = self.live().is_some_and(|live| !live.paused);
        let pace = match (self.visible, recording, self.playing) {
            (true, true, _) => Some(FRAME),
            (true, false, Some(_)) => Some(GLANCE),
            (false, true, _) | (false, _, Some(_)) => Some(DOZE),
            _ => None,
        };
        let keys = self.naming.as_ref().and_then(Naming::deadline);
        let next = pace.map(|pace| Instant::now() + pace);
        [next, keys].into_iter().flatten().min()
    }

    fn tick(&mut self, system: &mut System) {
        self.access = system.microphone();
        if let Some(naming) = &mut self.naming
            && naming.deadline().is_some_and(|at| at <= Instant::now())
        {
            naming.tick();
            self.redraw = true;
        }
        self.look(system);
        self.moving = self.live().is_some_and(|live| !live.paused);
        self.redraw |= self.playing.is_some();
    }

    fn draw(&mut self, canvas: &mut Canvas, full: bool) {
        let full = std::mem::take(&mut self.redraw) || full;
        if !std::mem::take(&mut self.moving) && !full {
            return;
        }
        if let Some(naming) = &mut self.naming {
            naming.draw(canvas);
        } else if let Some(live) = self.live() {
            self.deck.draw(canvas, &live, full);
        } else {
            let removed;
            let notice: Notice<'_> = match &self.word {
                None => None,
                Some(Word::Said(words)) => Some((words, None)),
                Some(Word::Removed(clip)) => {
                    removed = format!("Supprimé : {}", clip.title());
                    Some((&removed, Some("Annuler")))
                }
            };
            let place = self.playback.as_ref().and_then(Playback::place);
            let playing = self.playing.zip(place);
            self.list.draw(canvas, &self.shelf.clips, playing, notice);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::{
        env,
        fs::{self, File},
        io::Write,
        os::fd::OwnedFd,
        path::PathBuf,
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
        voice: File,
    }

    const BIG: (f32, f32) = (180.0, 600.0);
    const LEFT: (f32, f32) = (84.0, 600.0);
    const RIGHT: (f32, f32) = (276.0, 600.0);
    /// 2 janvier 2026, 16:10.
    const NOW: i64 = 1_767_366_600;

    impl Bench {
        fn new(name: &str) -> io::Result<Self> {
            let folder = env::temp_dir().join(format!("rustine-dicta-{name}-{}", process::id()));
            let _ = fs::remove_dir_all(&folder);
            Self::open(folder)
        }

        fn open(folder: PathBuf) -> io::Result<Self> {
            let (heard, voice) = io::pipe()?;
            let (mut speaker, sound) = io::pipe()?;
            // Un haut-parleur très pressé.
            thread::spawn(move || io::copy(&mut speaker, &mut io::sink()));
            let input = Input::new(File::from(OwnedFd::from(heard)));
            let output = Output::new(File::from(OwnedFd::from(sound)));
            let app = App::new(
                &folder,
                Some(Recorder::start(input)),
                Some(Playback::start(output)),
            );
            let mut bench = Self {
                folder,
                app,
                canvas: Canvas::new(720, 1384).map_err(io::Error::other)?,
                voice: File::from(OwnedFd::from(voice)),
            };
            bench.app.access = Some(Access::Allowed);
            bench.app.visible = true;
            bench.app.draw(&mut bench.canvas, true);
            Ok(bench)
        }

        /// Dit ce nombre de traits, et attend qu'ils soient écrits.
        fn speak(&mut self, strokes: u16, force: f32) -> io::Result<()> {
            let before = self.app.live().map_or(0, |live| live.samples);
            for stroke in 0..strokes {
                let high = force * (0.3 + 0.7 * (f32::from(stroke) * 0.9).sin().abs());
                let wave = (0_u16..4096).map(|n| (f32::from(n) * 0.06).sin() * high);
                #[allow(clippy::cast_possible_truncation)]
                let bytes: Vec<u8> = wave.flat_map(|s| (s as i16).to_le_bytes()).collect();
                self.voice.write_all(&bytes)?;
            }
            let wanted = before + u64::from(strokes) * 2048;
            self.until(|app| app.live().is_some_and(|live| live.samples >= wanted));
            Ok(())
        }

        fn until(&mut self, ready: impl Fn(&App) -> bool) {
            let start = Instant::now();
            while !ready(&self.app) && start.elapsed() < Duration::from_secs(10) {
                thread::sleep(Duration::from_millis(1));
                self.app.tick(&mut System::default());
                self.app.access = Some(Access::Allowed);
            }
            assert!(ready(&self.app));
            self.app.draw(&mut self.canvas, false);
        }

        fn tap(&mut self, (x, y): (f32, f32)) {
            for phase in [Phase::Down, Phase::Up] {
                let at = at(x, y);
                let touch = Touch {
                    finger: 0,
                    phase,
                    at,
                };
                self.app.touch(touch, &mut System::default());
                self.app.draw(&mut self.canvas, false);
            }
        }

        fn event(&mut self, event: Event) {
            self.app.event(event, &mut System::default());
            self.app.access = Some(Access::Allowed);
            self.app.draw(&mut self.canvas, false);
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
                    let path = PathBuf::from(folder).join(format!("dictaphone-{name}{suffix}.ppm"));
                    assert!(self.canvas.save(&path).is_ok());
                }
            }
        }

        fn titles(&self) -> Vec<String> {
            self.app.shelf.clips.iter().map(Clip::title).collect()
        }
    }

    #[test]
    fn a_voice_is_recorded_kept_and_heard_again() -> io::Result<()> {
        let mut bench = Bench::new("garde")?;
        bench.looks("vide");
        bench.tap(BIG);
        assert!(bench.app.take.is_some());
        bench.speak(8, 9000.0)?;
        bench.looks("debut");
        bench.speak(40, 9000.0)?;
        let told = bench.app.activity().unwrap_or_default();
        assert!(told.detail.starts_with("J'enregistre depuis"), "{told:?}");
        bench.looks("voix");
        bench.tap(RIGHT);
        let paused = bench.app.live().map(|live| (live.paused, live.samples));
        assert_eq!(paused, Some((true, 48 * 2048)));
        assert!(bench.app.deadline().is_none());
        bench.looks("pause");
        bench.tap(RIGHT);
        bench.speak(4, 9000.0)?;
        bench.tap(BIG);
        let clip = bench.app.shelf.clips.first().cloned();
        assert_eq!(clip.map(|clip| clip.samples), Some(52 * 2048));
        assert!(bench.app.activity().is_none());

        bench.tap((315.0, 40.0));
        assert!(bench.app.playing.is_some());
        bench.until(|app| app.playing.is_none());
        fs::remove_dir_all(bench.folder)
    }

    #[test]
    fn throwing_away_asks_first() -> io::Result<()> {
        let mut bench = Bench::new("jette")?;
        bench.tap(BIG);
        bench.speak(4, 9000.0)?;
        bench.tap(LEFT);
        bench.looks("question");
        // Pendant la question, rien n'est perdu.
        bench.speak(4, 9000.0)?;
        bench.tap((90.0, 596.0));
        assert!(!bench.app.deck.asking && bench.app.take.is_some());
        bench.tap(LEFT);
        bench.tap((270.0, 596.0));
        assert!(bench.app.take.is_none());
        assert_eq!(bench.titles().len(), 0);
        assert_eq!(fs::read_dir(&bench.folder)?.count(), 0);
        // Fermer pendant l'écoute garde ce qui est dit.
        bench.tap(BIG);
        bench.speak(4, 9000.0)?;
        bench.event(Event::Close);
        assert_eq!(bench.titles().len(), 1);
        fs::remove_dir_all(bench.folder)
    }

    #[test]
    fn a_silent_microphone_can_be_wired_otherwise() -> io::Result<()> {
        let mut bench = Bench::new("sourd")?;
        bench.tap(BIG);
        bench.speak(50, 20.0)?;
        bench.looks("sourd");
        bench.tap((180.0, 470.0));
        let heard = bench.app.live().map(|live| live.heard);
        assert!(heard < Some(2048), "{heard:?}");
        bench.event(Event::Deaf);
        assert!(bench.app.deck.deaf);
        bench.looks("arrete");
        bench.tap((180.0, 450.0));
        assert!(!bench.app.deck.deaf);
        assert!(bench.app.live().is_some_and(|live| !live.paused));
        fs::remove_dir_all(bench.folder)
    }

    #[test]
    fn names_change_and_a_removal_can_be_undone() -> io::Result<()> {
        let mut bench = Bench::new("noms")?;
        for (index, seconds) in [185_u32, 32, 84].into_iter().enumerate() {
            let start = NOW - 3 * 86_400 + i64::try_from(index).unwrap_or(0) * 90_000;
            let mut writer = tape::Writer::create(&bench.app.shelf.path(start))?;
            writer.write(&vec![900; 24_000 * usize::try_from(seconds).unwrap_or(0)])?;
            writer.finish()?;
            bench.app.shelf.add(start)?;
        }
        let ends = |samples: u64| shelf::length(samples * 24_000);
        assert_eq!(
            [32, 185, 5040].map(ends),
            ["32 s", "3 min 05", "1 h 24"].map(str::to_owned)
        );
        let dated = "Voix du 30 décembre";
        assert_eq!(bench.titles().last().map(String::as_str), Some(dated));
        // Le nom ouvre le clavier.
        bench.tap((100.0, 40.0));
        assert!(bench.app.needs().keyboard);
        bench.looks("renommer");
        let first = bench.app.shelf.clips.first().map_or(0, |clip| clip.start);
        bench.event(Event::Back);
        bench.app.shelf.rename(first, "Idée de jeu")?;
        bench.app.redraw = true;
        bench.looks("liste");
        bench.tap((315.0, 110.0));
        bench.app.stop_playing(&mut System::default());

        bench.tap((100.0, 40.0));
        bench.event(Event::Action);
        assert_eq!(bench.titles().len(), 2);
        bench.looks("supprime");
        bench.tap((300.0, 510.0));
        assert_eq!(bench.titles().len(), 3);
        bench.tap((100.0, 40.0));
        bench.event(Event::Action);
        bench.event(Event::Hide);
        let again = Bench::open(bench.folder.clone())?;
        assert_eq!(again.titles().len(), 2);
        fs::remove_dir_all(again.folder)
    }

    #[test]
    fn it_says_what_it_needs() -> io::Result<()> {
        let mut bench = Bench::new("accord")?;
        let mut words = |access| {
            bench.app.access = access;
            bench.tap(BIG);
            match &bench.app.word {
                Some(Word::Said(words)) => words.clone(),
                _ => String::new(),
            }
        };
        assert!(words(None).contains("Rustine 25"));
        assert!(words(Some(Access::Refused)).contains("Accès au micro"));
        assert_eq!(words(Some(Access::Unknown)), "");
        assert!(bench.app.take.is_none());
        bench.app.access = Some(Access::Refused);
        bench.tap(BIG);
        bench.looks("refus");
        fs::remove_dir_all(bench.folder)
    }
}
