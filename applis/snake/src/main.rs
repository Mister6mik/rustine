//! Snake : le serpent mange des pastilles.

mod game;

use std::{fs, path::PathBuf, process::ExitCode, time::Instant};

use appli::{
    canvas::{Canvas, Point, Rect, WIDTH, at},
    dialog::{Answer, Dialog},
    file, icons,
    program::{Action, Activity, Event, Header, Needs, Program, Sign, System},
    text,
    theme::{self, MARGIN},
    widgets::{self, Kind, Phase, Press, TOUCH, Touch},
};
use game::{COLUMNS, Cell, Direction, Game, Outcome, ROWS};

const CELL: f32 = 20.0;
const BOARD: Rect = Rect::new(20.0, 56.0, 320.0, 480.0);
/// Distance à parcourir pour tourner.
const SWIPE: f32 = 12.0;
/// Fichier du record, dans le dossier de l'appli.
const RECORD: &str = "record";
/// Partie en cours, reprise après un arrêt.
const GAME: &str = "partie";
const KEPT: &str = "Ton record est gardé.";

fn main() -> ExitCode {
    let record = fs::read_to_string(RECORD).ok();
    let record = record.and_then(|text| text.trim().parse().ok());
    let mut app = App::new(record.unwrap_or(0));
    let game = fs::read_to_string(GAME).ok();
    if let Some(game) = game.and_then(|text| Game::parse(&text)) {
        (app.game, app.state) = (game, State::Paused);
    }
    appli::run(app)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum State {
    Ready,
    Playing,
    Paused,
    Lost,
}

struct App {
    game: Game,
    /// Où garder la partie en cours.
    file: PathBuf,
    state: State,
    record: u32,
    next_step: Instant,
    /// Doigt qui dirige, et d'où il repart.
    swipe: Option<(usize, Point)>,
    dialog: Option<Dialog>,
    press: Press,
    shown_press: bool,
    button: Rect,
    /// Cases libérées depuis le dernier dessin.
    freed: Vec<Cell>,
    redraw: bool,
    score_changed: bool,
    /// Pas faits depuis le dernier dessin.
    steps: usize,
}

impl App {
    fn new(record: u32) -> Self {
        Self {
            game: Game::new(),
            file: PathBuf::from(GAME),
            state: State::Ready,
            record,
            next_step: Instant::now(),
            swipe: None,
            dialog: None,
            press: Press::default(),
            shown_press: false,
            button: Rect::default(),
            freed: Vec::new(),
            redraw: true,
            score_changed: false,
            steps: 0,
        }
    }

    fn play(&mut self) {
        if self.state == State::Lost {
            self.game = Game::new();
            self.dialog = None;
        }
        self.state = State::Playing;
        self.next_step = Instant::now() + self.game.pace();
        self.redraw = true;
    }

    /// Garde la partie, pour la reprendre même si l'appli est arrêtée.
    fn save(&self) {
        let game = matches!(self.state, State::Playing | State::Paused)
            .then(|| self.game.to_text())
            .flatten();
        let saved = match game {
            Some(game) => file::replace(&self.file, game.as_bytes()),
            None if self.file.exists() => fs::remove_file(&self.file),
            None => Ok(()),
        };
        if let Err(e) = saved {
            eprintln!("partie perdue : {e}");
        }
    }

    fn pause(&mut self) {
        if self.state == State::Playing {
            self.state = State::Paused;
            self.swipe = None;
            self.redraw = true;
        }
    }

    fn lose(&mut self, system: &mut System) {
        system.vibrate(200);
        let score = self.game.score();
        let detail = if score > self.record {
            self.record = score;
            if let Err(e) = fs::write(RECORD, score.to_string()) {
                eprintln!("record perdu : {e}");
            } else {
                system.kept(KEPT);
            }
            "C'est ton nouveau record.".to_owned()
        } else if score == self.record && score > 0 {
            "Tu égales ton record.".to_owned()
        } else {
            format!("Ton record est de {}.", self.record)
        };
        let points = if score > 1 { "points" } else { "point" };
        let verb = if self.game.pill().is_none() {
            "Gagné"
        } else {
            "Perdu"
        };
        let title = format!("{verb}, avec {score} {points}");
        let again = Answer::new("Rejouer").kind(Kind::Main);
        let answers = [Answer::new("Accueil"), again];
        self.dialog = Some(Dialog::new(&title, &detail, answers));
        self.state = State::Lost;
        self.save();
        self.swipe = None;
        self.redraw = true;
    }

    /// Tourne dès que le doigt a assez bougé, sans attendre qu'il se lève.
    fn steer(&mut self, touch: Touch) {
        match (touch.phase, self.swipe) {
            (Phase::Down, None) => self.swipe = Some((touch.finger, touch.at)),
            (Phase::Move, Some((finger, from))) if finger == touch.finger => {
                let (dx, dy) = (touch.at.x - from.x, touch.at.y - from.y);
                if dx.abs().max(dy.abs()) < SWIPE {
                    return;
                }
                self.game
                    .turn(match (dx.abs() > dy.abs(), dx > 0.0, dy > 0.0) {
                        (true, true, _) => Direction::Right,
                        (true, false, _) => Direction::Left,
                        (false, _, true) => Direction::Down,
                        (false, _, false) => Direction::Up,
                    });
                self.swipe = Some((finger, touch.at));
            }
            (Phase::Up, Some((finger, _))) if finger == touch.finger => self.swipe = None,
            _ => {}
        }
    }
}

impl Program for App {
    fn header(&self) -> Header {
        Header {
            action: (self.state == State::Playing).then(|| Action {
                sign: Sign::Pause,
                label: "Pause".to_owned(),
            }),
            ..Header::new("Snake")
        }
    }

    fn touch(&mut self, touch: Touch, system: &mut System) {
        match self.state {
            State::Playing => self.steer(touch),
            State::Ready | State::Paused => {
                if self.press.handle(touch, &[self.button]).is_some() {
                    self.play();
                }
            }
            State::Lost => match self.dialog.as_mut().and_then(|d| d.touch(touch)) {
                Some(1) => self.play(),
                Some(_) => {
                    *self = Self::new(self.record);
                    system.go_home();
                }
                None => {}
            },
        }
    }

    fn event(&mut self, event: Event, system: &mut System) {
        match event {
            Event::Hide | Event::Action => {
                self.pause();
                self.press = Press::default();
                self.save();
            }
            Event::Close => {
                self.state = State::Ready;
                self.save();
            }
            Event::Show if self.record > 0 => system.kept(KEPT),
            Event::Show
            | Event::Back
            | Event::Refused
            | Event::Packages(_)
            | Event::About(_)
            | Event::Snoozed(_)
            | Event::Play(_)
            | Event::Volume(_) => {}
        }
    }

    fn activity(&self) -> Option<Activity> {
        (self.state == State::Paused).then(|| Activity {
            name: "Snake".to_owned(),
            detail: format!("Partie en pause, score {}", self.game.score()),
            loss: "La partie en pause sera perdue.".to_owned(),
        })
    }

    fn needs(&self) -> Needs {
        let playing = self.state == State::Playing;
        Needs {
            whole_screen: playing,
            awake: playing,
            ..Needs::default()
        }
    }

    fn deadline(&self) -> Option<Instant> {
        (self.state == State::Playing).then_some(self.next_step)
    }

    fn tick(&mut self, system: &mut System) {
        let now = Instant::now();
        if self.state != State::Playing || self.next_step > now {
            return;
        }
        match self.game.step() {
            Outcome::Moved(cell) => self.freed.push(cell),
            Outcome::Ate => {
                self.score_changed = true;
                self.save();
            }
            Outcome::Over => {}
        }
        self.steps += 1;
        // Le rythme reste régulier, mais un retard ne se rattrape pas d'un coup.
        let pace = self.game.pace();
        self.next_step = (self.next_step + pace).max(now + pace / 2);
        if self.game.is_over() {
            self.lose(system);
        }
    }

    fn draw(&mut self, canvas: &mut Canvas, full: bool) {
        let full = full || std::mem::take(&mut self.redraw);
        if full {
            canvas.clear(theme::BACKGROUND);
            canvas.rounded(BOARD, theme::RADIUS_SMALL, theme::SURFACE);
        }
        if full || self.score_changed {
            self.draw_score(canvas);
        }
        if full || self.steps > 0 {
            self.draw_snake(canvas, full);
        }
        (self.score_changed, self.steps) = (false, 0);
        self.freed.clear();

        let pressed = self.press.current().is_some();
        match self.state {
            State::Playing if full => {
                let place = at(BOARD.x, BOARD.y + BOARD.h + 16.0);
                let hint = "Glisse le doigt pour tourner.";
                canvas.paragraph(place, text::BODY, theme::TEXT_SOFT, hint, BOARD.w);
            }
            State::Ready | State::Paused if full || pressed != self.shown_press => {
                let top = canvas.height() - MARGIN - TOUCH;
                self.button = Rect::new(MARGIN, top, WIDTH - 2.0 * MARGIN, TOUCH);
                let label = if self.state == State::Ready {
                    "Jouer"
                } else {
                    "Reprendre"
                };
                let icon = Some(icons::PLAY);
                widgets::button(canvas, self.button, Kind::Main, icon, label, pressed);
                self.shown_press = pressed;
            }
            _ => {}
        }
        if let Some(dialog) = &mut self.dialog {
            dialog.draw(canvas, full);
        }
    }
}

impl App {
    fn draw_score(&self, canvas: &mut Canvas) {
        canvas.fill(Rect::new(0.0, 4.0, WIDTH, 40.0), theme::BACKGROUND);
        let middle = 28.0;
        let score = format!("Score {}", self.game.score());
        let top = middle - canvas.line(text::LABEL) / 2.0;
        canvas.text(at(BOARD.x, top), text::LABEL, theme::TEXT, &score);
        let record = format!("Record {}", self.record);
        let width = canvas.measure(text::DETAIL, &record);
        let top = middle - canvas.line(text::DETAIL) / 2.0 + 1.0;
        let place = at(BOARD.x + BOARD.w - width, top);
        canvas.text(place, text::DETAIL, theme::TEXT_SOFT, &record);
    }

    /// Dessine tout le serpent, ou seulement ses deux bouts.
    fn draw_snake(&self, canvas: &mut Canvas, full: bool) {
        let snake = self.game.snake();
        let color = if self.state == State::Lost {
            theme::TEXT_SOFT
        } else {
            theme::TEXT
        };
        // La case de la nouvelle queue est refaite aussi, pour que son bout soit rond.
        for cell in self.freed.iter().chain(snake.back()) {
            let center = place(*cell);
            let corner = at(center.x - CELL / 2.0, center.y - CELL / 2.0);
            canvas.fill(Rect::new(corner.x, corner.y, CELL, CELL), theme::SURFACE);
        }
        let parts = snake.iter().zip(snake.iter().skip(1)).enumerate();
        for (index, (a, b)) in parts {
            // Au milieu, rien n'a bougé.
            if full || index < self.steps || index + 2 == snake.len() {
                canvas.stroke(&[place(*a), place(*b)], 16.0, color);
            }
        }
        if let Some(head) = snake.front() {
            canvas.disc(place(*head), 3.0, theme::BACKGROUND);
        }
        if let Some(pill) = self.game.pill()
            && (full || self.score_changed)
        {
            canvas.disc(place(pill), 8.0, theme::PATCH);
        }
    }
}

/// Centre d'une case à l'écran.
fn place((x, y): Cell) -> Point {
    at(
        BOARD.x + CELL * (f32::from(x) + 0.5),
        BOARD.y + CELL * (f32::from(y) + 0.5),
    )
}

/// Les cases remplissent exactement le plateau.
const _: () = assert!(COLUMNS == 16 && ROWS == 24);

#[cfg(test)]
mod tests {
    use std::{env, path::PathBuf, time::Duration};

    use super::*;

    fn capture(canvas: &Canvas, name: &str) {
        if let Some(folder) = env::var_os("RUSTINE_CAPTURES") {
            let path = PathBuf::from(folder).join(format!("snake-{name}.ppm"));
            assert!(canvas.save(&path).is_ok());
        }
    }

    fn step(app: &mut App) {
        app.next_step = Instant::now()
            .checked_sub(Duration::from_millis(1))
            .unwrap_or_else(Instant::now);
        app.tick(&mut System::default());
    }

    #[test]
    fn partial_drawing_matches_a_full_one() -> Result<(), &'static str> {
        let (mut canvas, mut fresh) = (Canvas::new(720, 1384)?, Canvas::new(720, 1384)?);
        let mut app = App::new(1000);
        app.file = env::temp_dir().join(format!("rustine-snake-{}", std::process::id()));
        app.draw(&mut canvas, true);
        capture(&canvas, "pret");
        app.play();
        app.draw(&mut canvas, false);
        for turn in [
            Direction::Up,
            Direction::Left,
            Direction::Down,
            Direction::Right,
            Direction::Up,
        ] {
            app.game.turn(turn);
            for _ in 0..3 {
                step(&mut app);
            }
            app.draw(&mut canvas, false);
        }
        assert_eq!(app.state, State::Playing);
        capture(&canvas, "jeu");
        app.draw(&mut fresh, true);
        for cell in (0..ROWS).flat_map(|y| (0..COLUMNS).map(move |x| (x, y))) {
            let center = place(cell);
            for (dx, dy) in [(0.0, 0.0), (7.0, 7.0), (-9.5, 0.0), (0.0, 9.0), (5.0, -6.0)] {
                let (x, y) = (center.x + dx, center.y + dy);
                // Un bord dessiné deux fois est un peu plus net.
                let colors = canvas.pixel(x, y).zip(fresh.pixel(x, y));
                let close =
                    colors.is_some_and(|(a, b)| a.iter().zip(b).all(|(a, b)| a.abs_diff(b) < 64));
                assert!(close, "{cell:?} {dx} {dy} : {colors:?}");
            }
        }
        for _ in 0..30 {
            step(&mut app);
        }
        app.draw(&mut canvas, false);
        assert_eq!(app.state, State::Lost);
        capture(&canvas, "perdu");
        Ok(())
    }

    #[test]
    fn a_swipe_turns_and_hiding_pauses() {
        let mut app = App::new(0);
        app.file = env::temp_dir().join(format!("rustine-pause-{}", std::process::id()));
        app.play();
        let touch = |phase, x, y| Touch {
            finger: 0,
            phase,
            at: at(x, y),
        };
        let system = &mut System::default();
        app.touch(touch(Phase::Down, 100.0, 100.0), system);
        app.touch(touch(Phase::Move, 103.0, 88.0), system);
        step(&mut app);
        assert_eq!(app.game.snake().front(), Some(&(7, 10)));
        assert!(app.header().action.is_some());
        app.event(Event::Hide, system);
        assert_eq!((app.state, app.deadline()), (State::Paused, None));
        assert!(app.activity().is_some());
        let kept = fs::read_to_string(&app.file).ok();
        assert_eq!(kept, app.game.to_text());
        app.event(Event::Close, system);
        assert!(!app.file.exists());
    }
}
