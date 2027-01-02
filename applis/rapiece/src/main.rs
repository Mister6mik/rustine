//! Rapièce : des pièces de tissu tombent, on recoud l'étoffe rang par rang.

mod board;
mod game;

use std::{
    fs,
    path::PathBuf,
    process::ExitCode,
    time::{Duration, Instant},
};

use appli::{
    canvas::{Canvas, Point, Rect, WIDTH, at},
    file,
    icons::{self, Icon},
    program::{Action, Activity, Event, Header, Needs, Program, Sign, System},
    text::{self, Style},
    theme::{self, MARGIN},
    widgets::{self, Kind, Phase, Press, TOUCH, Touch},
};
use board::{BOARD, CELL, INK, Tiles};
use game::{Game, Landing};

/// Fichier du record, dans le dossier de l'appli.
const RECORD: &str = "record";
/// Partie en cours, reprise après un arrêt.
const GAME: &str = "partie";
const KEPT: &str = "Ton record est gardé.";

/// Côté des quatre boutons du jeu.
const KEY: f32 = 64.0;
/// Attente avant qu'un bouton tenu recommence, puis entre deux pas.
const HOLD: Duration = Duration::from_millis(260);
const AGAIN: Duration = Duration::from_millis(70);
/// Distance à parcourir vers le bas pour poser la pièce.
const DROP: f32 = 48.0;
/// Au-delà, un doigt glisse, et ne fait plus tourner la pièce.
const SWIPE: f32 = 12.0;
/// Temps laissé pour voir les rangs recousus.
const MEND: Duration = Duration::from_millis(260);
/// Durée d'un mot à la place du record.
const WORD: Duration = Duration::from_millis(1400);
/// Les touchers du jeu ne doivent pas relancer une partie juste finie.
const GRACE: Duration = Duration::from_millis(700);

const NUMBER: Style = Style {
    spacing: -0.04,
    ..text::HOUR.exactly(112.0 / 88.0)
};

fn main() -> ExitCode {
    let record = fs::read_to_string(RECORD).ok();
    let record = record.and_then(|text| text.trim().parse().ok());
    let mut app = App::new(record.unwrap_or(0));
    app.resume();
    appli::run(app)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum State {
    Ready,
    Playing,
    Paused,
    Lost { record: bool, at: Instant },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Key {
    Left,
    Turn,
    Drop,
    Right,
}

impl Key {
    const ALL: [Self; 4] = [Self::Left, Self::Turn, Self::Drop, Self::Right];

    fn icon(self) -> Icon {
        match self {
            Self::Left => icons::BACK,
            Self::Turn => icons::REBOOT,
            Self::Drop => icons::DOWN,
            Self::Right => icons::OPEN,
        }
    }
}

/// Ce que fait le doigt posé.
#[derive(Clone, Copy, Debug)]
enum Hold {
    /// Il tient un bouton, qui recommence à ce moment.
    Key(Key, Option<Instant>),
    /// Il glisse, et repart de ce point.
    Swipe { from: Point, moved: bool },
    /// Il a déjà posé une pièce : il doit se lever.
    Spent,
}

struct App {
    game: Game,
    /// Où garder la partie en cours et le record.
    files: [PathBuf; 2],
    state: State,
    record: u32,
    /// Temps de jeu, sans compter la partie depuis `since`.
    played: Duration,
    since: Instant,
    next_fall: Instant,
    /// Moment où les rangs recousus s'en vont.
    mending: Option<Instant>,
    /// Doigt posé, et ce qu'il fait.
    hold: Option<(usize, Hold)>,
    /// Ce que la dernière pièce a rapporté.
    word: Option<(String, Instant)>,
    press: Press,
    /// Ce qui est à l'écran : les cases, et le haut et le bas.
    shown: Option<(Tiles, Around)>,
    redraw: bool,
    /// Hauteur de la toile, connue au premier dessin.
    height: f32,
}

/// Ce qui entoure la grille.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Around {
    score: u32,
    word: Option<String>,
    key: Option<Key>,
    pressed: bool,
}

impl App {
    fn new(record: u32) -> Self {
        let now = Instant::now();
        Self {
            game: Game::new(),
            files: [GAME, RECORD].map(PathBuf::from),
            state: State::Ready,
            record,
            played: Duration::ZERO,
            since: now,
            next_fall: now,
            mending: None,
            hold: None,
            word: None,
            press: Press::default(),
            shown: None,
            redraw: true,
            height: 692.0,
        }
    }

    /// Reprend la partie gardée, s'il y en a une.
    fn resume(&mut self) {
        let [file, _] = &self.files;
        let text = fs::read_to_string(file).ok();
        let kept = text.as_deref().and_then(|text| {
            let (seconds, game) = text.split_once('\n')?;
            let played: u32 = seconds.parse().ok()?;
            Some((played, Game::parse(game)?))
        });
        if let Some((played, game)) = kept {
            (self.game, self.state) = (game, State::Paused);
            self.played = Duration::from_secs(played.into());
        }
    }

    fn play(&mut self) {
        if matches!(self.state, State::Lost { .. }) {
            self.game = Game::new();
            self.played = Duration::ZERO;
        }
        let now = Instant::now();
        self.state = State::Playing;
        self.since = now;
        self.next_fall = now + self.game.pace();
        (self.hold, self.word, self.press) = (None, None, Press::default());
        self.redraw = true;
    }

    /// Garde la partie, pour la reprendre même si l'appli est arrêtée.
    fn save(&self) {
        let [file, _] = &self.files;
        let game = matches!(self.state, State::Playing | State::Paused)
            .then(|| self.game.to_text())
            .flatten();
        let saved = match game {
            Some(game) => {
                let text = format!("{}\n{game}", self.played().as_secs());
                file::replace(file, text.as_bytes())
            }
            None if file.exists() => fs::remove_file(file),
            None => Ok(()),
        };
        if let Err(e) = saved {
            eprintln!("partie perdue : {e}");
        }
    }

    fn played(&self) -> Duration {
        if self.state == State::Playing {
            self.played + self.since.elapsed()
        } else {
            self.played
        }
    }

    fn pause(&mut self) {
        if self.state == State::Playing {
            self.mend();
            self.played = self.played();
            self.state = State::Paused;
            (self.hold, self.word) = (None, None);
            self.redraw = true;
        }
    }

    fn lose(&mut self, system: &mut System) {
        system.vibrate(200);
        self.played = self.played();
        let score = self.game.score();
        let record = score > self.record;
        if record {
            self.record = score;
            let [_, file] = &self.files;
            if let Err(e) = file::replace(file, score.to_string().as_bytes()) {
                eprintln!("record perdu : {e}");
            } else {
                system.kept(KEPT);
            }
        }
        let at = Instant::now();
        self.state = State::Lost { record, at };
        self.save();
        (self.hold, self.press) = (None, Press::default());
        self.redraw = true;
    }

    /// Retire les rangs recousus, s'il y en a, et reprend la chute.
    fn mend(&mut self) {
        if self.mending.take().is_some() {
            self.game.mend();
            self.next_fall = Instant::now() + self.game.pace();
        }
    }

    fn landed(&mut self, landing: Landing, system: &mut System) {
        let now = Instant::now();
        let Landing { points, sewn, rows } = landing;
        let points = figures(points);
        let word = match (rows, sewn) {
            (0, false) => None,
            (0, true) => Some(format!("Cousu ! +{points}")),
            (1, false) => Some(format!("1 rang, +{points}")),
            (_, false) => Some(format!("{rows} rangs, +{points}")),
            (1, true) => Some(format!("Cousu, 1 rang, +{points}")),
            (_, true) => Some(format!("Cousu, {rows} rangs, +{points}")),
        };
        if word.is_some() {
            system.vibrate(if rows > 0 { 40 } else { 15 });
            self.word = word.map(|word| (word, now + WORD));
        }
        if self.game.is_over() {
            self.lose(system);
        } else if rows > 0 {
            self.mending = Some(now + MEND);
        } else {
            self.next_fall = now + self.game.pace();
        }
    }

    fn act(&mut self, key: Key, system: &mut System) {
        let resting = |game: &Game| game.landing().as_ref() == game.piece();
        let rested = resting(&self.game);
        let moved = match key {
            Key::Left => self.game.slide(false),
            Key::Right => self.game.slide(true),
            Key::Turn => self.game.turn(),
            Key::Drop => {
                if let Some(landing) = self.game.put() {
                    self.landed(landing, system);
                }
                return;
            }
        };
        // Une pièce qui vient de toucher le fond laisse le temps de la glisser encore.
        if moved && !rested && resting(&self.game) {
            let rest = Instant::now() + self.game.pace();
            self.next_fall = self.next_fall.max(rest);
        }
    }

    /// Les boutons agissent dès que le doigt se pose. Ailleurs, il guide la pièce.
    fn steer(&mut self, touch: Touch, system: &mut System) {
        let Touch { finger, phase, at } = touch;
        if phase == Phase::Down {
            let keys = keys(self.height);
            let key = keys.iter().zip(Key::ALL);
            let key = key
                .filter(|(place, _)| place.contains(at))
                .map(|(_, key)| key)
                .next();
            let hold = match key {
                Some(key) => {
                    let repeats = matches!(key, Key::Left | Key::Right);
                    Hold::Key(key, repeats.then(|| Instant::now() + HOLD))
                }
                None if self.hold.is_some() => return,
                None => Hold::Swipe {
                    from: at,
                    moved: false,
                },
            };
            self.hold = Some((finger, hold));
            if let Some(key) = key {
                self.act(key, system);
            }
            return;
        }
        let Some((_, hold)) = self.hold.filter(|(holder, _)| *holder == finger) else {
            return;
        };
        if phase == Phase::Up {
            self.hold = None;
            if let Hold::Swipe { moved: false, .. } = hold {
                self.act(Key::Turn, system);
            }
            return;
        }
        let Hold::Swipe { from, moved } = hold else {
            return;
        };
        let (dx, dy) = (at.x - from.x, at.y - from.y);
        if dy > DROP && dy > 1.5 * dx.abs() {
            self.hold = Some((finger, Hold::Spent));
            self.act(Key::Drop, system);
            return;
        }
        let mut from = from;
        // La pièce suit le doigt, d'une case à l'autre.
        while (at.x - from.x).abs() >= CELL * 0.8 {
            let right = at.x > from.x;
            let step = if right { CELL } else { -CELL };
            from = Point {
                x: from.x + step,
                y: at.y,
            };
            self.act(if right { Key::Right } else { Key::Left }, system);
        }
        let moved = moved || dx.abs().max(dy.abs()) > SWIPE;
        self.hold = Some((finger, Hold::Swipe { from, moved }));
    }
}

impl Program for App {
    fn header(&self) -> Header {
        Header {
            action: (self.state == State::Playing).then(|| Action {
                sign: Sign::Pause,
                label: "Pause".to_owned(),
            }),
            ..Header::new("Rapièce")
        }
    }

    fn touch(&mut self, touch: Touch, system: &mut System) {
        match self.state {
            State::Playing => self.steer(touch, system),
            State::Lost { at, .. } if at.elapsed() < GRACE => {}
            _ => {
                if self.press.handle(touch, &[wide(self.height)]).is_some() {
                    self.play();
                }
            }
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
            name: "Rapièce".to_owned(),
            detail: format!("Partie en pause, score {}", figures(self.game.score())),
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
        if self.state != State::Playing {
            return None;
        }
        let again = match self.hold {
            Some((_, Hold::Key(_, again))) => again,
            _ => None,
        };
        let word = self.word.as_ref().map(|(_, until)| *until);
        let fall = self.mending.unwrap_or(self.next_fall);
        [Some(fall), again, word].into_iter().flatten().min()
    }

    fn tick(&mut self, system: &mut System) {
        let now = Instant::now();
        if self.state != State::Playing {
            return;
        }
        if self.word.as_ref().is_some_and(|(_, until)| *until <= now) {
            self.word = None;
        }
        if let Some((_, Hold::Key(key, Some(again)))) = &mut self.hold
            && *again <= now
        {
            *again = now + AGAIN;
            let key = *key;
            self.act(key, system);
        }
        if let Some(until) = self.mending {
            if until <= now {
                self.mend();
                if self.game.is_over() {
                    self.lose(system);
                } else {
                    self.save();
                }
            }
        } else if self.next_fall <= now {
            if let Some(landing) = self.game.fall() {
                self.landed(landing, system);
            } else {
                // Le rythme reste régulier, mais un retard ne se rattrape pas d'un coup.
                let pace = self.game.pace();
                self.next_fall = (self.next_fall + pace).max(now + pace / 2);
            }
        }
    }

    fn draw(&mut self, canvas: &mut Canvas, full: bool) {
        let mut full = full || std::mem::take(&mut self.redraw);
        self.height = canvas.height();
        let around = Around {
            score: self.game.score(),
            word: self.word.as_ref().map(|(word, _)| word.clone()),
            key: match self.hold {
                Some((_, Hold::Key(key, _))) => Some(key),
                _ => None,
            },
            pressed: self.press.current().is_some(),
        };
        let tiles = board::tiles(&self.game, self.state == State::Playing);
        let (shown, was) = self.shown.take().unzip();
        full |= shown.is_none();
        if full {
            canvas.clear(theme::BACKGROUND);
        }
        if let State::Lost { record, .. } = self.state {
            if full || was.as_ref() != Some(&around) {
                self.draw_end(canvas, record, around.pressed);
            }
            self.shown = Some((tiles, around));
            return;
        }

        let changed = |part: fn(&Around) -> (u32, &Option<String>)| {
            full || was.as_ref().map(part) != Some(part(&around))
        };
        if changed(|around| (around.score, &around.word)) {
            self.draw_score(canvas, around.word.as_deref());
        }
        if self.state == State::Ready {
            if full {
                draw_rules(canvas);
            }
        } else {
            let before = shown.filter(|_| !full);
            let before = before.iter().flat_map(board::places).map(|(_, tile)| tile);
            let mut before = before.map(Some).chain(std::iter::repeat(None));
            for (corner, tile) in board::places(&tiles) {
                if before.next().flatten() != Some(tile) {
                    board::draw(canvas, corner, tile);
                }
            }
        }
        let keys = |around: &Around| (around.key, around.pressed);
        if full || was.as_ref().map(keys) != Some(keys(&around)) {
            self.draw_buttons(canvas, &around);
        }
        self.shown = Some((tiles, around));
    }
}

impl App {
    fn draw_score(&self, canvas: &mut Canvas, word: Option<&str>) {
        canvas.fill(Rect::new(0.0, 0.0, WIDTH, BOARD.y), theme::BACKGROUND);
        let middle = 16.0;
        let score = figures(self.game.score());
        let top = middle - canvas.line(text::TITLE) / 2.0;
        let width = canvas.text(at(BOARD.x, top), text::TITLE, theme::TEXT, &score);
        let (words, color) = match word {
            Some(word) => (word.to_owned(), theme::TEXT),
            None if self.record == 0 => return,
            None => (format!("Record {}", figures(self.record)), theme::TEXT_SOFT),
        };
        let style = canvas.fitted(text::BODY, &words, BOARD.w - width - 12.0);
        let long = canvas.measure(style, &words);
        let top = middle - style.line / 2.0 + 2.0;
        let place = at(BOARD.x + BOARD.w - long, top);
        canvas.text(place, style, color, &words);
    }

    fn draw_buttons(&self, canvas: &mut Canvas, around: &Around) {
        if self.state != State::Playing {
            let label = if self.state == State::Ready {
                "Jouer"
            } else {
                "Reprendre"
            };
            let (place, icon) = (wide(canvas.height()), Some(icons::PLAY));
            widgets::button(canvas, place, Kind::Main, icon, label, around.pressed);
            return;
        }
        for (place, key) in keys(canvas.height()).into_iter().zip(Key::ALL) {
            let pressed = around.key == Some(key);
            widgets::button(canvas, place, Kind::Secondary, None, "", pressed);
            let center = place.center();
            let color = if pressed {
                theme::BACKGROUND
            } else {
                theme::TEXT
            };
            let corner = at(center.x - 14.0, center.y - 14.0);
            icons::draw(canvas, &key.icon(), corner, 28.0, color);
        }
    }

    /// La fin est une affiche, bleue pour un record.
    fn draw_end(&self, canvas: &mut Canvas, record: bool, pressed: bool) {
        let paper = if record { board::BLUE } else { board::LINEN };
        let height = canvas.height();
        canvas.fill(Rect::new(0.0, 0.0, WIDTH, height), paper);
        let room = WIDTH - 2.0 * MARGIN;
        let score = figures(self.game.score());
        let title = if record {
            "Nouveau record"
        } else {
            "Partie finie"
        };
        let button = wide(height);
        let mut lines = vec![feat(self.game.rows(), self.played)];
        if !record {
            lines.push(format!("Ton record est de {}.", figures(self.record)));
        }
        let number = canvas.fitted(NUMBER, &score, room);
        let titled = canvas.fitted(text::TITLE, title, room);
        let wrapped: Vec<_> = lines
            .iter()
            .flat_map(|line| canvas.wrap(text::LABEL, line, room))
            .collect();
        let line = canvas.line(text::LABEL);
        let rows = u8::try_from(wrapped.len()).unwrap_or(u8::MAX);
        let tall = titled.line + number.line + 8.0 + line * f32::from(rows);
        let mut y = ((button.y - tall) / 2.0).max(MARGIN);
        canvas.text(at(MARGIN, y), titled, INK, title);
        y += titled.line;
        canvas.text(at(MARGIN - 4.0, y), number, INK, &score);
        y += number.line + 8.0;
        for words in wrapped {
            canvas.text(at(MARGIN, y), text::LABEL, INK, &words);
            y += line;
        }
        canvas.rounded(button, theme::RADIUS, INK);
        let ink = if pressed {
            canvas.rounded(button.inset(2.0), theme::RADIUS - 2.0, paper);
            INK
        } else {
            board::LINEN
        };
        canvas.centered(button, text::LABEL, ink, "Rejouer");
    }
}

/// La règle qui n'existe qu'ici, montrée avant la première partie.
fn draw_rules(canvas: &mut Canvas) {
    let room = BOARD.w;
    let mut y = BOARD.y + 24.0;
    let steps = std::iter::successors(Some(0.0), |place| Some(place + CELL));
    for (row, top) in board::example().iter().zip(steps.clone()) {
        for (tile, left) in row.iter().zip(steps.clone()) {
            if !matches!(tile, board::Tile::Free { .. }) {
                board::draw(canvas, (BOARD.x + left, y + top), *tile);
            }
        }
    }
    y += 2.0 * CELL + 24.0;
    for rule in [
        "La pastille coud deux pièces de la même couleur : ça compte double.",
        "Un rang plein est recousu, et s'en va.",
        "Glisse pour déplacer, touche pour tourner, glisse vers le bas pour poser.",
    ] {
        let place = at(BOARD.x, y);
        y += canvas.paragraph(place, text::BODY, theme::TEXT, rule, room) + 16.0;
    }
}

/// Places des quatre boutons du jeu.
fn keys(height: f32) -> [Rect; 4] {
    let width = (WIDTH - 2.0 * MARGIN - 3.0 * 12.0) / 4.0;
    [0.0, 1.0, 2.0, 3.0].map(|index| {
        let x = MARGIN + index * (width + 12.0);
        Rect::new(x, height - MARGIN - KEY, width, KEY)
    })
}

/// Place du bouton unique, hors du jeu.
fn wide(height: f32) -> Rect {
    Rect::new(MARGIN, height - MARGIN - TOUCH, WIDTH - 2.0 * MARGIN, TOUCH)
}

/// Un nombre, avec une espace insécable entre les milliers : « 12 480 ».
fn figures(number: u32) -> String {
    let digits = number.to_string();
    let mut text = String::new();
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            text.push('\u{a0}');
        }
        text.push(digit);
    }
    text
}

/// « 32 rangs recousus, en 6 minutes. »
fn feat(rows: u32, played: Duration) -> String {
    let rows = match rows {
        0 => "Aucun rang recousu".to_owned(),
        1 => "1 rang recousu".to_owned(),
        _ => format!("{rows} rangs recousus"),
    };
    match played.as_secs() / 60 {
        0 => format!("{rows}, en moins d'une minute."),
        1 => format!("{rows}, en 1 minute."),
        minutes => format!("{rows}, en {minutes} minutes."),
    }
}

/// Les cases remplissent exactement la grille.
const _: () = assert!(game::COLUMNS == 8 && game::ROWS == 13);

#[cfg(test)]
mod tests {
    use std::env;

    use appli::theme::{Look, Size};

    use super::*;

    fn capture(canvas: &Canvas, name: &str) {
        if let Some(folder) = env::var_os("RUSTINE_CAPTURES") {
            let path = PathBuf::from(folder).join(format!("rapiece-{name}.ppm"));
            assert!(canvas.save(&path).is_ok());
        }
    }

    fn app(name: &str) -> App {
        let mut app = App::new(3480);
        app.files = ["partie", "record"].map(|file| {
            env::temp_dir().join(format!("rapiece-{}-{name}-{file}", std::process::id()))
        });
        app
    }

    fn touch(phase: Phase, x: f32, y: f32) -> Touch {
        Touch {
            finger: 0,
            phase,
            at: at(x, y),
        }
    }

    fn column(app: &App) -> Option<i8> {
        app.game.piece()?.cells().map(|(x, _)| x).min()
    }

    fn past() -> Instant {
        let past = Instant::now().checked_sub(Duration::from_millis(5));
        past.unwrap_or_else(Instant::now)
    }

    /// Joue des pièces comme un joueur prudent.
    fn advance(app: &mut App, pieces: usize) {
        for _ in 0..pieces {
            app.next_fall = Instant::now() + Duration::from_secs(60);
            game::aim(&mut app.game);
            app.act(Key::Drop, &mut System::default());
            app.mend();
        }
    }

    #[test]
    fn partial_drawing_matches_a_full_one() -> Result<(), &'static str> {
        let (mut canvas, mut fresh) = (Canvas::new(720, 1384)?, Canvas::new(720, 1384)?);
        let mut app = app("dessin");
        app.game = Game::seeded(21);
        app.draw(&mut canvas, true);
        capture(&canvas, "regle");
        app.play();
        app.played = Duration::from_secs(380);
        advance(&mut app, 24);
        app.draw(&mut canvas, false);
        for key in [Key::Left, Key::Turn, Key::Right, Key::Drop, Key::Turn] {
            app.act(key, &mut System::default());
            app.game.fall();
            app.draw(&mut canvas, false);
        }
        for _ in 0..3 {
            app.game.fall();
        }
        app.word = None;
        app.draw(&mut canvas, false);
        capture(&canvas, "jeu");
        app.draw(&mut fresh, true);
        for y in (0..1384_u16).step_by(3) {
            for x in (0..720_u16).step_by(3) {
                let (x, y) = (f32::from(x) / 2.0, f32::from(y) / 2.0);
                assert_eq!(canvas.pixel(x, y), fresh.pixel(x, y), "{x} {y}");
            }
        }

        let day = Look {
            day: true,
            size: Size::Largest,
        };
        fresh.set_look(day);
        app.draw(&mut fresh, true);
        capture(&fresh, "jeu-jour");
        app.pause();
        app.draw(&mut fresh, true);
        capture(&fresh, "pause-jour");
        app.state = State::Ready;
        app.draw(&mut fresh, true);
        capture(&fresh, "regle-jour");

        app.state = State::Playing;
        while app.game.full_rows().next().is_none() && !app.game.is_over() {
            game::aim(&mut app.game);
            app.act(Key::Drop, &mut System::default());
        }
        app.draw(&mut canvas, true);
        capture(&canvas, "couture");
        app.mend();
        app.lose(&mut System::default());
        app.draw(&mut canvas, false);
        capture(&canvas, "fin");
        app.state = State::Lost {
            record: true,
            at: Instant::now(),
        };
        app.draw(&mut canvas, true);
        capture(&canvas, "record");
        Ok(())
    }

    #[test]
    fn a_finger_slides_turns_and_drops() {
        let mut app = app("doigt");
        let system = &mut System::default();
        app.play();
        let start = column(&app);
        app.touch(touch(Phase::Down, 180.0, 300.0), system);
        app.touch(touch(Phase::Move, 140.0, 302.0), system);
        assert_eq!(column(&app), start.map(|x| x - 1));
        app.touch(touch(Phase::Up, 140.0, 302.0), system);
        let before = app.game.piece().cloned();
        app.touch(touch(Phase::Down, 180.0, 300.0), system);
        app.touch(touch(Phase::Up, 181.0, 300.0), system);
        assert_ne!(app.game.piece().cloned(), before, "tournée");
        app.touch(touch(Phase::Down, 180.0, 300.0), system);
        app.touch(touch(Phase::Move, 184.0, 360.0), system);
        assert_eq!(app.game.score(), 5);
        // Le même geste ne pose pas deux pièces.
        app.touch(touch(Phase::Move, 184.0, 460.0), system);
        app.touch(touch(Phase::Up, 184.0, 460.0), system);
        assert_eq!(app.game.score(), 5);
    }

    #[test]
    fn a_held_button_repeats() {
        let mut app = app("bouton");
        let system = &mut System::default();
        app.play();
        let [left, ..] = keys(692.0);
        let start = column(&app);
        let Point { x, y } = left.center();
        app.touch(touch(Phase::Down, x, y), system);
        assert_eq!(column(&app), start.map(|x| x - 1));
        app.tick(system);
        assert_eq!(column(&app), start.map(|x| x - 1));
        app.hold = Some((0, Hold::Key(Key::Left, Some(past()))));
        app.tick(system);
        assert_eq!(column(&app), start.map(|x| x - 2));
        app.touch(touch(Phase::Up, x, y), system);
        assert!(app.hold.is_none());
    }

    #[test]
    fn a_stopped_game_comes_back_and_a_lost_one_does_not() {
        let mut app = app("arret");
        let system = &mut System::default();
        app.play();
        app.played = Duration::from_secs(75);
        advance(&mut app, 4);
        app.event(Event::Hide, system);
        assert_eq!((app.state, app.deadline()), (State::Paused, None));
        assert!(app.activity().is_some());
        let mut again = App::new(0);
        again.files.clone_from(&app.files);
        again.resume();
        assert_eq!(again.state, State::Paused);
        assert_eq!(again.played.as_secs(), 75);
        assert_eq!(again.game.to_text(), app.game.to_text());

        again.play();
        while again.state == State::Playing {
            again.act(Key::Drop, system);
            again.mend();
        }
        let [game, record] = again.files.clone();
        assert!(!game.exists());
        let kept = fs::read_to_string(&record).ok();
        assert_eq!(kept, Some(again.game.score().to_string()));
        // Un doigt encore sur les boutons ne relance pas une partie.
        let place = wide(692.0).center();
        for phase in [Phase::Down, Phase::Up] {
            again.touch(touch(phase, place.x, place.y), system);
        }
        assert!(matches!(again.state, State::Lost { record: true, .. }));
        assert!(fs::remove_file(record).is_ok());
    }

    #[test]
    fn numbers_and_words_read_well() {
        let found = [0, 999, 1000, 12_480, 1_000_000].map(figures);
        let nice = [
            "0",
            "999",
            "1\u{a0}000",
            "12\u{a0}480",
            "1\u{a0}000\u{a0}000",
        ];
        assert_eq!(found, nice);
        let time = Duration::from_secs;
        assert_eq!(
            feat(0, time(59)),
            "Aucun rang recousu, en moins d'une minute."
        );
        assert_eq!(feat(1, time(60)), "1 rang recousu, en 1 minute.");
        assert_eq!(feat(32, time(380)), "32 rangs recousus, en 6 minutes.");
    }
}
