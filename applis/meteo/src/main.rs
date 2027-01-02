//! Météo : l'affiche du ciel, le prochain changement, 24 heures et 7 jours.

mod cities;
mod forecast;
mod page;
mod search;
mod sky;
mod source;

use std::{
    path::PathBuf,
    process::ExitCode,
    sync::mpsc::{Receiver, TryRecvError},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use appli::{
    canvas::Canvas,
    program::{Access, Action, Event, Header, Needs, Program, Sign, System},
    widgets::Touch,
};
use cities::{Cities, List, Wish};
use forecast::Forecast;
use page::{Obstacle, Page, View};
use reseau::Trouble;
use search::Search;
use source::{OPEN_METEO, Source, ask};

/// Une prévision plus vieille est redemandée à l'ouverture, en secondes.
const OLD: i64 = 30 * 60;
/// Le soleil de l'affiche avance par pas de dix minutes.
const PACE: i64 = 600;
/// Temps entre deux regards sur une réponse attendue.
const GLANCE: Duration = Duration::from_millis(150);

const REASON: &str = "Pour recevoir la météo de tes villes.";

fn main() -> ExitCode {
    // L'interface lance l'appli dans le dossier de ses fichiers.
    appli::run(App::new(PathBuf::from("villes.json"), OPEN_METEO, clock))
}

fn clock() -> i64 {
    let elapsed = SystemTime::now().duration_since(UNIX_EPOCH);
    i64::try_from(elapsed.unwrap_or_default().as_secs()).unwrap_or(0)
}

enum Screen {
    City(Page),
    List(List),
    Search(Box<Search>),
}

/// Une prévision demandée, et la ville qu'elle concerne.
struct Request {
    city: (f64, f64),
    answer: Receiver<Result<Forecast, Trouble>>,
}

struct App {
    source: Source,
    clock: fn() -> i64,
    cities: Cities,
    screen: Screen,
    access: Access,
    request: Option<Request>,
    /// La dernière demande a échoué.
    failed: bool,
    visible: bool,
    redraw: bool,
    /// Pas de dix minutes affiché.
    step: i64,
}

impl App {
    fn new(path: PathBuf, source: Source, clock: fn() -> i64) -> Self {
        let cities = Cities::open(path);
        let screen = if cities.all().is_empty() {
            Screen::List(List::default())
        } else {
            Screen::City(Page::default())
        };
        Self {
            source,
            clock,
            cities,
            screen,
            access: Access::Unknown,
            request: None,
            failed: false,
            visible: false,
            redraw: true,
            step: 0,
        }
    }

    fn show(&mut self, screen: Screen) {
        self.screen = screen;
        self.redraw = true;
    }

    fn open_city(&mut self) {
        self.failed = false;
        self.show(Screen::City(Page::default()));
        self.refresh(false);
    }

    /// Demande la prévision de la ville affichée, si elle est vieille ou si `now`.
    fn refresh(&mut self, now: bool) {
        let Some(city) = self.cities.chosen() else {
            return;
        };
        let age = (self.clock)() - city.received;
        let fresh = (0..OLD).contains(&age) && city.forecast.is_some();
        if self.access != Access::Allowed || (fresh && !now) {
            return;
        }
        let place = (city.latitude, city.longitude);
        let asked = self.request.as_ref().is_some_and(|request| {
            let bits = |(a, b): (f64, f64)| (a.to_bits(), b.to_bits());
            bits(request.city) == bits(place)
        });
        if asked {
            return;
        }
        let forecast = self.source.forecast;
        self.request = Some(Request {
            city: place,
            answer: ask(move || forecast(place.0, place.1)),
        });
        self.failed = false;
        self.redraw = true;
    }

    /// Range la réponse attendue, si elle est arrivée.
    fn receive(&mut self) {
        let Some(request) = &self.request else {
            return;
        };
        match request.answer.try_recv() {
            Err(TryRecvError::Empty) => return,
            Ok(Ok(forecast)) => {
                let now = (self.clock)();
                self.cities.receive(request.city, forecast, now);
            }
            Ok(Err(trouble)) => {
                eprintln!("prevision : {trouble}");
                self.failed = true;
            }
            Err(TryRecvError::Disconnected) => self.failed = true,
        }
        self.request = None;
        self.redraw = true;
    }

    fn obstacle(&self) -> Option<Obstacle> {
        match self.access {
            Access::Refused => Some(Obstacle::Refused),
            Access::Unknown => Some(Obstacle::Unasked),
            Access::Allowed => self.failed.then_some(Obstacle::Offline),
        }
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
        let empty = self.cities.all().is_empty();
        match &self.screen {
            Screen::City(_) => Header {
                action: action("Villes"),
                ..Header::new(self.cities.chosen().map_or("Météo", |city| &city.name))
            },
            Screen::List(list) if list.removing => Header {
                back: true,
                ..Header::new("Retirer une ville")
            },
            Screen::List(_) => Header {
                title: "Villes".to_owned(),
                action: action("Retirer").filter(|_| !empty),
                back: !empty,
            },
            Screen::Search(_) => Header {
                back: true,
                ..Header::new("Ajouter une ville")
            },
        }
    }

    fn needs(&self) -> Needs {
        Needs {
            keyboard: matches!(self.screen, Screen::Search(_)),
            ..Needs::default()
        }
    }

    fn touch(&mut self, touch: Touch, system: &mut System) {
        match &mut self.screen {
            Screen::City(page) => {
                if page.touch(touch) {
                    if self.access == Access::Allowed {
                        self.refresh(true);
                    } else {
                        system.ask_network(REASON);
                    }
                }
            }
            Screen::List(list) => match list.touch(touch, &mut self.cities) {
                Some(Wish::Open) => self.open_city(),
                Some(Wish::Add) if self.access == Access::Unknown => system.ask_network(REASON),
                Some(Wish::Add) if self.access == Access::Refused => {
                    self.show(Screen::City(Page::default()));
                }
                Some(Wish::Add) => self.show(Screen::Search(Box::new(Search::new(self.source)))),
                None => {}
            },
            Screen::Search(search) => {
                if let Some(place) = search.touch(touch) {
                    self.cities.add(place);
                    self.open_city();
                }
            }
        }
    }

    fn event(&mut self, event: Event, system: &mut System) {
        self.access = system.access();
        match (event, &mut self.screen) {
            (Event::Show, _) => {
                self.visible = true;
                if self.access == Access::Unknown {
                    system.ask_network(REASON);
                }
                self.refresh(false);
            }
            (Event::Hide, screen) => {
                self.visible = false;
                match screen {
                    Screen::City(page) => page.release(),
                    Screen::List(list) => list.release(),
                    Screen::Search(search) => search.release(),
                }
            }
            (Event::Refused, _) => self.redraw = true,
            (Event::Back, Screen::List(list)) if list.removing => {
                list.removing = false;
                self.redraw = true;
            }
            (Event::Back, Screen::List(_)) => self.open_city(),
            (Event::Back, Screen::Search(_)) | (Event::Action, Screen::City(_)) => {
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
        let answer = self.request.as_ref().map(|_| now + GLANCE);
        // Cachée, l'appli ne se réveille pas pour faire avancer le soleil.
        let left = PACE - (self.clock)().rem_euclid(PACE);
        let step = self
            .visible
            .then(|| now + Duration::from_secs(left.unsigned_abs()));
        typing.into_iter().chain(answer).chain(step).min()
    }

    fn tick(&mut self, _system: &mut System) {
        self.receive();
        if let Screen::Search(search) = &mut self.screen {
            search.tick();
        }
        let step = (self.clock)().div_euclid(PACE);
        self.redraw |= step != self.step;
        self.step = step;
    }

    fn draw(&mut self, canvas: &mut Canvas, full: bool) {
        let full = full | std::mem::take(&mut self.redraw);
        let (now, obstacle) = ((self.clock)(), self.obstacle());
        match &mut self.screen {
            Screen::City(page) => {
                let city = self.cities.chosen();
                let view = View {
                    forecast: city.and_then(|city| city.forecast.as_ref()),
                    received: city.map_or(0, |city| city.received),
                    obstacle,
                    now,
                };
                page.draw(canvas, view, full);
            }
            Screen::List(list) => list.draw(canvas, &self.cities, now, full),
            Screen::Search(search) => search.draw(canvas, full),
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
    use crate::{
        forecast::tests::{NOW, evening, invented},
        source::Place,
    };

    fn place(name: &str, latitude: f64) -> Place {
        Place {
            name: name.to_owned(),
            latitude,
            longitude: 1.0,
            admin1: "Haute-Colle".to_owned(),
            country: "France".to_owned(),
        }
    }

    /// Des villes qui n'existent pas, une par ciel.
    const INVENTED: Source = Source {
        forecast: |latitude, _| {
            let dry = |_| 0.0;
            Ok(match latitude {
                10.0 => invented(2, 4.5, evening),
                11.0 => invented(61, 8.0, |hour| if hour < 22 { 2.0 } else { 0.0 }),
                12.0 => invented(0, 21.0, dry),
                13.0 => invented(3, 11.0, dry),
                14.0 => invented(73, -2.0, |hour| if hour < 20 { 0.4 } else { 0.0 }),
                15.0 => invented(95, 19.0, |hour| if hour == 17 { 9.0 } else { 0.0 }),
                16.0 => invented(45, 4.0, dry),
                _ => return Err(Trouble::Status(500)),
            })
        },
        places: |name| {
            if name == "Nulle part" {
                return Ok(Vec::new());
            }
            Ok([
                "Pont-Rustine",
                "Rustine-sur-Mer",
                "Sainte-Rustine-des-Collines",
            ]
            .iter()
            .zip([10.0, 11.0, 12.0])
            .map(|(name, latitude)| place(name, latitude))
            .collect())
        },
    };

    const OFFLINE: Source = Source {
        forecast: |_, _| Err(Trouble::Unreachable("essai".to_owned())),
        places: |_| Err(Trouble::Unreachable("essai".to_owned())),
    };

    struct Bench {
        app: App,
        canvas: Canvas,
    }

    impl Bench {
        fn new(path: PathBuf, source: Source) -> io::Result<Self> {
            let mut app = App::new(path, source, || NOW);
            app.access = Access::Allowed;
            app.refresh(false);
            let canvas = Canvas::new(720, 1384).map_err(io::Error::other)?;
            let mut bench = Self { app, canvas };
            bench.settle();
            Ok(bench)
        }

        /// Attend les réponses, puis dessine.
        fn settle(&mut self) {
            let waiting = |app: &App| {
                let searching =
                    matches!(&app.screen, Screen::Search(search) if search.is_waiting());
                app.request.is_some() || searching
            };
            while waiting(&self.app) {
                thread::sleep(Duration::from_millis(1));
                self.app.tick(&mut System::default());
            }
            self.app.draw(&mut self.canvas, false);
        }

        fn touch(&mut self, place: Point, phase: Phase) {
            let touch = Touch {
                finger: 0,
                phase,
                at: place,
            };
            self.app.touch(touch, &mut System::default());
            self.app.draw(&mut self.canvas, false);
        }

        fn tap(&mut self, x: f32, y: f32) {
            self.touch(at(x, y), Phase::Down);
            self.touch(at(x, y), Phase::Up);
            self.settle();
        }

        /// Un événement, sans perdre l'accès que l'essai a donné.
        fn event(&mut self, event: Event) {
            let access = self.app.access;
            self.app.event(event, &mut System::default());
            self.app.access = access;
            self.settle();
        }

        fn capture(&self, name: &str) {
            if let Some(folder) = env::var_os("RUSTINE_CAPTURES") {
                let path = PathBuf::from(folder).join(format!("meteo-{name}.ppm"));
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
        env::temp_dir().join(format!("rustine-meteo-{name}-{}", process::id()))
    }

    #[test]
    fn adds_shows_and_removes_cities() -> io::Result<()> {
        let path = file("villes");
        let mut bench = Bench::new(path.clone(), INVENTED)?;
        assert_eq!(bench.app.header().title, "Villes");
        bench.capture("sans-ville");
        // « Ajouter une ville », puis « r », « u » et Entrée.
        bench.tap(180.0, 660.0);
        assert!(bench.app.needs().keyboard);
        bench.capture("recherche");
        let Screen::Search(search) = &mut bench.app.screen else {
            return Err(io::Error::other("pas de recherche"));
        };
        search.type_for_test("Rustine\r");
        bench.settle();
        bench.looks("trouvees");
        bench.tap(180.0, 110.0);
        assert_eq!(bench.app.header().title, "Pont-Rustine");
        bench.looks("ville");
        let (bottom, top) = (at(180.0, 600.0), at(180.0, 100.0));
        bench.touch(bottom, Phase::Down);
        bench.touch(top, Phase::Move);
        bench.touch(top, Phase::Up);
        bench.capture("ville-bas");

        for (name, latitude) in [("Rustine-sur-Mer", 11.0), ("Colleville-la-Grande", 12.0)] {
            bench.app.cities.add(place(name, latitude));
            bench.app.open_city();
            bench.settle();
        }
        bench.event(Event::Action);
        bench.looks("liste");
        bench.tap(180.0, 40.0);
        assert_eq!(bench.app.header().title, "Pont-Rustine");
        // Tout est gardé.
        let again = App::new(path.clone(), OFFLINE, || NOW);
        assert_eq!(again.cities.all(), bench.app.cities.all());

        bench.event(Event::Action);
        bench.event(Event::Action);
        bench.capture("retirer");
        bench.tap(180.0, 40.0);
        bench.event(Event::Back);
        bench.event(Event::Back);
        assert_eq!(bench.app.header().title, "Rustine-sur-Mer");
        fs::remove_file(path)
    }

    #[test]
    fn says_when_the_internet_is_missing() -> io::Result<()> {
        let path = file("coupure");
        let mut cities = Cities::open(path.clone());
        cities.add(place("Pont-Rustine", 10.0));
        let mut bench = Bench::new(path.clone(), OFFLINE)?;
        bench.capture("rien");
        // Une prévision reçue le matin sert encore, mais pas celle d'hier.
        let forecast = invented(2, 4.5, evening);
        let place = (10.0, 1.0);
        (bench.app.cities).receive(place, forecast.clone(), NOW - 5 * 3600);
        bench.app.redraw = true;
        bench.settle();
        bench.looks("coupure");
        // « Réessayer ».
        bench.app.source = INVENTED;
        bench.tap(180.0, 390.0);
        assert!(!bench.app.failed);
        bench.app.cities.receive(place, forecast, NOW - 25 * 3600);
        bench.app.access = Access::Refused;
        bench.app.redraw = true;
        bench.settle();
        bench.capture("refus");
        fs::remove_file(path)
    }

    #[test]
    fn every_sky_has_its_poster() -> io::Result<()> {
        let path = file("ciels");
        for latitude in 11..=16 {
            let mut cities = Cities::open(path.clone());
            cities.add(place("Pont-Rustine", latitude.into()));
            let mut bench = Bench::new(path.clone(), INVENTED)?;
            bench.capture(&format!("ciel-{latitude}"));
            if latitude < 15 {
                // Le même temps, la nuit.
                bench.app.clock = || NOW + 5 * 3600;
                bench.app.redraw = true;
                bench.settle();
                bench.capture(&format!("ciel-{latitude}-nuit"));
            }
            fs::remove_file(&path)?;
        }
        Ok(())
    }
}
