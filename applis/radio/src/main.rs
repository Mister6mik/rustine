//! Radio : des postes d'internet sur une réglette, qui jouent même écran éteint.

mod dial;
mod engine;
mod list;
mod search;
mod source;
mod stations;
mod tape;

use std::{
    path::PathBuf,
    process::ExitCode,
    time::{Duration, Instant},
};

use appli::{
    audio::Output,
    canvas::Canvas,
    program::{Access, Action, Activity, Event, Header, Media, Needs, Program, Sign, System},
    widgets::Touch,
};
use dial::{Dial, Obstacle, View};
use engine::{Engine, Signal, Status};
use list::List;
use search::Search;
use source::{INTERNET, Source};
use stations::{Station, Stations};

/// Temps entre deux regards sur une réponse attendue, ou sur ce que dit la radio.
const GLANCE: Duration = Duration::from_millis(150);
/// Le même, quand personne ne regarde.
const DOZE: Duration = Duration::from_secs(1);
/// L'aiguille saute d'un poste à l'autre.
const NOTCH: u16 = 15;

const REASON: &str = "Pour recevoir les radios.";

fn main() -> ExitCode {
    // L'interface lance l'appli dans le dossier de ses fichiers.
    let engine = Output::take().map(|output| Engine::start(output, INTERNET.listen));
    appli::run(App::new(PathBuf::from("postes.json"), INTERNET, engine))
}

enum Screen {
    Dial(Dial),
    List(List),
    Search(Box<Search>),
}

struct App {
    source: Source,
    /// Absent si ce Rustine ne sait pas faire jouer une appli.
    engine: Option<Engine>,
    stations: Stations,
    screen: Screen,
    access: Access,
    media: Media,
    status: Status,
    volume: u8,
    visible: bool,
    redraw: bool,
}

impl App {
    fn new(path: PathBuf, source: Source, engine: Option<Engine>) -> Self {
        Self {
            source,
            engine,
            stations: Stations::open(path),
            screen: Screen::Dial(Dial::default()),
            access: Access::Unknown,
            media: Media::Off,
            status: Status::default(),
            volume: 0,
            visible: false,
            redraw: true,
        }
    }

    fn show(&mut self, screen: Screen) {
        self.screen = screen;
        self.redraw = true;
    }

    fn show_dial(&mut self) {
        self.show(Screen::Dial(Dial::default()));
    }

    fn search(&mut self) {
        self.show(Screen::Search(Box::new(Search::new(self.source))));
    }

    fn obstacle(&self) -> Option<Obstacle> {
        match self.access {
            _ if self.engine.is_none() => Some(Obstacle::Old),
            Access::Unknown => Some(Obstacle::Unasked),
            Access::Refused => Some(Obstacle::Refused),
            Access::Allowed => self.stations.all().is_empty().then_some(Obstacle::Empty),
        }
    }

    /// On écoute, ou on attend le signal.
    fn is_on(&self) -> bool {
        matches!(self.status.signal, Signal::Seeking | Signal::Heard)
    }

    /// Écoute le poste choisi.
    fn play(&mut self, system: &mut System) {
        if self.obstacle().is_none()
            && let (Some(engine), Some(station)) = (&self.engine, self.stations.chosen())
        {
            engine.tune(&station.address);
            self.become_media(Media::Playing, system);
        }
    }

    fn stop(&mut self, media: Media, system: &mut System) {
        if let Some(engine) = &self.engine {
            engine.stop();
        }
        self.become_media(media, system);
    }

    fn become_media(&mut self, media: Media, system: &mut System) {
        if self.media != media {
            system.set_media(media);
        }
        self.media = media;
        self.listen_in();
    }

    /// Relève ce que dit la radio.
    fn listen_in(&mut self) {
        let status = self.engine.as_ref().map(Engine::status);
        self.status = status.unwrap_or_default();
    }

    fn follow_dial(&mut self, wish: dial::Wish, system: &mut System) {
        match wish {
            dial::Wish::Help if self.access == Access::Unknown => system.ask_network(REASON),
            dial::Wish::Help => self.search(),
            dial::Wish::Toggle if self.is_on() => self.stop(Media::Off, system),
            dial::Wish::Toggle => self.play(system),
            dial::Wish::Step(forward) => {
                system.vibrate(NOTCH);
                self.stations.step(forward);
                self.play(system);
            }
            dial::Wish::Slide(index, up) => {
                let moved = index != self.stations.index();
                if moved {
                    system.vibrate(NOTCH);
                    self.stations.choose(index);
                    // Le nom suit le doigt, le son attend qu'il se lève.
                    if let Some(engine) = &self.engine {
                        engine.stop();
                    }
                    self.listen_in();
                }
                if up && (self.status.signal == Signal::Silent) {
                    self.play(system);
                }
            }
            dial::Wish::Volume(volume, up) => {
                self.volume = volume;
                system.set_volume(volume, up);
            }
        }
    }

    fn follow_list(&mut self, wish: list::Wish, system: &mut System) {
        match wish {
            list::Wish::Listen(index) => {
                let same = index == self.stations.index() && self.media == Media::Playing;
                self.stations.choose(index);
                if !same {
                    self.play(system);
                }
                self.show_dial();
            }
            list::Wish::Remove(index) => {
                if self.stations.remove(index) && self.media != Media::Off {
                    self.stop(Media::Off, system);
                }
                self.redraw = true;
                if self.stations.all().is_empty() {
                    self.show_dial();
                }
            }
            list::Wish::Search => self.search(),
        }
    }

    fn add(&mut self, station: Station, system: &mut System) {
        self.stations.add(station);
        self.play(system);
        self.show_dial();
    }
}

impl Program for App {
    fn header(&self) -> Header {
        let action = |label: &str| {
            Some(Action {
                sign: Sign::Word,
                label: label.to_owned(),
            })
        };
        match &self.screen {
            Screen::Dial(_) => Header {
                action: action("Postes").filter(|_| self.obstacle().is_none()),
                ..Header::new("Radio")
            },
            Screen::List(list) => Header {
                title: if list.removing {
                    "Retirer un poste"
                } else {
                    "Postes"
                }
                .to_owned(),
                action: action("Retirer").filter(|_| !list.removing),
                back: true,
            },
            Screen::Search(_) => Header {
                back: true,
                ..Header::new("Chercher un poste")
            },
        }
    }

    fn needs(&self) -> Needs {
        Needs {
            keyboard: matches!(self.screen, Screen::Search(_)),
            ..Needs::default()
        }
    }

    fn activity(&self) -> Option<Activity> {
        let station = self.stations.chosen()?;
        let detail = match (self.media, self.status.signal) {
            (Media::Off, _) => return None,
            (Media::Paused, _) => "En pause",
            (Media::Playing, Signal::Seeking) => "Je cherche le signal",
            (Media::Playing, Signal::Unreadable) => "Ce poste n'envoie pas de MP3",
            (Media::Playing, _) if self.status.title.is_empty() => "Radio",
            (Media::Playing, _) => &self.status.title,
        };
        Some(Activity {
            name: station.name.clone(),
            detail: detail.to_owned(),
            loss: if self.media == Media::Playing {
                "La radio s'arrêtera.".to_owned()
            } else {
                String::new()
            },
        })
    }

    fn touch(&mut self, touch: Touch, system: &mut System) {
        match &mut self.screen {
            Screen::Dial(dial) => {
                if let Some(wish) = dial.touch(touch, self.stations.all().len()) {
                    self.follow_dial(wish, system);
                }
            }
            Screen::List(list) => {
                if let Some(wish) = list.touch(touch) {
                    self.follow_list(wish, system);
                }
            }
            Screen::Search(search) => {
                if let Some(station) = search.touch(touch) {
                    self.add(station, system);
                }
            }
        }
    }

    fn event(&mut self, event: Event, system: &mut System) {
        self.access = system.access();
        match (event, &mut self.screen) {
            (Event::Show, _) => {
                self.visible = true;
                if self.access == Access::Unknown && self.engine.is_some() {
                    system.ask_network(REASON);
                }
            }
            (Event::Hide, screen) => {
                self.visible = false;
                match screen {
                    Screen::Dial(dial) => dial.release(),
                    Screen::List(list) => list.release(),
                    Screen::Search(search) => search.release(),
                }
            }
            (Event::Refused, _) => self.redraw = true,
            (Event::Volume(volume), _) => self.volume = volume,
            (Event::Play(true), _) => self.play(system),
            (Event::Play(false), _) if self.media == Media::Playing => {
                self.stop(Media::Paused, system);
            }
            (Event::Back, Screen::List(list)) if list.removing => {
                list.removing = false;
                self.redraw = true;
            }
            (Event::Back, Screen::List(_)) => self.show_dial(),
            (Event::Back, Screen::Search(_)) if self.stations.all().is_empty() => self.show_dial(),
            (Event::Back, Screen::Search(_)) | (Event::Action, Screen::Dial(_)) => {
                self.show(Screen::List(List::default()));
            }
            (Event::Action, Screen::List(list)) => {
                list.removing = true;
                self.redraw = true;
            }
            _ => {}
        }
    }

    fn deadline(&self) -> Option<Instant> {
        let now = Instant::now();
        let typing = match &self.screen {
            Screen::Search(search) if search.is_waiting() => Some(now + GLANCE),
            Screen::Search(search) => search.deadline(),
            _ => None,
        };
        let pace = if self.visible { GLANCE } else { DOZE };
        let radio = (self.media == Media::Playing).then(|| now + pace);
        typing.into_iter().chain(radio).min()
    }

    fn tick(&mut self, system: &mut System) {
        self.access = system.access();
        self.listen_in();
        if let Screen::Search(search) = &mut self.screen {
            search.tick();
        }
    }

    fn draw(&mut self, canvas: &mut Canvas, full: bool) {
        let full = full | std::mem::take(&mut self.redraw);
        let obstacle = self.obstacle();
        match &mut self.screen {
            Screen::Dial(dial) => {
                let view = View {
                    stations: self.stations.all().to_vec(),
                    chosen: self.stations.index(),
                    signal: self.status.signal,
                    title: self.status.title.clone(),
                    volume: self.volume,
                    obstacle,
                };
                dial.draw(canvas, view, full);
            }
            Screen::List(list) => {
                let on = self.media == Media::Playing;
                list.draw(canvas, &self.stations, on, full);
            }
            Screen::Search(search) => search.draw(canvas, full),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::{
        env,
        fs::{self, File},
        io::{self, Read},
        num::NonZeroUsize,
        os::fd::OwnedFd,
        process, thread,
    };

    use appli::{
        canvas::{Point, at},
        theme::{Look, Size},
        widgets::Phase,
    };
    use reseau::{Live, Trouble};

    use super::*;

    /// Un la, en MP3, fait pour l'essai.
    const TONE: &[u8] = include_bytes!("../samples/la.mp3");

    fn station(name: &str, about: &str) -> Station {
        Station {
            name: name.to_owned(),
            address: format!("https://{name}.example"),
            about: about.to_owned(),
        }
    }

    /// Une radio sans fin : 4000 octets de son, un titre, et ainsi de suite.
    struct Endless {
        played: usize,
        left: usize,
        title: Vec<u8>,
    }

    impl Read for Endless {
        fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
            if self.left == 0 {
                self.left = 4000;
                let title = std::mem::replace(&mut self.title, vec![0]);
                return title.as_slice().read(out);
            }
            let tone = TONE.get(self.played % TONE.len()..).unwrap_or_default();
            let read = tone.take(self.left as u64).read(out)?;
            self.left -= read;
            self.played += read;
            Ok(read)
        }
    }

    /// Des postes qui n'existent pas.
    const INVENTED: Source = Source {
        find: |words| {
            Ok(if words == "Nulle part" {
                Vec::new()
            } else {
                vec![
                    station("Jazz du port", "Jazz"),
                    station("Onde bleue", "Classique"),
                    station("Radio Comptoir", "Infos et débats"),
                    station("Nuit blanche", "Électronique"),
                    station("Le grand air des montagnes du soir", "Folk, Suisse"),
                ]
            })
        },
        listen: |address| {
            let mut title = b"\x04StreamTitle='Quartet de minuit - Quai 7';".to_vec();
            title.resize(65, 0);
            let sound: Box<dyn Read + Send> = match address {
                "https://Radio Comptoir.example" => {
                    return Err(Trouble::Unreachable("essai".to_owned()));
                }
                "https://Nuit blanche.example" => Box::new(io::repeat(0)),
                _ => Box::new(Endless {
                    played: 0,
                    left: 4000,
                    title,
                }),
            };
            Ok(Live {
                sound,
                every: NonZeroUsize::new(4000),
            })
        },
    };

    const OFFLINE: Source = Source {
        find: |_| Err(Trouble::Unreachable("essai".to_owned())),
        listen: |_| Err(Trouble::Unreachable("essai".to_owned())),
    };

    struct Bench {
        app: App,
        canvas: Canvas,
        /// Ce que le haut-parleur reçoit.
        heard: File,
    }

    impl Bench {
        fn new(path: PathBuf, source: Source) -> io::Result<Self> {
            let (reader, writer) = io::pipe()?;
            let output = Output::new(File::from(OwnedFd::from(writer)));
            let engine = Engine::start(output, source.listen);
            let mut app = App::new(path, source, Some(engine));
            app.access = Access::Allowed;
            app.volume = 4;
            let canvas = Canvas::new(720, 1384).map_err(io::Error::other)?;
            let heard = File::from(OwnedFd::from(reader));
            let mut bench = Self { app, canvas, heard };
            bench.settle();
            Ok(bench)
        }

        /// Attend les réponses, puis dessine.
        fn settle(&mut self) {
            self.tick();
            while matches!(&self.app.screen, Screen::Search(search) if search.is_waiting()) {
                thread::sleep(Duration::from_millis(1));
                self.tick();
            }
            self.app.draw(&mut self.canvas, false);
        }

        /// Un tour.
        fn tick(&mut self) {
            self.app.tick(&mut System::with_access(self.app.access));
        }

        fn wait_for(&mut self, signal: Signal) {
            for _ in 0..3000 {
                self.tick();
                if self.app.status.signal == signal {
                    self.settle();
                    return;
                }
                thread::sleep(Duration::from_millis(1));
            }
            assert_eq!(self.app.status.signal, signal);
        }

        fn touch(&mut self, place: Point, phase: Phase) {
            let touch = Touch {
                finger: 0,
                phase,
                at: place,
            };
            self.app.touch(touch, &mut System::default());
            self.settle();
        }

        fn tap(&mut self, x: f32, y: f32) {
            self.touch(at(x, y), Phase::Down);
            self.touch(at(x, y), Phase::Up);
        }

        fn event(&mut self, event: Event) {
            self.app
                .event(event, &mut System::with_access(self.app.access));
            self.settle();
        }

        fn chosen(&self) -> &str {
            self.app.stations.chosen().map_or("", |s| &s.name)
        }

        fn capture(&self, name: &str) {
            if let Some(folder) = env::var_os("RUSTINE_CAPTURES") {
                let path = PathBuf::from(folder).join(format!("radio-{name}.ppm"));
                assert!(self.canvas.save(&path).is_ok());
            }
        }

        fn looks(&mut self, name: &str) {
            self.capture(name);
            for (day, size, suffix) in [
                (true, Size::Normal, "jour"),
                (false, Size::Largest, "grand"),
            ] {
                self.canvas.set_look(Look { day, size });
                self.app.draw(&mut self.canvas, true);
                self.capture(&format!("{name}-{suffix}"));
            }
            self.canvas.set_look(Look::default());
            self.app.draw(&mut self.canvas, true);
        }
    }

    fn file(name: &str) -> PathBuf {
        env::temp_dir().join(format!("rustine-radio-{name}-{}", process::id()))
    }

    fn filled(name: &str) -> io::Result<Bench> {
        let path = file(name);
        let mut stations = Stations::open(path.clone());
        for station in (INVENTED.find)("").map_err(io::Error::other)? {
            stations.add(station);
        }
        stations.choose(0);
        let bench = Bench::new(path, INVENTED)?;
        // Le haut-parleur, un peu pressé.
        let mut heard = bench.heard.try_clone()?;
        thread::spawn(move || {
            let mut block = vec![0; 32 << 10];
            while heard.read(&mut block).is_ok_and(|length| length > 0) {
                thread::sleep(Duration::from_millis(2));
            }
        });
        Ok(bench)
    }

    /// Milieu des boutons, du volume et du bas de l'écran.
    const PREVIOUS: (f32, f32) = (84.0, 482.0);
    const MIDDLE: (f32, f32) = (180.0, 482.0);
    const NEXT: (f32, f32) = (276.0, 482.0);
    const BOTTOM: (f32, f32) = (180.0, 652.0);

    #[test]
    fn a_first_station_is_found_and_plays() -> io::Result<()> {
        let path = file("vide");
        let mut bench = Bench::new(path.clone(), INVENTED)?;
        bench.looks("vide");
        assert_eq!(bench.app.header().action, None);
        bench.tap(BOTTOM.0, BOTTOM.1);
        assert_eq!(bench.app.header().title, "Chercher un poste");
        assert!(bench.app.needs().keyboard);
        bench.looks("chercher");
        bench.tap(180.0, 110.0);
        assert_eq!(bench.chosen(), "Jazz du port");
        assert_eq!(bench.app.media, Media::Playing);
        bench.wait_for(Signal::Heard);

        // Le la sort, sans trou, et le titre arrive.
        let mut bytes = vec![0; 48_000 * 4];
        bench.heard.read_exact(&mut bytes)?;
        let (samples, _) = bytes.as_chunks::<4>();
        let left = samples
            .iter()
            .map(|[a, b, _, _]| i16::from_le_bytes([*a, *b]));
        let left: Vec<_> = left.skip(4800).collect();
        let crossings = left.iter().zip(left.iter().skip(1));
        let crossings = crossings.filter(|(a, b)| **a < 0 && **b >= 0).count();
        assert!((390..=400).contains(&crossings), "{crossings}");
        bench.tick();
        assert_eq!(bench.app.status.title, "Quartet de minuit, Quai 7");
        let activity = bench.app.activity().unwrap_or_default();
        assert_eq!(activity.name, "Jazz du port");
        assert_eq!(activity.detail, "Quartet de minuit, Quai 7");

        // Retrouvé au prochain lancement, sans se mettre à jouer.
        let again = Bench::new(path.clone(), INVENTED)?;
        assert_eq!(again.chosen(), "Jazz du port");
        assert_eq!(again.app.media, Media::Off);
        fs::remove_file(path)
    }

    #[test]
    fn the_ruler_and_the_buttons_change_stations() -> io::Result<()> {
        let mut bench = filled("reglette")?;
        bench.capture("silence");
        bench.tap(MIDDLE.0, MIDDLE.1);
        bench.wait_for(Signal::Heard);
        bench.settle();
        bench.looks("joue");
        bench.tap(MIDDLE.0, MIDDLE.1);
        assert_eq!((bench.app.media, bench.app.activity()), (Media::Off, None));
        bench.tap(PREVIOUS.0, PREVIOUS.1);
        assert_eq!(bench.chosen(), "Le grand air des montagnes du soir");
        bench.capture("long");
        bench.tap(NEXT.0, NEXT.1);
        assert_eq!(bench.chosen(), "Jazz du port");

        // Le nom suit le doigt, le son attend qu'il se lève.
        bench.touch(at(60.0, 380.0), Phase::Down);
        bench.touch(at(200.0, 380.0), Phase::Move);
        assert_eq!(bench.chosen(), "Radio Comptoir");
        assert_eq!(bench.app.status.signal, Signal::Silent);
        bench.capture("glisse");
        bench.touch(at(200.0, 380.0), Phase::Up);
        assert_eq!(bench.app.status.signal, Signal::Seeking);
        bench.capture("cherche");
        bench.tap(NEXT.0, NEXT.1);
        bench.wait_for(Signal::Unreadable);
        bench.capture("illisible");
        bench.tap(MIDDLE.0, MIDDLE.1);
        assert_eq!(bench.app.status.signal, Signal::Seeking, "un nouvel essai");

        bench.touch(at(180.0, 626.0), Phase::Down);
        assert_eq!(bench.app.volume, 5);
        bench.touch(at(360.0, 626.0), Phase::Up);
        assert_eq!(bench.app.volume, 10);
        fs::remove_file(file("reglette"))
    }

    #[test]
    fn the_lock_screen_pauses_and_resumes() -> io::Result<()> {
        let mut bench = filled("pause")?;
        bench.event(Event::Play(false));
        assert_eq!(bench.app.media, Media::Off);
        bench.tap(MIDDLE.0, MIDDLE.1);
        bench.event(Event::Hide);
        bench.event(Event::Play(false));
        assert_eq!(bench.app.media, Media::Paused);
        let activity = bench.app.activity().unwrap_or_default();
        assert_eq!(
            (activity.detail.as_str(), activity.loss.as_str()),
            ("En pause", "")
        );
        bench.event(Event::Play(true));
        bench.wait_for(Signal::Heard);
        fs::remove_file(file("pause"))
    }

    #[test]
    fn stations_are_listed_and_removed() -> io::Result<()> {
        let mut bench = filled("liste")?;
        bench.tap(MIDDLE.0, MIDDLE.1);
        bench.event(Event::Action);
        assert_eq!(bench.app.header().title, "Postes");
        bench.looks("postes");
        bench.tap(180.0, 100.0);
        assert_eq!(bench.chosen(), "Onde bleue");
        bench.event(Event::Action);
        bench.event(Event::Action);
        bench.capture("retirer");
        bench.tap(180.0, 40.0);
        assert_eq!(bench.app.media, Media::Playing);
        bench.tap(180.0, 40.0);
        assert_eq!(bench.app.media, Media::Off, "celui qu'on écoutait");
        assert_eq!(bench.chosen(), "Radio Comptoir");
        for _ in 0..3 {
            bench.tap(180.0, 40.0);
        }
        assert_eq!(bench.app.obstacle(), Some(Obstacle::Empty));
        assert_eq!(bench.app.header().title, "Radio");
        fs::remove_file(file("liste"))
    }

    #[test]
    fn says_what_is_missing() -> io::Result<()> {
        let mut bench = filled("manque")?;
        for (access, name) in [(Access::Unknown, "accord"), (Access::Refused, "refus")] {
            bench.app.access = access;
            bench.app.redraw = true;
            bench.settle();
            bench.capture(name);
        }
        bench.app.engine = None;
        bench.app.redraw = true;
        bench.settle();
        bench.capture("ancien");
        assert_eq!(bench.app.obstacle(), Some(Obstacle::Old));
        fs::remove_file(file("manque"))?;

        let mut bench = Bench::new(file("coupe"), OFFLINE)?;
        bench.tap(BOTTOM.0, BOTTOM.1);
        bench.capture("hors-ligne");
        Ok(())
    }
}
