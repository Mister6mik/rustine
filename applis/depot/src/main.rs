//! Dépôt : recevoir des fichiers de l'ordinateur par le Wi-Fi, sans rien y installer.

mod door;
mod http;
mod list;
mod shelf;
mod view;

use std::{
    net::Ipv4Addr,
    process::ExitCode,
    time::{Duration, Instant},
};

use appli::{
    canvas::Canvas,
    program::{Action, Activity, Event, Header, Needs, Program, Sign, System},
    protocol::RECEIVED,
    widgets::Touch,
};
use door::{Batch, Door, State};
use list::List;
use shelf::Shelf;
use view::{Closed, Scene, View};

/// Temps entre deux regards sur la porte.
const GLANCE: Duration = Duration::from_millis(200);
/// Le même, quand personne ne regarde.
const DOZE: Duration = Duration::from_secs(1);
/// Un envoi est fini.
const DONE: u16 = 200;

fn main() -> ExitCode {
    appli::run(App::new(Shelf::new(RECEIVED), door::own_address))
}

struct App {
    shelf: Shelf,
    /// L'adresse du téléphone.
    find: fn() -> Option<Ipv4Addr>,
    /// La porte, ou pourquoi elle est fermée.
    door: Result<Door, Closed>,
    state: State,
    view: View,
    list: Option<List>,
    visible: bool,
    redraw: bool,
}

impl App {
    fn new(shelf: Shelf, find: fn() -> Option<Ipv4Addr>) -> Self {
        Self {
            shelf,
            find,
            door: Err(Closed::NoWifi),
            state: State::default(),
            view: View::default(),
            list: None,
            visible: false,
            redraw: true,
        }
    }

    fn open(&mut self) {
        // L'ancienne rend d'abord son port.
        self.door = Err(Closed::NoWifi);
        if let Some(address) = (self.find)() {
            self.door = Door::open(self.shelf.clone(), address).map_err(|e| {
                eprintln!("porte : {e}");
                Closed::Failed
            });
        }
        self.look();
    }

    fn close(&mut self, why: Closed) {
        self.door = Err(why);
        self.look();
    }

    /// Relève ce qui se passe à la porte.
    fn look(&mut self) {
        self.state = self
            .door
            .as_ref()
            .map_or_else(|_| State::default(), Door::state);
    }

    fn scene(&self) -> Scene {
        match (&self.door, &self.state.batch) {
            (Err(why), _) => Scene::Closed(*why),
            (Ok(_), Some(batch)) => Scene::Receiving(batch.clone()),
            (Ok(door), None) => Scene::Open {
                address: door.address(),
                code: self.state.code.clone(),
                entered: self.state.entered,
                received: self.state.received.clone(),
            },
        }
    }

    fn batch(&self) -> Option<&Batch> {
        self.state.batch.as_ref()
    }

    fn show_list(&mut self, shown: bool) {
        self.list = shown.then(|| List::new(self.shelf.clone()));
        self.redraw = true;
    }

    /// La porte suit le téléphone : son réseau, et l'écran.
    fn follow(&mut self) {
        let here = (self.find)();
        match &self.door {
            Ok(_) if self.batch().is_some() => {}
            Ok(_) if self.state.tries == 0 => self.close(Closed::Tries),
            // L'envoi fini, plus personne ne regarde.
            Ok(_) if !self.visible => self.close(Closed::Asked),
            Ok(door) if !door.is_at(here) => self.open(),
            Err(Closed::NoWifi) if self.visible && here.is_some() => self.open(),
            _ => {}
        }
    }
}

impl Program for App {
    fn header(&self) -> Header {
        if self.list.is_some() {
            return Header {
                back: true,
                ..Header::new("Fichiers reçus")
            };
        }
        Header {
            action: self.batch().is_none().then(|| Action {
                sign: Sign::Word,
                label: "Fichiers".to_owned(),
            }),
            ..Header::new("Dépôt")
        }
    }

    fn needs(&self) -> Needs {
        Needs {
            awake: self.door.is_ok(),
            ..Needs::default()
        }
    }

    fn activity(&self) -> Option<Activity> {
        let batch = self.batch()?;
        Some(Activity {
            name: "Dépôt".to_owned(),
            detail: view::summary(batch),
            loss: "L'envoi s'arrêtera.".to_owned(),
        })
    }

    fn touch(&mut self, touch: Touch, system: &mut System) {
        if let Some(list) = &mut self.list {
            list.touch(touch);
        } else if self.view.touch(touch) {
            match self.door {
                Ok(_) => self.close(Closed::Asked),
                Err(Closed::NoWifi) => system.open_wifi(),
                Err(_) => self.open(),
            }
        }
    }

    fn event(&mut self, event: Event, _: &mut System) {
        match event {
            Event::Show => {
                self.visible = true;
                self.look();
                match &self.door {
                    // L'envoi a continué : l'ordinateur garde son entrée.
                    Ok(door) if self.batch().is_some() => door.set_open(true),
                    _ => self.open(),
                }
            }
            Event::Hide => {
                self.visible = false;
                self.view.release();
                if let Some(list) = &mut self.list {
                    list.release();
                }
                if let Ok(door) = &self.door {
                    door.set_open(false);
                }
                self.look();
                self.follow();
            }
            Event::Back => {
                if !self.list.as_mut().is_some_and(List::back) {
                    self.show_list(false);
                }
                self.redraw = true;
            }
            Event::Action => self.show_list(true),
            _ => {}
        }
    }

    fn deadline(&self) -> Option<Instant> {
        let waiting = self.door.is_ok() || matches!(self.door, Err(Closed::NoWifi));
        let pace = if self.visible { GLANCE } else { DOZE };
        let watched = self.visible || self.batch().is_some();
        (waiting && watched).then(|| Instant::now() + pace)
    }

    fn tick(&mut self, system: &mut System) {
        let before = self.state.received.len();
        self.look();
        if self.state.received.len() > before && self.batch().is_none() {
            system.vibrate(DONE);
            if self.list.is_some() {
                self.show_list(true);
            }
        }
        self.follow();
    }

    fn draw(&mut self, canvas: &mut Canvas, full: bool) {
        let full = full | std::mem::take(&mut self.redraw);
        if let Some(list) = &mut self.list {
            list.draw(canvas, full);
        } else {
            let scene = self.scene();
            self.view.draw(canvas, scene, full);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::{
        env, fs,
        io::{self, Read, Write},
        net::TcpStream,
        path::PathBuf,
        process, thread,
    };

    use appli::{
        canvas::{Point, at},
        theme::{Look, Size},
        widgets::Phase,
    };

    use super::*;

    const BUTTON: (f32, f32) = (180.0, 652.0);

    struct Bench {
        app: App,
        canvas: Canvas,
        folder: PathBuf,
    }

    impl Bench {
        fn new(name: &str, find: fn() -> Option<Ipv4Addr>) -> io::Result<Self> {
            let folder = env::temp_dir().join(format!("rustine-depot-{name}-{}", process::id()));
            let _ = fs::remove_dir_all(&folder);
            fs::create_dir_all(&folder)?;
            let canvas = Canvas::new(720, 1384).map_err(io::Error::other)?;
            let app = App::new(Shelf::new(&folder), find);
            let mut bench = Self {
                app,
                canvas,
                folder,
            };
            bench.event(Event::Show);
            Ok(bench)
        }

        fn settle(&mut self) {
            self.app.tick(&mut System::default());
            self.app.draw(&mut self.canvas, false);
        }

        fn event(&mut self, event: Event) {
            self.app.event(event, &mut System::default());
            self.settle();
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

        /// Ouvre une connexion à la porte, et y écrit ceci.
        fn call(&self, request: &str) -> io::Result<TcpStream> {
            let Ok(door) = &self.app.door else {
                return Err(io::ErrorKind::ConnectionRefused.into());
            };
            let host = door.address();
            let mut stream = TcpStream::connect(if host.contains(':') {
                host.clone()
            } else {
                format!("{host}:80")
            })?;
            stream.write_all(request.replace("HOST", &host).as_bytes())?;
            Ok(stream)
        }

        /// Tape le code, et renvoie le biscuit.
        fn enter(&self) -> io::Result<String> {
            let code = &self.app.state.code;
            let mut stream = self.call(&format!(
                "POST /code HTTP/1.1\r\nHost: HOST\r\nContent-Length: 4\r\n\r\n{code}"
            ))?;
            let mut answer = String::new();
            stream.read_to_string(&mut answer)?;
            let (_, rest) = answer.split_once("porte=").unwrap_or_default();
            Ok(format!("porte={}", rest.get(..32).unwrap_or_default()))
        }

        /// Commence un envoi, sans le finir.
        fn start(
            &self,
            cookie: &str,
            (name, rank, total): (&str, u32, u32),
            (here, length): (usize, usize),
        ) -> io::Result<TcpStream> {
            let mut stream = self.call(&format!(
                "PUT /recu?nom={name}&rang={rank}&total={total} HTTP/1.1\r\nHost: HOST\r\n\
                 Cookie: {cookie}\r\nContent-Length: {length}\r\n\r\n"
            ))?;
            stream.write_all(&vec![7; here])?;
            Ok(stream)
        }

        fn send(&self, cookie: &str, place: (&str, u32, u32), length: usize) -> io::Result<()> {
            let mut stream = self.start(cookie, place, (length, length))?;
            stream.read_to_end(&mut Vec::new()).map(|_| ())
        }

        fn wait_until(&mut self, mut ready: impl FnMut(&App) -> bool) {
            for _ in 0..2000 {
                self.settle();
                if ready(&self.app) {
                    return;
                }
                thread::sleep(Duration::from_millis(1));
            }
            assert!(ready(&self.app));
        }

        /// Une capture à montrer : l'adresse et le code sont inventés.
        fn pose(&mut self, name: &str) {
            let mut scene = self.app.scene();
            if let Scene::Open { address, code, .. } = &mut scene {
                assert!(address.starts_with("127.0.0.1"));
                "192.168.1.27".clone_into(address);
                "4827".clone_into(code);
            }
            self.app.view.draw(&mut self.canvas, scene, true);
            self.capture(name);
            self.app.draw(&mut self.canvas, true);
        }

        fn capture(&self, name: &str) {
            if let Some(folder) = env::var_os("RUSTINE_CAPTURES") {
                let path = PathBuf::from(folder).join(format!("depot-{name}.ppm"));
                assert!(self.canvas.save(&path).is_ok());
            }
        }

        fn looks(&mut self, name: &str) {
            for (day, size, suffix) in [
                (true, Size::Normal, "-jour"),
                (false, Size::Largest, "-grand"),
                (false, Size::Normal, ""),
            ] {
                self.canvas.set_look(Look { day, size });
                self.app.draw(&mut self.canvas, true);
                self.capture(&format!("{name}{suffix}"));
            }
        }
    }

    #[allow(clippy::unnecessary_wraps, reason = "la forme que l'appli attend")]
    fn home() -> Option<Ipv4Addr> {
        Some(Ipv4Addr::LOCALHOST)
    }

    #[test]
    fn files_arrive_and_are_removed() -> io::Result<()> {
        let mut bench = Bench::new("envoi", home)?;
        let code = bench.app.state.code.clone();
        bench.pose("porte");
        let cookie = bench.enter()?;
        bench.wait_until(|app| app.state.entered);
        bench.looks("entree");

        bench.send(&cookie, ("Quai%207.mp3", 1, 3), 4_100_000)?;
        let mut middle = bench.start(
            &cookie,
            (
                "Le%20tour%20du%20monde%20en%20quatre-vingts%20jours.epub",
                2,
                3,
            ),
            (600_000, 1_000_000),
        )?;
        bench.wait_until(|app| app.batch().is_some_and(|batch| batch.bytes == 600_000));
        bench.looks("arrive");
        assert_eq!(bench.app.header().action, None);
        let told = bench.app.activity().unwrap_or_default();
        assert_eq!(
            (told.name.as_str(), told.detail.as_str()),
            ("Dépôt", "1 sur 3 fichiers reçus")
        );

        // Caché, l'envoi continue, mais le code ne vaut plus rien.
        bench.event(Event::Hide);
        assert!(bench.app.door.is_ok());
        assert_eq!(bench.app.state.code, code);
        assert_eq!(bench.enter()?, "porte=");
        bench.event(Event::Show);
        assert_eq!(bench.app.state.code, code);
        middle.write_all(&vec![7; 400_000])?;
        middle.read_to_end(&mut Vec::new())?;
        bench.send(&cookie, ("photo.jpg", 3, 3), 300_000)?;
        bench.wait_until(|app| app.batch().is_none() && app.state.received.len() == 3);
        bench.looks("recus");
        bench.pose("affiche");

        bench.event(Event::Action);
        assert!(bench.app.header().back);
        bench.looks("fichiers");
        bench.tap(180.0, 110.0);
        bench.looks("retirer");
        bench.tap(260.0, 652.0);
        assert_eq!(fs::read_dir(&bench.folder)?.count(), 2);
        bench.event(Event::Back);
        assert!(!bench.app.header().back);

        bench.event(Event::Hide);
        assert!(bench.app.door.is_err());
        bench.event(Event::Show);
        assert!(bench.app.door.is_ok() && !bench.app.state.entered);
        fs::remove_dir_all(&bench.folder)
    }

    #[test]
    fn the_button_stops_and_reopens() -> io::Result<()> {
        let mut bench = Bench::new("arret", home)?;
        let cookie = bench.enter()?;
        let _cut = bench.start(&cookie, ("film.mkv", 1, 1), (70_000, 1_000_000))?;
        bench.wait_until(|app| app.batch().is_some_and(|batch| batch.bytes > 0));
        bench.looks("seul");
        bench.tap(BUTTON.0, BUTTON.1);
        assert_eq!(bench.app.scene(), Scene::Closed(Closed::Asked));
        assert!(bench.app.activity().is_none() && !bench.app.needs().awake);
        bench.looks("fermee");
        bench.tap(BUTTON.0, BUTTON.1);
        assert!(bench.app.door.is_ok());

        for _ in 0..door::TRIES {
            bench.app.state.code = "faux".to_owned();
            bench.enter()?;
        }
        bench.settle();
        assert_eq!(bench.app.scene(), Scene::Closed(Closed::Tries));
        bench.looks("essais");
        fs::remove_dir_all(&bench.folder)
    }

    #[test]
    fn without_wifi_it_says_so() -> io::Result<()> {
        let mut bench = Bench::new("sans", || None)?;
        assert_eq!(bench.app.scene(), Scene::Closed(Closed::NoWifi));
        bench.looks("sans-wifi");
        bench.app.list = Some(List::new(bench.app.shelf.clone()));
        bench.looks("vide");
        bench.app.list = None;
        // Le Wi-Fi revient : la porte s'ouvre toute seule.
        bench.app.find = home;
        bench.settle();
        assert!(bench.app.door.is_ok());
        fs::remove_dir_all(&bench.folder)
    }
}
