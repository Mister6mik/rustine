//! Démineur : chaque pastille posée marque une mine.

mod field;
mod poster;
mod view;

use std::{
    fs,
    path::PathBuf,
    process::ExitCode,
    time::{Duration, Instant},
};

use appli::{
    canvas::Canvas,
    dialog::{Answer, Dialog},
    file,
    program::{Action, Event, Header, Program, Sign, System},
    widgets::{Kind, Phase, Press, Touch},
};
use field::{Cover, Dug, Field, Size, Wave};

const GAME: &str = "partie";
const RECORDS: &str = "records";
const KEPT: &str = "Tes records sont gardés.";

/// Un doigt qui reste autant fait l'autre geste.
const HOLD: Duration = Duration::from_millis(400);
/// Au-delà, le doigt s'est trompé de case.
const SLACK: f32 = 14.0;
/// Les cases s'ouvrent l'une après l'autre.
const RIPPLE: Duration = Duration::from_millis(28);
/// Le terrain propre se voit un peu, avant l'affiche.
const ADMIRE: Duration = Duration::from_millis(1100);
/// Un doigt pressé ne doit pas relancer une partie juste finie.
const GRACE: Duration = Duration::from_millis(600);

fn main() -> ExitCode {
    // L'interface lance l'appli dans le dossier de ses fichiers.
    appli::run(App::new(PathBuf::from(".")))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum State {
    Playing,
    /// La mine touchée.
    Lost(usize),
    /// Secondes du record d'avant, s'il y en avait un.
    Won(Option<u32>),
}

/// Doigt posé sur une case.
#[derive(Clone, Copy, Debug)]
struct Finger {
    number: usize,
    from: (f32, f32),
    plot: usize,
    /// Il fera l'autre geste à ce moment.
    until: Instant,
}

struct App {
    folder: PathBuf,
    field: Field,
    state: State,
    /// Le bouton choisi pose des pastilles.
    marking: bool,
    /// Meilleurs temps, en secondes, pour chaque taille.
    records: [Option<u32>; 2],
    /// Temps de jeu, sans ce qui court depuis `since`.
    played: Duration,
    since: Option<Instant>,
    /// Cases qui s'ouvrent, et depuis quand.
    wave: Option<(Instant, Wave)>,
    ended: Option<Instant>,
    finger: Option<Finger>,
    press: Press,
    dialog: Option<Dialog>,
    /// Secondes affichées.
    shown: u64,
    redraw: bool,
    height: f32,
}

impl App {
    fn new(folder: PathBuf) -> Self {
        let records = fs::read_to_string(folder.join(RECORDS)).unwrap_or_default();
        let mut records = records.lines().map(|line| line.parse().ok());
        let mut app = Self {
            field: Field::new(Size::default()),
            state: State::Playing,
            marking: false,
            records: [(); 2].map(|()| records.next().flatten()),
            played: Duration::ZERO,
            since: None,
            wave: None,
            ended: None,
            finger: None,
            press: Press::default(),
            dialog: None,
            shown: 0,
            redraw: true,
            height: 692.0,
            folder,
        };
        app.resume();
        app
    }

    /// « grand 108 », puis le terrain.
    fn resume(&mut self) {
        let text = fs::read_to_string(self.folder.join(GAME)).unwrap_or_default();
        let kept = || {
            let (first, field) = text.trim_end().split_once('\n')?;
            let (size, seconds) = first.split_once(' ')?;
            let size = match size {
                "grand" => Size::Large,
                _ => Size::Small,
            };
            let seconds: u32 = seconds.parse().ok()?;
            Some((Field::parse(size, field)?, seconds))
        };
        if let Some((field, seconds)) = kept() {
            self.field = field;
            self.played = Duration::from_secs(seconds.into());
        }
    }

    /// Garde la partie commencée, et oublie une partie finie.
    fn save(&self) {
        let path = self.folder.join(GAME);
        let saved = if self.is_running() {
            let size = match self.field.size {
                Size::Large => "grand",
                Size::Small => "petit",
            };
            let seconds = self.played().as_secs();
            let text = format!("{size} {seconds}\n{}\n", self.field.to_text());
            file::replace(&path, text.as_bytes())
        } else if path.exists() {
            fs::remove_file(path)
        } else {
            Ok(())
        };
        if let Err(e) = saved {
            eprintln!("partie : {e}");
        }
    }

    /// Une partie est commencée, et pas finie.
    fn is_running(&self) -> bool {
        self.state == State::Playing && self.field.is_laid()
    }

    fn played(&self) -> Duration {
        self.played + self.since.map_or(Duration::ZERO, |since| since.elapsed())
    }

    fn stop_clock(&mut self) {
        self.played = self.played();
        self.since = None;
    }

    fn start(&mut self, size: Size) {
        self.field = Field::new(size);
        self.state = State::Playing;
        self.played = Duration::ZERO;
        (self.since, self.wave, self.ended) = (None, None, None);
        (self.finger, self.dialog) = (None, None);
        self.press = Press::default();
        self.redraw = true;
        self.save();
    }

    /// Le geste du bouton choisi, ou l'autre.
    fn act(&mut self, plot: usize, other: bool, system: &mut System) {
        self.redraw = true;
        // Un chiffre ne se marque pas : il ouvre ce qui l'entoure.
        let open = self.field.plots.get(plot).map(|plot| plot.cover) == Some(Cover::Open);
        if self.marking != other && !open {
            if self.field.mark(plot) {
                system.vibrate(if other { 35 } else { 15 });
            }
            return;
        }
        match self.field.dig(plot) {
            Dug::Nothing => {}
            Dug::Mine(mine) => {
                system.vibrate(250);
                self.wave = Some((Instant::now(), self.field.mines_from(mine)));
                self.finish(State::Lost(mine));
            }
            Dug::Opened(wave) => {
                if other {
                    system.vibrate(35);
                }
                self.wave = Some((Instant::now(), wave));
                self.since.get_or_insert_with(Instant::now);
                if self.field.is_clean() {
                    self.win(system);
                }
            }
        }
    }

    fn win(&mut self, system: &mut System) {
        system.vibrate(60);
        self.stop_clock();
        let seconds = u32::try_from(self.played.as_secs()).unwrap_or(u32::MAX);
        let all = Size::ALL.iter().zip(&mut self.records);
        let mut before = None;
        for (_, record) in all.filter(|(size, _)| **size == self.field.size) {
            before = *record;
            *record = Some(record.map_or(seconds, |record| record.min(seconds)));
        }
        let text = self.records.map(|record| match record {
            Some(seconds) => format!("{seconds}\n"),
            None => "aucun\n".to_owned(),
        });
        match file::replace(&self.folder.join(RECORDS), text.concat().as_bytes()) {
            Ok(()) => system.kept(KEPT),
            Err(e) => eprintln!("record perdu : {e}"),
        }
        self.finish(State::Won(before));
    }

    fn finish(&mut self, state: State) {
        self.stop_clock();
        self.state = state;
        self.ended = Some(Instant::now());
        self.finger = None;
        self.save();
    }

    /// L'affiche remplace le terrain.
    fn is_poster(&self) -> bool {
        let admired = self.ended.is_some_and(|ended| ended.elapsed() >= ADMIRE);
        matches!(self.state, State::Won(_)) && admired
    }

    fn touch_field(&mut self, touch: Touch, system: &mut System) {
        let buttons = view::buttons(self.height);
        let before = self.press.current();
        if let Some(button) = self.press.handle(touch, &buttons) {
            self.marking = button == 1;
            self.redraw = true;
        }
        self.redraw |= before != self.press.current();
        let (x, y) = (touch.at.x, touch.at.y);
        match (touch.phase, self.finger) {
            (Phase::Down, None) => {
                if let Some(plot) = view::plot_at(self.field.size, touch.at) {
                    self.finger = Some(Finger {
                        number: touch.finger,
                        from: (x, y),
                        plot,
                        until: Instant::now() + HOLD,
                    });
                    self.redraw = true;
                }
            }
            (Phase::Move, Some(finger)) if finger.number == touch.finger => {
                let (left, top) = finger.from;
                if (x - left).abs().max((y - top).abs()) > SLACK {
                    self.finger = None;
                    self.redraw = true;
                }
            }
            (Phase::Up, Some(finger)) if finger.number == touch.finger => {
                self.finger = None;
                self.act(finger.plot, false, system);
            }
            _ => {}
        }
    }
}

impl Program for App {
    fn header(&self) -> Header {
        let label = match (self.is_running(), self.field.size) {
            _ if self.dialog.is_some() || self.state != State::Playing => None,
            (true, _) => Some("Recommencer"),
            (false, Size::Large) => Some("Plus petit"),
            (false, Size::Small) => Some("Plus grand"),
        };
        Header {
            action: label.map(|label| Action {
                sign: Sign::Word,
                label: label.to_owned(),
            }),
            ..Header::new("Démineur")
        }
    }

    fn touch(&mut self, touch: Touch, system: &mut System) {
        if let Some(dialog) = &mut self.dialog {
            self.redraw = true;
            match dialog.touch(touch) {
                Some(1) => self.start(self.field.size),
                Some(_) => {
                    self.dialog = None;
                    self.since = Some(Instant::now());
                }
                None => {}
            }
        } else if self.state == State::Playing {
            self.touch_field(touch, system);
        } else if self.ended.is_some_and(|ended| {
            let wait = if matches!(self.state, State::Won(_)) {
                ADMIRE + GRACE
            } else {
                GRACE
            };
            ended.elapsed() >= wait
        }) {
            let before = self.press.current();
            if self
                .press
                .handle(touch, &[view::wide(self.height)])
                .is_some()
            {
                self.start(self.field.size);
            }
            self.redraw |= before != self.press.current();
        }
    }

    fn event(&mut self, event: Event, _system: &mut System) {
        match event {
            Event::Action if self.is_running() => {
                self.stop_clock();
                self.finger = None;
                self.dialog = Some(Dialog::new(
                    "Recommencer ?",
                    "La partie en cours sera perdue.",
                    [
                        Answer::new("Annuler"),
                        Answer::new("Recommencer").kind(Kind::Danger),
                    ],
                ));
                self.redraw = true;
            }
            Event::Action => self.start(self.field.size.other()),
            // Le temps s'arrête quand on ne voit plus le terrain.
            Event::Hide | Event::Close => {
                self.stop_clock();
                self.finger = None;
                self.press = Press::default();
                self.save();
            }
            Event::Show if self.is_running() && self.dialog.is_none() => {
                self.since = Some(Instant::now());
            }
            _ => {}
        }
    }

    fn deadline(&self) -> Option<Instant> {
        let now = Instant::now();
        let held = self.finger.map(|finger| finger.until);
        let frame = now + Duration::from_millis(16);
        let wave = self.wave.as_ref().map(|_| frame);
        let poster = self.ended.filter(|_| matches!(self.state, State::Won(_)));
        let poster = poster.and_then(|ended| {
            // L'affiche, puis ses pastilles une à une.
            let last = ended + ADMIRE + poster::ENTRANCE;
            (now < last).then_some(frame.max(ended + ADMIRE).min(last))
        });
        let second = self.since.map(|_| {
            let part = self.played().subsec_nanos();
            now + Duration::from_secs(1).saturating_sub(Duration::from_nanos(part.into()))
        });
        [held, wave, poster, second].into_iter().flatten().min()
    }

    fn tick(&mut self, system: &mut System) {
        let now = Instant::now();
        if let Some(finger) = self.finger.filter(|finger| finger.until <= now) {
            self.finger = None;
            self.act(finger.plot, true, system);
        }
        if let Some((start, wave)) = &self.wave {
            self.redraw = true;
            let far = wave.iter().map(|(_, away)| *away).max().unwrap_or(0);
            if now >= *start + RIPPLE * u32::from(far) {
                self.wave = None;
            }
        }
        let entering = self.ended.is_some_and(|ended| {
            now >= ended + ADMIRE && now <= ended + ADMIRE + poster::ENTRANCE + 2 * RIPPLE
        });
        self.redraw |= entering && matches!(self.state, State::Won(_));
    }

    fn draw(&mut self, canvas: &mut Canvas, full: bool) {
        self.height = canvas.height();
        let seconds = self.played().as_secs();
        let redraw = std::mem::take(&mut self.redraw) || full;
        if !redraw && seconds == self.shown {
            return;
        }
        self.shown = seconds;
        let pressed = self.press.current();
        if self.is_poster() {
            let State::Won(record) = self.state else {
                return;
            };
            let entered = self
                .ended
                .map(|ended| ended.elapsed().saturating_sub(ADMIRE));
            let mines = self.field.size.mines();
            let entered = entered.unwrap_or_default();
            poster::draw(canvas, (seconds, record), mines, entered, pressed.is_some());
            return;
        }
        if redraw {
            let hidden = |plot: usize| {
                let Some((start, wave)) = &self.wave else {
                    return false;
                };
                let away = wave.iter().find(|(index, _)| *index == plot);
                away.is_some_and(|(_, away)| start.elapsed() < RIPPLE * u32::from(*away))
            };
            view::draw(
                canvas,
                &self.field,
                self.state,
                &view::Hands {
                    held: self.finger.map(|finger| finger.plot),
                    pressed,
                    marking: self.marking,
                },
                hidden,
            );
        }
        view::draw_top(canvas, &self.field, self.state, seconds);
        if let Some(dialog) = &mut self.dialog {
            dialog.draw(canvas, redraw);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::{env, io, process, thread};

    use appli::{
        canvas::at,
        theme::{self, Look},
    };

    use super::*;

    const SMALL: &str = "...m.....m.....m.....m.....m...................m";

    struct Bench {
        app: App,
        canvas: Canvas,
    }

    impl Bench {
        fn new(name: &str, game: &str) -> io::Result<Self> {
            let folder = env::temp_dir().join(format!("rustine-demineur-{name}-{}", process::id()));
            fs::create_dir_all(&folder)?;
            fs::write(folder.join(GAME), game)?;
            let mut bench = Self {
                app: App::new(folder),
                canvas: Canvas::new(720, 1384).map_err(io::Error::other)?,
            };
            bench.event(Event::Show);
            bench.app.draw(&mut bench.canvas, true);
            Ok(bench)
        }

        fn touch(&mut self, phase: Phase, (x, y): (f32, f32)) {
            let touch = Touch {
                finger: 0,
                phase,
                at: at(x, y),
            };
            self.app.touch(touch, &mut System::default());
            self.app.draw(&mut self.canvas, false);
        }

        fn tap(&mut self, place: (f32, f32)) {
            self.touch(Phase::Down, place);
            self.touch(Phase::Up, place);
        }

        fn plot(&mut self, index: usize) {
            let center = view::place(self.app.field.size, index).center();
            self.tap((center.x, center.y));
        }

        fn event(&mut self, event: Event) {
            self.app.event(event, &mut System::default());
            self.app.draw(&mut self.canvas, false);
        }

        fn wait(&mut self, time: u64) {
            let end = Instant::now() + Duration::from_millis(time);
            while Instant::now() < end {
                thread::sleep(Duration::from_millis(5));
                self.app.tick(&mut System::default());
                self.app.draw(&mut self.canvas, false);
            }
        }

        fn looks(&self, name: &str) -> io::Result<()> {
            match env::var_os("RUSTINE_CAPTURES") {
                Some(folder) => self
                    .canvas
                    .save(&PathBuf::from(folder).join(format!("demineur-{name}.ppm"))),
                None => Ok(()),
            }
        }
    }

    const DIG: (f32, f32) = (90.0, 652.0);
    const MARK: (f32, f32) = (270.0, 652.0);

    #[test]
    fn a_game_is_played_kept_and_won() -> io::Result<()> {
        let mut bench = Bench::new("gagner", &format!("petit 77\n{SMALL}\n"))?;
        bench.plot(0);
        bench.wait(300);
        bench.tap(MARK);
        for mine in [3, 9, 15, 21, 27] {
            bench.plot(mine);
        }
        bench.tap(DIG);
        assert_eq!(bench.app.field.marks(), 5);
        // Un chiffre déjà ouvert ne change rien ; un appui long retire une pastille, puis la remet.
        let center = view::place(Size::Small, 27).center();
        for marks in [4, 5] {
            bench.touch(Phase::Down, (center.x, center.y));
            bench.wait(450);
            bench.touch(Phase::Up, (center.x, center.y));
            assert_eq!(bench.app.field.marks(), marks);
        }
        bench.looks("petit")?;
        bench.event(Event::Hide);
        let again = App::new(bench.app.folder.clone());
        assert!(again.is_running() && again.field == bench.app.field);
        assert!(again.played >= Duration::from_secs(78));
        for index in [4, 5, 10, 11, 16, 17, 22, 23, 28, 29] {
            bench.plot(index);
        }
        assert_eq!(bench.app.state, State::Won(None));
        bench.looks("propre")?;
        bench.wait(1900);
        assert!(bench.app.is_poster() && bench.app.deadline().is_none());
        bench.looks("gagne")?;
        assert!(!bench.app.folder.join(GAME).exists());
        let again = App::new(bench.app.folder.clone());
        assert_eq!(again.records, bench.app.records);
        assert!(matches!(again.records, [None, Some(78..)]));
        bench.tap(DIG); // « Rejouer »
        assert_eq!(bench.app.field, Field::new(Size::Small));
        fs::remove_dir_all(&bench.app.folder)
    }

    #[test]
    fn a_mine_ends_the_game() -> io::Result<()> {
        let game = "....m..............m................m.....m......m.....m..m....m......m......m..m......m";
        let mut bench = Bench::new("perdre", &format!("grand 108\n{game}\n"))?;
        bench.plot(0);
        bench.wait(300);
        bench.tap(MARK);
        for index in [19, 42, 33] {
            bench.plot(index);
        }
        bench.looks("grand")?;
        bench.event(Event::Action);
        bench.looks("recommencer")?;
        bench.tap(DIG); // « Annuler »
        bench.tap(DIG);
        bench.plot(49);
        assert_eq!(bench.app.state, State::Lost(49));
        bench.wait(700);
        bench.looks("perdu")?;
        bench.canvas.set_look(Look {
            day: true,
            size: theme::Size::Largest,
        });
        bench.app.draw(&mut bench.canvas, true);
        bench.looks("perdu-jour")?;
        bench.tap(DIG); // « Rejouer »
        assert_eq!(
            bench.app.header().action.map(|a| a.label).as_deref(),
            Some("Plus petit")
        );
        bench.looks("nouveau")?;
        fs::remove_dir_all(&bench.app.folder)
    }
}
