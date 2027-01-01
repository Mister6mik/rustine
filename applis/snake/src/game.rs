//! Les règles du jeu, sans dessin.

use std::{
    collections::VecDeque,
    hash::{BuildHasher, Hasher, RandomState},
    time::Duration,
};

pub const COLUMNS: i8 = 16;
pub const ROWS: i8 = 24;

/// Une case : colonne et rangée.
pub type Cell = (i8, i8);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Direction {
    Up,
    Down,
    Left,
    Right,
}

impl Direction {
    fn step(self, (x, y): Cell) -> Cell {
        match self {
            Self::Up => (x, y - 1),
            Self::Down => (x, y + 1),
            Self::Left => (x - 1, y),
            Self::Right => (x + 1, y),
        }
    }

    fn is_horizontal(self) -> bool {
        matches!(self, Self::Left | Self::Right)
    }
}

/// Ce qui s'est passé pendant un pas.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// Le serpent avance, et libère cette case.
    Moved(Cell),
    /// Il a mangé la pastille.
    Ate,
    /// La partie est finie.
    Over,
}

#[derive(Debug)]
pub struct Game {
    /// De la tête à la queue.
    snake: VecDeque<Cell>,
    direction: Direction,
    /// Virages demandés, pas encore faits.
    turns: VecDeque<Direction>,
    /// `None` si le plateau est plein.
    pill: Option<Cell>,
    score: u32,
    over: bool,
}

impl Game {
    pub fn new() -> Self {
        Self {
            snake: [(7, 11), (8, 11), (9, 11)].into(),
            direction: Direction::Left,
            turns: VecDeque::new(),
            pill: Some((4, 5)),
            score: 0,
            over: false,
        }
    }

    /// Écrit la partie sur une ligne : direction, score, pastille, puis le serpent.
    pub fn to_text(&self) -> Option<String> {
        let (x, y) = self.pill?;
        let direction = match self.direction {
            Direction::Up => 'h',
            Direction::Down => 'b',
            Direction::Left => 'g',
            Direction::Right => 'd',
        };
        let snake: Vec<_> = self.snake.iter().map(|(x, y)| format!("{x},{y}")).collect();
        let (score, snake) = (self.score, snake.join(" "));
        Some(format!("{direction} {score} {x},{y} {snake}"))
    }

    /// Relit une partie. `None` si elle ne respecte pas les règles.
    pub fn parse(text: &str) -> Option<Self> {
        let cell = |text: &str| {
            let (x, y) = text.split_once(',')?;
            let cell: Cell = (x.parse().ok()?, y.parse().ok()?);
            let inside = (0..COLUMNS).contains(&cell.0) && (0..ROWS).contains(&cell.1);
            inside.then_some(cell)
        };
        let mut words = text.split_whitespace();
        let direction = match words.next()? {
            "h" => Direction::Up,
            "b" => Direction::Down,
            "g" => Direction::Left,
            "d" => Direction::Right,
            _ => return None,
        };
        let score = words.next()?.parse().ok()?;
        let pill = cell(words.next()?)?;
        let snake: VecDeque<Cell> = words.map(cell).collect::<Option<_>>()?;
        let touching = |(a, b): (&Cell, &Cell)| a.0.abs_diff(b.0) + a.1.abs_diff(b.1) == 1;
        let whole = snake.iter().zip(snake.iter().skip(1)).all(touching);
        let length = snake.len();
        (whole && length >= 3 && !snake.contains(&pill)).then_some(Self {
            snake,
            direction,
            turns: VecDeque::new(),
            pill: Some(pill),
            score,
            over: false,
        })
    }

    pub fn snake(&self) -> &VecDeque<Cell> {
        &self.snake
    }

    pub fn pill(&self) -> Option<Cell> {
        self.pill
    }

    pub fn score(&self) -> u32 {
        self.score
    }

    pub fn is_over(&self) -> bool {
        self.over
    }

    /// Demande un virage. Un demi-tour, ou la même direction, est ignoré.
    pub fn turn(&mut self, direction: Direction) {
        let last = self.turns.back().copied().unwrap_or(self.direction);
        // Deux virages d'avance suffisent pour un demi-tour rapide en deux gestes.
        if last.is_horizontal() != direction.is_horizontal() && self.turns.len() < 2 {
            self.turns.push_back(direction);
        }
    }

    /// Durée d'un pas : de plus en plus courte.
    pub fn pace(&self) -> Duration {
        let faster = (self.score / 5).saturating_mul(10);
        Duration::from_millis(u64::from(170_u32.saturating_sub(faster).max(90)))
    }

    pub fn step(&mut self) -> Outcome {
        if self.over {
            return Outcome::Over;
        }
        if let Some(direction) = self.turns.pop_front() {
            self.direction = direction;
        }
        let Some(head) = self.snake.front() else {
            return Outcome::Over;
        };
        let next = self.direction.step(*head);
        let inside = (0..COLUMNS).contains(&next.0) && (0..ROWS).contains(&next.1);
        let eats = self.pill == Some(next);
        // La queue s'en va pendant le pas : on peut entrer dans sa case.
        let body = self.snake.len() - usize::from(!eats);
        if !inside || self.snake.iter().take(body).any(|cell| *cell == next) {
            self.over = true;
            return Outcome::Over;
        }
        self.snake.push_front(next);
        if !eats {
            let tail = self.snake.pop_back().unwrap_or(next);
            return Outcome::Moved(tail);
        }
        self.score += 1;
        self.pill = self.free_cell();
        // Plateau plein : il n'y a plus rien à manger.
        self.over = self.pill.is_none();
        Outcome::Ate
    }

    fn free_cell(&self) -> Option<Cell> {
        let cells = (0..ROWS).flat_map(|y| (0..COLUMNS).map(move |x| (x, y)));
        let free: Vec<_> = cells.filter(|cell| !self.snake.contains(cell)).collect();
        // Les clés de `RandomState` sont tirées au hasard par le système.
        let random = RandomState::new().build_hasher().finish();
        let count = u64::try_from(free.len()).ok().filter(|count| *count > 0)?;
        free.get(usize::try_from(random % count).ok()?).copied()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_game_survives_a_stop() {
        let mut game = Game::new();
        game.turn(Direction::Up);
        game.step();
        let text = game.to_text().unwrap_or_default();
        assert_eq!(text, "h 0 4,5 7,10 7,11 8,11");
        let again = Game::parse(&text).and_then(|game| game.to_text());
        assert_eq!(again, Some(text));
        for damaged in [
            "",
            "h 0 4,5 7,10 9,11 8,11",
            "x 0 1,1 2,2",
            "h 0 7,10 7,10 7,11 8,11",
            "h 0 4,5 7,24 7,23 7,22",
        ] {
            assert!(Game::parse(damaged).is_none(), "{damaged}");
        }
    }

    #[test]
    fn eats_grows_and_dies_on_the_wall() {
        let mut game = Game::new();
        for _ in 0..3 {
            assert!(matches!(game.step(), Outcome::Moved(_)));
        }
        game.turn(Direction::Up);
        for _ in 0..5 {
            assert!(matches!(game.step(), Outcome::Moved(_)));
        }
        assert_eq!(game.step(), Outcome::Ate);
        assert_eq!((game.score(), game.snake().len()), (1, 4));
        assert!(
            game.pill()
                .is_some_and(|pill| !game.snake().contains(&pill))
        );
        game.pill = Some((15, 23));
        for _ in 0..5 {
            assert!(matches!(game.step(), Outcome::Moved(_)));
        }
        assert_eq!(game.step(), Outcome::Over);
        assert!(game.is_over());
    }

    #[test]
    fn ignores_half_turns_and_can_follow_its_tail() {
        let mut game = Game::new();
        game.pill = Some((0, 0));
        game.turn(Direction::Right);
        assert_eq!(game.step(), Outcome::Moved((9, 11)));
        // Un carré de quatre cases : la tête entre là où était la queue.
        game.snake = [(5, 5), (6, 5), (6, 6), (5, 6)].into();
        for direction in [
            Direction::Down,
            Direction::Right,
            Direction::Up,
            Direction::Left,
        ] {
            game.turn(direction);
            assert!(matches!(game.step(), Outcome::Moved(_)), "{direction:?}");
        }
        game.snake.push_back((4, 5));
        game.snake.push_back((4, 4));
        assert_eq!(game.step(), Outcome::Over, "dans son corps");
    }

    #[test]
    fn speeds_up_to_a_limit() {
        let mut game = Game::new();
        for (score, pace) in [(0, 170), (4, 170), (5, 160), (40, 90), (380, 90)] {
            game.score = score;
            assert_eq!(game.pace(), Duration::from_millis(pace));
        }
    }

    #[test]
    fn a_full_board_ends_the_game() {
        let mut game = Game::new();
        let cells = (0..ROWS).flat_map(|y| (0..COLUMNS).map(move |x| (x, y)));
        game.snake = cells.filter(|cell| *cell != (0, 0)).collect();
        game.pill = Some((0, 0));
        assert_eq!(game.step(), Outcome::Ate);
        assert!(game.is_over() && game.pill().is_none());
    }
}
