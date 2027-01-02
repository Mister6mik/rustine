//! Musique : les disques de l'ordinateur, reçus par Dépôt, qui jouent même écran éteint.

mod engine;
mod library;
mod motion;
mod player;
mod record;
mod shelf;
mod sleeve;

use std::{
    fs, io,
    path::{Path, PathBuf},
    process::ExitCode,
    sync::Arc,
    time::{Duration, Instant},
};

use appli::{
    audio::Output,
    canvas::Canvas,
    file,
    program::{Access, Action, Activity, Event, Header, Media, Program, Sign, System},
    protocol::RECEIVED,
    widgets::Touch,
};
use engine::{Engine, Status};
use library::{Disc, Library};
use player::{Obstacle, Player, View};
use serde::{Deserialize, Serialize};
use shelf::{Shelf, Tracks};

/// Temps entre deux regards sur la platine.
const GLANCE: Duration = Duration::from_millis(250);
/// Le même, quand le disque tourne à l'écran.
const FRAME: Duration = Duration::from_millis(40);
/// Le même, quand personne ne regarde.
const DOZE: Duration = Duration::from_secs(2);
/// « Précédent » revient d'abord au début du titre, passé ce nombre de secondes.
const AGAIN: f64 = 3.0;

const REASON: &str = "Pour jouer la musique reçue par Dépôt.";
/// Où on en était.
const KEPT: &str = "lecture.json";

fn main() -> ExitCode {
    // L'interface lance l'appli dans le dossier de ses fichiers.
    let engine = Output::take().map(Engine::start);
    appli::run(App::new(
        PathBuf::from(RECEIVED),
        PathBuf::from("."),
        engine,
    ))
}

/// De quoi reprendre au prochain lancement.
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
struct Kept {
    disc: String,
    file: String,
    place: f64,
}

enum Screen {
    Player,
    Shelf(Shelf),
    Tracks(Tracks),
}

struct App {
    folder: PathBuf,
    home: PathBuf,
    library: Library,
    /// Absent si ce Rustine ne sait pas faire jouer une appli.
    engine: Option<Engine>,
    player: Player,
    screen: Screen,
    access: Access,
    /// Le disque sur la platine.
    disc: Option<Arc<Disc>>,
    status: Status,
    media: Media,
    kept: Kept,
    visible: bool,
    redraw: bool,
}

impl App {
    fn new(folder: PathBuf, home: PathBuf, engine: Option<Engine>) -> Self {
        // Un fichier absent ou abîmé : on repart du premier disque.
        let kept = fs::read(home.join(KEPT)).unwrap_or_default();
        Self {
            library: Library::new(folder.clone(), home.clone()),
            folder,
            engine,
            player: Player::default(),
            screen: Screen::Player,
            access: Access::Unknown,
            disc: None,
            status: Status::default(),
            media: Media::Off,
            kept: serde_json::from_slice(&kept).unwrap_or_default(),
            home,
            visible: false,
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
            _ if self.engine.is_none() || !known => Some(Obstacle::Old),
            Access::Unknown => Some(Obstacle::Unasked),
            Access::Refused => Some(Obstacle::Refused),
            Access::Allowed if self.disc.is_some() => None,
            Access::Allowed if self.library.discs().is_none() => Some(Obstacle::Reading),
            Access::Allowed => Some(Obstacle::Empty),
        }
    }

    /// Pose ce disque sur la platine.
    fn load(&mut self, disc: &Disc, index: usize, place: f64, system: &mut System) {
        let playing = self.media == Media::Playing;
        let files = disc.tracks.iter().map(|t| self.library.path(&t.file));
        if let Some(engine) = &self.engine {
            engine.load(files.collect(), index, place, playing);
        }
        self.disc = Some(Arc::new(disc.clone()));
        self.look(system);
    }

    fn set_media(&mut self, media: Media, system: &mut System) {
        if self.media != media {
            system.set_media(media);
        }
        self.media = media;
        if let Some(engine) = &self.engine {
            engine.set_playing(media == Media::Playing);
        }
        self.look(system);
        self.save();
    }

    fn jump(&mut self, index: usize, place: f64, system: &mut System) {
        if let Some(engine) = &self.engine {
            engine.jump(index, place);
        }
        self.look(system);
        self.save();
    }

    /// Relève où en est la platine.
    fn look(&mut self, system: &mut System) {
        let status = self.engine.as_ref().map(Engine::status);
        let status = status.unwrap_or_default();
        let turned = status.index != self.status.index;
        self.status = status;
        if status.finished && self.media == Media::Playing {
            // Le disque est fini : il n'y a plus rien à reprendre.
            self.media = Media::Off;
            system.set_media(Media::Off);
            self.save();
        } else if turned {
            self.save();
        }
    }

    fn save(&mut self) {
        let Some(disc) = &self.disc else {
            return;
        };
        let Some(track) = disc.tracks.get(self.status.index) else {
            return;
        };
        let kept = Kept {
            disc: disc.title.clone(),
            file: track.file.clone(),
            place: self.status.place.round(),
        };
        if kept == self.kept {
            return;
        }
        let text = serde_json::to_vec(&kept).map_err(io::Error::from);
        if let Err(e) = text.and_then(|text| file::replace(&self.home.join(KEPT), &text)) {
            eprintln!("lecture : {e}");
        }
        self.kept = kept;
    }

    /// Suit la collection : le disque posé a pu changer, ou partir.
    fn follow_library(&mut self, system: &mut System) {
        if !self.library.look() {
            return;
        }
        self.redraw = true;
        let Some(discs) = self.library.discs() else {
            return;
        };
        let named = |disc: &&Disc| disc.title == self.kept.disc;
        let Some(disc) = discs.iter().find(named).or(discs.first()).cloned() else {
            self.disc = None;
            self.show(Screen::Player);
            if self.media != Media::Off {
                self.set_media(Media::Off, system);
            }
            return;
        };
        if self.disc.as_deref() == Some(&disc) {
            return;
        }
        let wanted = disc.tracks.iter().position(|t| t.file == self.kept.file);
        let place = match wanted {
            Some(_) if self.disc.is_some() => self.status.place,
            Some(_) => self.kept.place,
            None => 0.0,
        };
        self.load(&disc, wanted.unwrap_or(0), place, system);
        if let Screen::Tracks(_) = self.screen
            && let Some(disc) = &self.disc
        {
            self.screen = Screen::Tracks(Tracks::new(Arc::clone(disc)));
        }
    }

    fn follow_player(&mut self, wish: player::Wish, system: &mut System) {
        let Some(disc) = self.disc.clone() else {
            match self.obstacle() {
                Some(Obstacle::Unasked) => system.ask_files(REASON),
                Some(Obstacle::Empty) => system.open_depot(),
                _ => {}
            }
            return;
        };
        let (index, count) = (self.status.index, disc.tracks.len());
        match wish {
            player::Wish::Toggle if self.media == Media::Playing => {
                self.set_media(Media::Paused, system);
            }
            player::Wish::Toggle => self.set_media(Media::Playing, system),
            player::Wish::Step(true) => self.jump((index + 1) % count.max(1), 0.0, system),
            player::Wish::Step(false) if self.status.place > AGAIN => {
                self.jump(index, 0.0, system);
            }
            player::Wish::Step(false) => self.jump(index.saturating_sub(1), 0.0, system),
            player::Wish::Seek(part) => {
                let seconds = disc.tracks.get(index).map_or(0, |track| track.seconds);
                self.jump(index, f64::from(part) * f64::from(seconds), system);
            }
            player::Wish::Tracks => self.show(Screen::Tracks(Tracks::new(disc))),
            player::Wish::Help => {}
        }
    }
}

impl Program for App {
    fn header(&self) -> Header {
        let title = match &self.screen {
            Screen::Player => {
                return Header {
                    action: self.obstacle().is_none().then(|| Action {
                        sign: Sign::Word,
                        label: "Disques".to_owned(),
                    }),
                    ..Header::new("Musique")
                };
            }
            Screen::Shelf(_) => "Disques",
            Screen::Tracks(tracks) => &tracks.disc.title,
        };
        Header {
            back: true,
            ..Header::new(title)
        }
    }

    fn activity(&self) -> Option<Activity> {
        let disc = self.disc.as_ref()?;
        let track = disc.tracks.get(self.status.index)?;
        let artist = [&track.artist, &disc.artist, &disc.title];
        let artist = artist.into_iter().find(|name| !name.is_empty());
        let artist = artist.cloned().unwrap_or_default();
        let (detail, loss) = match self.media {
            Media::Off => return None,
            Media::Paused => (format!("En pause, {artist}"), String::new()),
            Media::Playing => (artist, "La musique s'arrêtera.".to_owned()),
        };
        Some(Activity {
            name: track.title.clone(),
            detail,
            loss,
        })
    }

    fn touch(&mut self, touch: Touch, system: &mut System) {
        match &mut self.screen {
            Screen::Player => {
                if let Some(wish) = self.player.touch(touch) {
                    self.follow_player(wish, system);
                }
            }
            Screen::Shelf(rack) => {
                let Some(index) = rack.touch(touch) else {
                    return;
                };
                let disc = self.library.discs().and_then(|discs| discs.get(index));
                let Some(disc) = disc.cloned() else {
                    return;
                };
                // Le disque déjà posé continue là où il est.
                if self.disc.as_deref() != Some(&disc) {
                    self.load(&disc, 0, 0.0, system);
                }
                self.set_media(Media::Playing, system);
                self.show(Screen::Player);
            }
            Screen::Tracks(tracks) => {
                if let Some(index) = tracks.touch(touch) {
                    self.jump(index, 0.0, system);
                    self.set_media(Media::Playing, system);
                    self.show(Screen::Player);
                }
            }
        }
    }

    fn event(&mut self, event: Event, system: &mut System) {
        self.access = system.files();
        match event {
            Event::Show => {
                self.visible = true;
                match self.obstacle() {
                    Some(Obstacle::Old | Obstacle::Refused) => {}
                    Some(Obstacle::Unasked) => system.ask_files(REASON),
                    _ => self.library.refresh(),
                }
                self.look(system);
            }
            Event::Hide => {
                self.visible = false;
                self.player.release();
                match &mut self.screen {
                    Screen::Player => {}
                    Screen::Shelf(rack) => rack.release(),
                    Screen::Tracks(tracks) => tracks.release(),
                }
                self.look(system);
                self.save();
            }
            Event::FilesRefused => self.redraw = true,
            Event::Play(true) if self.disc.is_some() => self.set_media(Media::Playing, system),
            Event::Play(false) if self.media == Media::Playing => {
                self.set_media(Media::Paused, system);
            }
            Event::Back => self.show(Screen::Player),
            Event::Action => self.show(Screen::Shelf(Shelf::default())),
            _ => {}
        }
    }

    fn deadline(&self) -> Option<Instant> {
        let playing = self.media == Media::Playing;
        // Écran éteint ou ailleurs dans l'appli, rien ne tourne.
        let on_deck = self.visible && self.disc.is_some() && matches!(self.screen, Screen::Player);
        let turning = on_deck && self.player.is_moving(playing);
        let busy = turning || playing || self.library.is_reading();
        let pace = match (turning, self.visible) {
            (true, _) => FRAME,
            (false, true) => GLANCE,
            (false, false) => DOZE,
        };
        busy.then(|| Instant::now() + pace)
    }

    fn tick(&mut self, system: &mut System) {
        self.access = system.files();
        self.follow_library(system);
        self.look(system);
    }

    fn draw(&mut self, canvas: &mut Canvas, full: bool) {
        let full = full | std::mem::take(&mut self.redraw);
        let playing = self.media == Media::Playing;
        match (&mut self.screen, &self.disc) {
            (Screen::Shelf(rack), _) => {
                let active = self.disc.as_ref().filter(|_| playing);
                let active = active.map(|disc| &*disc.title);
                rack.draw(canvas, &self.library, active, full);
            }
            (Screen::Tracks(tracks), _) => {
                // Un nouveau titre commence pendant qu'on regarde.
                tracks.draw(canvas, self.status.index, full);
            }
            (Screen::Player, Some(disc)) => {
                let view = View {
                    disc: Arc::clone(disc),
                    cover: self.library.cover(&disc.title).cloned(),
                    index: self.status.index,
                    place: whole(self.status.place),
                    playing,
                };
                self.player.draw(canvas, &view, full);
            }
            (Screen::Player, None) => {
                let obstacle = self.obstacle().unwrap_or(Obstacle::Empty);
                self.player.draw_obstacle(canvas, obstacle, full);
            }
        }
    }
}

#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "`as` borne la valeur"
)]
fn whole(seconds: f64) -> u32 {
    seconds as u32
}

#[cfg(test)]
mod tests {
    use std::{env, fs::File, io::Read, os::fd::OwnedFd, process, thread};

    use appli::{
        canvas::{Point, at},
        theme::{Look, Size},
        widgets::Phase,
    };

    use super::*;
    use crate::{library::Track, record::sample};

    struct Bench {
        app: App,
        canvas: Canvas,
        home: PathBuf,
    }

    const MIDDLE: (f32, f32) = (180.0, 516.0);
    const PREVIOUS: (f32, f32) = (84.0, 516.0);
    const NEXT: (f32, f32) = (276.0, 516.0);
    const BOTTOM: (f32, f32) = (180.0, 652.0);

    impl Bench {
        fn new(name: &str, files: &[&str], access: Access) -> io::Result<Self> {
            let home = env::temp_dir().join(format!("rustine-musique-{name}-{}", process::id()));
            let _ = fs::remove_dir_all(&home);
            fs::create_dir_all(home.join("recus"))?;
            for file in files {
                fs::copy(sample(file), home.join("recus").join(file))?;
            }
            Self::open(home, access)
        }

        fn open(home: PathBuf, access: Access) -> io::Result<Self> {
            let (reader, writer) = io::pipe()?;
            let engine = Engine::start(Output::new(File::from(OwnedFd::from(writer))));
            // Un haut-parleur quatre fois trop pressé.
            thread::spawn(move || {
                let mut reader = reader;
                let mut block = vec![0; 19_200];
                while reader.read_exact(&mut block).is_ok() {
                    thread::sleep(Duration::from_millis(25));
                }
            });
            let app = App::new(home.join("recus"), home.clone(), Some(engine));
            let canvas = Canvas::new(720, 1384).map_err(io::Error::other)?;
            let mut bench = Self { app, canvas, home };
            bench.app.access = access;
            if access == Access::Allowed {
                bench.app.library.refresh();
            }
            bench.app.visible = true;
            bench.until(|app| !app.library.is_reading());
            Ok(bench)
        }

        fn settle(&mut self) {
            let mut system = System::default();
            self.app.follow_library(&mut system);
            self.app.look(&mut system);
            self.app.draw(&mut self.canvas, false);
        }

        fn until(&mut self, ready: fn(&App) -> bool) {
            for _ in 0..4000 {
                self.settle();
                if ready(&self.app) {
                    return;
                }
                thread::sleep(Duration::from_millis(1));
            }
            assert!(ready(&self.app), "{:?}", self.app.status);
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

        fn tap(&mut self, (x, y): (f32, f32)) {
            self.touch(at(x, y), Phase::Down);
            self.touch(at(x, y), Phase::Up);
        }

        fn event(&mut self, event: Event) {
            let access = self.app.access;
            self.app.event(event, &mut System::with_access(access));
            self.settle();
        }

        fn title(&self) -> String {
            let track = self.app.disc.as_ref();
            let track = track.and_then(|disc| disc.tracks.get(self.app.status.index));
            track.map_or(String::new(), |track| track.title.clone())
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
                    let path = PathBuf::from(folder).join(format!("musique-{name}{suffix}.ppm"));
                    assert!(self.canvas.save(&path).is_ok());
                }
            }
        }
    }

    const ALL: [&str; 4] = ["grues.mp3", "train.flac", "ecume.m4a", "galets.ogg"];

    #[test]
    fn a_disc_is_chosen_and_plays_to_its_end() -> io::Result<()> {
        let mut bench = Bench::new("joue", &ALL, Access::Allowed)?;
        assert_eq!(
            (bench.title().as_str(), bench.app.media),
            ("Écume", Media::Off)
        );
        bench.event(Event::Action);
        bench.looks("disques");
        bench.tap((270.0, 80.0));
        assert_eq!(bench.title(), "Premier train");
        assert_eq!(bench.app.media, Media::Playing);
        let told = bench.app.activity().unwrap_or_default();
        assert_eq!(
            (&*told.name, &*told.detail),
            ("Premier train", "Quartet de minuit")
        );
        // Sans qu'on y touche, le titre suivant commence, puis le disque finit.
        bench.until(|app| app.status.index == 1 && app.status.place > 1.0);
        bench.tap(BOTTOM);
        assert_eq!(bench.app.header().title, "Quai 7");
        bench.looks("titres");
        bench.event(Event::Back);
        bench.looks("joue");
        bench.until(|app| app.media == Media::Off);
        assert_eq!(bench.title(), "Premier train");
        assert!(bench.app.activity().is_none());
        fs::remove_dir_all(bench.home)
    }

    #[test]
    fn the_record_turns_only_while_it_is_seen_playing() -> io::Result<()> {
        let mut bench = Bench::new("tourne", &ALL, Access::Allowed)?;
        let near = |bench: &Bench| {
            let next = bench.app.deadline();
            next.is_some_and(|next| next <= Instant::now() + FRAME)
        };
        bench.looks("arret");
        assert!(!near(&bench));
        // Sans le son, pour que le disque ne finisse pas pendant l'essai.
        bench.app.media = Media::Playing;
        for frame in 0..30 {
            thread::sleep(Duration::from_millis(20));
            bench.settle();
            if frame == 8 {
                bench.looks("sort");
            }
        }
        assert!(near(&bench));
        let before = bench.canvas.snapshot();
        thread::sleep(Duration::from_millis(40));
        bench.app.draw(&mut bench.canvas, false);
        assert_ne!(before, bench.canvas.snapshot());
        bench.looks("tourne");
        // Ailleurs dans l'appli, ou écran éteint, il ne coûte rien.
        bench.event(Event::Action);
        assert!(!near(&bench));
        bench.event(Event::Back);
        assert!(near(&bench));
        bench.event(Event::Hide);
        assert!(!near(&bench));
        bench.app.visible = true;
        bench.event(Event::Play(false));
        for _ in 0..60 {
            thread::sleep(Duration::from_millis(20));
            bench.settle();
        }
        assert!(bench.app.deadline().is_none());
        fs::remove_dir_all(bench.home)
    }

    #[test]
    fn it_resumes_where_it_was() -> io::Result<()> {
        let mut bench = Bench::new("reprise", &ALL, Access::Allowed)?;
        bench.event(Event::Action);
        bench.tap((270.0, 80.0));
        bench.tap(NEXT);
        assert_eq!(bench.title(), "Les grues dansent");
        bench.event(Event::Play(false));
        assert_eq!(bench.app.media, Media::Paused);
        // Le curseur, au trois quarts.
        bench.touch(at(100.0, 404.0), Phase::Down);
        bench.touch(at(257.0, 404.0), Phase::Move);
        bench.touch(at(257.0, 404.0), Phase::Up);
        assert!((bench.app.status.place - 3.0).abs() < 0.2);
        bench.looks("pause");
        bench.event(Event::Hide);

        let mut again = Bench::open(bench.home.clone(), Access::Allowed)?;
        assert_eq!(again.title(), "Les grues dansent");
        assert!((again.app.status.place - 3.0).abs() < 0.6);
        assert_eq!(again.app.media, Media::Off);
        again.app.status.place = 3.5;
        again.tap(MIDDLE);
        again.until(|app| app.status.place > 3.3 || app.media == Media::Off);
        again.tap(PREVIOUS);
        again.tap(PREVIOUS);

        // Ses fichiers partent : il ne reste rien.
        fs::remove_dir_all(again.home.join("recus"))?;
        fs::create_dir(again.home.join("recus"))?;
        again.event(Event::Show);
        again.until(|app| !app.library.is_reading());
        assert_eq!(again.app.obstacle(), Some(Obstacle::Empty));
        assert_eq!(again.app.media, Media::Off);
        again.looks("vide");
        fs::remove_dir_all(again.home)
    }

    #[test]
    fn it_says_what_it_needs() -> io::Result<()> {
        let mut bench = Bench::new("accord", &[], Access::Unknown)?;
        assert_eq!(bench.app.obstacle(), Some(Obstacle::Unasked));
        bench.looks("accord");
        bench.app.access = Access::Refused;
        bench.looks("refus");
        fs::remove_dir_all(&bench.home)?;
        assert_eq!(bench.app.obstacle(), Some(Obstacle::Old));
        bench.looks("ancien");
        Ok(())
    }

    #[test]
    fn a_whole_collection_to_look_at() -> io::Result<()> {
        let mut bench = Bench::new("images", &["ecume.m4a"], Access::Allowed)?;
        let track = |title: &str, artist: &str, seconds| Track {
            file: "ecume.m4a".to_owned(),
            title: title.to_owned(),
            artist: artist.to_owned(),
            seconds,
        };
        let disc = |title: &str, artist: &str| Disc {
            title: title.to_owned(),
            artist: artist.to_owned(),
            tracks: vec![
                track("Premier train", artist, 212),
                track("Les grues dansent", artist, 245),
                track(
                    "Une très longue nuit sur les quais de la gare du port",
                    artist,
                    3725,
                ),
                track("À deux voix", "Anna Lise", 187),
            ],
        };
        let discs = [
            ("Quai 7", "Quartet de minuit"),
            ("Marée haute", "Onde bleue"),
            ("Plein sud", "Les Cigales"),
            ("Papier", "Anna Lise"),
            ("Les grands airs de la montagne", "Plusieurs artistes"),
            ("Nuit blanche", "Jazz du port"),
            ("En vrac", ""),
            ("Lampadaires", "Radio Comptoir"),
        ]
        .map(|(title, artist)| disc(title, artist));
        bench.app.library.pretend(discs.to_vec());
        bench.app.media = Media::Playing;
        bench.app.show(Screen::Shelf(Shelf::default()));
        bench.app.disc = discs.first().cloned().map(Arc::new);
        bench.looks("collection");
        (bench.app.status.index, bench.app.status.place) = (1, 92.0);
        bench.app.show(Screen::Player);
        bench.looks("ecoute");
        bench.app.status.index = 2;
        bench.looks("long");
        bench.app.show(Screen::Tracks(Tracks::new(Arc::new(disc(
            "Quai 7",
            "Quartet de minuit",
        )))));
        bench.looks("liste");
        fs::remove_dir_all(bench.home)
    }
}
