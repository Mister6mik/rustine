//! Les règles du jeu, sans dessin.

use std::{
    hash::{BuildHasher, Hasher, RandomState},
    time::Duration,
};

pub const COLUMNS: usize = 8;
pub const ROWS: usize = 13;

/// Points d'une pièce posée.
const PIECE: u32 = 5;
/// Points selon le nombre de rangs recousus d'un coup.
const ROWS_AT_ONCE: [u32; 5] = [0, 100, 300, 600, 1000];
/// Durée d'une chute d'une case, tous les dix rangs.
const PACES: [u64; 12] = [800, 680, 580, 490, 420, 360, 300, 250, 210, 180, 150, 130];
/// Temps laissé au moins à une pièce qui touche le fond, pour la glisser encore.
const REST: Duration = Duration::from_millis(500);

/// Une case : colonne et rangée. Elle est au-dessus de la grille si la rangée est négative.
pub type Cell = (i8, i8);

/// Une forme : le côté du carré où elle tourne, et ses cases. La première porte la pastille.
struct Shape {
    side: i8,
    cells: &'static [Cell],
}

const SHAPES: [Shape; 9] = [
    shape(3, &[(1, 1), (0, 1), (2, 1)]),
    shape(2, &[(0, 1), (0, 0), (1, 1)]),
    shape(4, &[(1, 1), (0, 1), (2, 1), (3, 1)]),
    shape(2, &[(0, 1), (0, 0), (1, 0), (1, 1)]),
    shape(3, &[(1, 1), (0, 1), (2, 1), (1, 0)]),
    shape(3, &[(0, 1), (1, 1), (2, 1), (0, 0)]),
    shape(3, &[(2, 1), (1, 1), (0, 1), (2, 0)]),
    shape(3, &[(1, 1), (0, 1), (1, 0), (2, 0)]),
    shape(3, &[(1, 1), (2, 1), (1, 0), (0, 0)]),
];

const fn shape(side: i8, cells: &'static [Cell]) -> Shape {
    Shape { side, cells }
}

/// Un tissu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cloth {
    Yellow,
    Pink,
    Blue,
    Linen,
}

impl Cloth {
    pub const ALL: [Self; 4] = [Self::Yellow, Self::Pink, Self::Blue, Self::Linen];
}

/// Ce qui relie une case à sa voisine.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Join {
    /// Rien : deux pièces côte à côte.
    #[default]
    Cut,
    /// La même pièce.
    Whole,
    /// Deux pièces cousues ensemble.
    Sewn,
}

impl Join {
    const ALL: [Self; 3] = [Self::Cut, Self::Whole, Self::Sewn];
}

/// Une case de tissu, et ce qui la relie à la case de droite et à celle du dessous.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Patch {
    pub cloth: Cloth,
    pub right: Join,
    pub below: Join,
}

pub type Row = [Option<Patch>; COLUMNS];

/// La pièce en main.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Piece {
    pub cloth: Cloth,
    shape: usize,
    turns: u8,
    /// Coin haut gauche du carré où elle tourne.
    corner: Cell,
}

impl Piece {
    fn new(shape: usize, cloth: Cloth) -> Self {
        let side = SHAPES.get(shape).map_or(0, |shape| shape.side);
        Self {
            cloth,
            shape,
            turns: 0,
            corner: ((8 - side) / 2, 0),
        }
    }

    /// Ses cases. La première porte la pastille.
    pub fn cells(&self) -> impl Iterator<Item = Cell> {
        let (left, top) = self.corner;
        let turns = self.turns;
        SHAPES
            .get(self.shape)
            .into_iter()
            .flat_map(move |shape| shape.cells.iter().map(move |cell| (shape.side, *cell)))
            .map(move |(side, cell)| {
                let (x, y) = (0..turns).fold(cell, |(x, y), _| (side - 1 - y, x));
                (left + x, top + y)
            })
    }

    fn moved(&self, dx: i8, dy: i8) -> Self {
        let (x, y) = self.corner;
        Self {
            corner: (x.saturating_add(dx), y.saturating_add(dy)),
            ..self.clone()
        }
    }

    /// Ses cases, avec ce qui les relie.
    pub fn patches(&self) -> impl Iterator<Item = (Cell, Patch)> {
        let join = |cell| {
            if self.cells().any(|other| other == cell) {
                Join::Whole
            } else {
                Join::Cut
            }
        };
        self.cells().map(move |(x, y)| {
            let patch = Patch {
                cloth: self.cloth,
                right: join((x + 1, y)),
                below: join((x, y + 1)),
            };
            ((x, y), patch)
        })
    }
}

/// Ce qu'a donné une pièce posée.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Landing {
    pub points: u32,
    /// Vrai si la pastille l'a cousue à une pièce de la même couleur.
    pub sewn: bool,
    /// Nombre de rangs pleins. Ils restent là jusqu'à [`Game::mend`].
    pub rows: usize,
}

#[derive(Debug)]
pub struct Game {
    grid: [Row; ROWS],
    /// `None` entre une pièce posée et la suivante, et à la fin.
    piece: Option<Piece>,
    /// Formes à venir : chacune passe une fois avant de revenir.
    bag: Vec<usize>,
    random: u64,
    score: u32,
    rows: u32,
    over: bool,
}

impl Game {
    pub fn new() -> Self {
        // Les clés de `RandomState` sont tirées au hasard par le système.
        Self::seeded(RandomState::new().build_hasher().finish())
    }

    pub fn seeded(seed: u64) -> Self {
        let mut game = Self {
            grid: [[None; COLUMNS]; ROWS],
            piece: None,
            bag: Vec::new(),
            random: seed,
            score: 0,
            rows: 0,
            over: false,
        };
        game.deal();
        game
    }

    pub fn grid(&self) -> &[Row; ROWS] {
        &self.grid
    }

    pub fn piece(&self) -> Option<&Piece> {
        self.piece.as_ref()
    }

    pub fn score(&self) -> u32 {
        self.score
    }

    pub fn rows(&self) -> u32 {
        self.rows
    }

    pub fn is_over(&self) -> bool {
        self.over
    }

    /// Un nombre au hasard, plus petit que `limit` (`SplitMix64`).
    fn random(&mut self, limit: usize) -> usize {
        self.random = self.random.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut mixed = self.random;
        mixed = (mixed ^ (mixed >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        mixed = (mixed ^ (mixed >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        mixed ^= mixed >> 31;
        let limit = u64::try_from(limit).unwrap_or(1).max(1);
        usize::try_from(mixed % limit).unwrap_or(0)
    }

    /// Donne la pièce suivante. La partie est finie si elle n'a pas la place.
    fn deal(&mut self) {
        if self.bag.is_empty() {
            self.bag = (0..SHAPES.len()).collect();
        }
        let index = self.random(self.bag.len());
        let shape = self.bag.swap_remove(index);
        let cloth = self.random(Cloth::ALL.len());
        let cloth = Cloth::ALL.get(cloth).copied().unwrap_or(Cloth::Linen);
        let piece = Piece::new(shape, cloth);
        self.over = !self.fits(&piece);
        self.piece = (!self.over).then_some(piece);
    }

    fn patch(&self, (x, y): Cell) -> Option<Patch> {
        let (x, y) = (usize::try_from(x).ok()?, usize::try_from(y).ok()?);
        *self.grid.get(y)?.get(x)?
    }

    fn patch_mut(&mut self, (x, y): Cell) -> Option<&mut Option<Patch>> {
        let (x, y) = (usize::try_from(x).ok()?, usize::try_from(y).ok()?);
        self.grid.get_mut(y)?.get_mut(x)
    }

    /// Une pièce peut dépasser en haut, le temps de tourner.
    fn fits(&self, piece: &Piece) -> bool {
        piece.cells().all(|(x, y)| {
            let inside = usize::try_from(x).is_ok_and(|x| x < COLUMNS)
                && (y < 0 || usize::try_from(y).is_ok_and(|y| y < ROWS));
            inside && self.patch((x, y)).is_none()
        })
    }

    /// Prend cette position si elle est libre.
    fn take(&mut self, piece: Piece) -> bool {
        let fits = self.fits(&piece);
        if fits {
            self.piece = Some(piece);
        }
        fits
    }

    /// Glisse d'une colonne, vers la droite si `right`.
    pub fn slide(&mut self, right: bool) -> bool {
        let moved = self.piece.as_ref().map(|piece| {
            let step = if right { 1 } else { -1 };
            piece.moved(step, 0)
        });
        moved.is_some_and(|piece| self.take(piece))
    }

    /// Tourne d'un quart de tour. Contre un bord ou une pièce, elle se décale un peu.
    pub fn turn(&mut self) -> bool {
        let Some(mut piece) = self.piece.clone() else {
            return false;
        };
        piece.turns = (piece.turns + 1) % 4;
        [(0, 0), (-1, 0), (1, 0), (0, -1), (-2, 0), (2, 0)]
            .into_iter()
            .any(|(dx, dy)| self.take(piece.moved(dx, dy)))
    }

    /// Où la pièce se poserait.
    pub fn landing(&self) -> Option<Piece> {
        let mut piece = self.piece.clone()?;
        loop {
            let lower = piece.moved(0, 1);
            if !self.fits(&lower) {
                return Some(piece);
            }
            piece = lower;
        }
    }

    /// Temps avant la prochaine chute d'une case.
    pub fn pace(&self) -> Duration {
        let level = usize::try_from(self.rows / 10).unwrap_or(usize::MAX);
        let pace = PACES.get(level).or(PACES.last()).copied();
        let pace = Duration::from_millis(pace.unwrap_or(130));
        if self.landing().as_ref() == self.piece() {
            return pace.max(REST);
        }
        pace
    }

    /// Fait descendre la pièce d'une case, ou la pose si elle ne peut plus.
    pub fn fall(&mut self) -> Option<Landing> {
        let lower = self.piece.as_ref()?.moved(0, 1);
        if self.take(lower) { None } else { self.put() }
    }

    /// Pose la pièce tout de suite, là où elle tomberait.
    pub fn put(&mut self) -> Option<Landing> {
        let piece = self.landing()?;
        self.piece = None;
        let pill = piece.cells().next();
        let sewn = pill.is_some_and(|(x, y)| {
            [(x - 1, y), (x + 1, y), (x, y - 1), (x, y + 1)]
                .into_iter()
                .any(|cell| self.has(cell, piece.cloth))
        });
        // Tout le bord commun avec les pièces de la même couleur est cousu.
        let sides = |game: &Self, (x, y): Cell, mut patch: Patch| {
            let join = |join: Join, cell| {
                let neighbour = join == Join::Cut && sewn && game.has(cell, piece.cloth);
                if neighbour { Join::Sewn } else { join }
            };
            patch.right = join(patch.right, (x + 1, y));
            patch.below = join(patch.below, (x, y + 1));
            patch
        };
        let patches: Vec<_> = piece
            .patches()
            .map(|(cell, patch)| (cell, sides(self, cell, patch)))
            .collect();
        for (x, y) in piece.cells().filter(|_| sewn) {
            // Une case de la pièce n'est pas encore sur la grille : seules les voisines changent.
            if let Some(Some(left)) = self.patch_mut((x - 1, y))
                && left.cloth == piece.cloth
            {
                left.right = Join::Sewn;
            }
            if let Some(Some(above)) = self.patch_mut((x, y - 1))
                && above.cloth == piece.cloth
            {
                above.below = Join::Sewn;
            }
        }
        for (cell, patch) in patches {
            match self.patch_mut(cell) {
                Some(place) => *place = Some(patch),
                // Une case dépasse en haut : la partie est perdue.
                None => self.over = true,
            }
        }
        let rows = self.full_rows().count();
        let points = PIECE + ROWS_AT_ONCE.get(rows).copied().unwrap_or(0);
        let points = if sewn { points * 2 } else { points };
        self.score = self.score.saturating_add(points);
        if rows == 0 && !self.over {
            self.deal();
        }
        Some(Landing { points, sewn, rows })
    }

    fn has(&self, cell: Cell, cloth: Cloth) -> bool {
        self.patch(cell).is_some_and(|patch| patch.cloth == cloth)
    }

    /// Rangs pleins, de haut en bas.
    pub fn full_rows(&self) -> impl Iterator<Item = usize> {
        let full = |row: &Row| row.iter().all(Option::is_some);
        let rows = self.grid.iter().enumerate();
        rows.filter(move |(_, row)| full(row)).map(|(y, _)| y)
    }

    /// Retire les rangs pleins, fait descendre le reste, et donne la pièce suivante.
    pub fn mend(&mut self) {
        let full: Vec<_> = self.full_rows().collect();
        if full.is_empty() {
            return;
        }
        for y in &full {
            // Ce qui tenait au rang retiré en est coupé.
            if let Some(above) = y.checked_sub(1).and_then(|y| self.grid.get_mut(y)) {
                for patch in above.iter_mut().flatten() {
                    patch.below = Join::Cut;
                }
            }
        }
        let mut grid = [[None; COLUMNS]; ROWS];
        let rows = self.grid.iter().enumerate();
        let kept = rows.filter(|(y, _)| !full.contains(y)).map(|(_, row)| *row);
        let places = grid.iter_mut().skip(full.len());
        for (place, row) in places.zip(kept) {
            *place = row;
        }
        self.grid = grid;
        self.rows = self
            .rows
            .saturating_add(u32::try_from(full.len()).unwrap_or(0));
        if !self.over {
            self.deal();
        }
    }

    /// Écrit la partie : score, rangs, pièce en main, puis la grille, une ligne par rang.
    pub fn to_text(&self) -> Option<String> {
        let piece = self.piece.as_ref()?;
        let (x, y) = piece.corner;
        let mut text = format!(
            "{} {} {} {} {} {x} {y}\n",
            self.score, self.rows, piece.shape, piece.cloth as usize, piece.turns
        );
        for row in &self.grid {
            text.extend(row.iter().map(|patch| {
                let number = patch.map(|patch| {
                    patch.cloth as u32 + 4 * (patch.right as u32 + 3 * patch.below as u32)
                });
                number.and_then(|n| char::from_digit(n, 36)).unwrap_or('.')
            }));
            text.push('\n');
        }
        Some(text)
    }

    /// Relit une partie. `None` si elle ne respecte pas les règles.
    pub fn parse(text: &str) -> Option<Self> {
        let mut lines = text.lines();
        let mut words = lines.next()?.split(' ');
        let score = words.next()?.parse().ok()?;
        let rows = words.next()?.parse().ok()?;
        let shape: usize = words.next()?.parse().ok()?;
        SHAPES.get(shape)?;
        let cloth: usize = words.next()?.parse().ok()?;
        let piece = Piece {
            shape,
            cloth: *Cloth::ALL.get(cloth)?,
            turns: words.next()?.parse().ok().filter(|turns| *turns < 4)?,
            corner: (
                words
                    .next()?
                    .parse()
                    .ok()
                    .filter(|x| (-4..12).contains(x))?,
                words
                    .next()?
                    .parse()
                    .ok()
                    .filter(|y| (-4..16).contains(y))?,
            ),
        };
        let mut grid = [[None; COLUMNS]; ROWS];
        for row in &mut grid {
            let line = lines.next()?;
            let mut letters = line.chars();
            for patch in row.iter_mut() {
                *patch = match letters.next()? {
                    '.' => None,
                    letter => Some(patch_from(letter)?),
                };
            }
            letters.next().is_none().then_some(())?;
        }
        let game = Self {
            grid,
            piece: Some(piece.clone()),
            score,
            rows,
            ..Self::new()
        };
        let sound = game.fits(&piece) && game.full_rows().next().is_none() && game.joins_hold();
        sound.then_some(game)
    }

    /// Deux cases reliées sont du même tissu.
    fn joins_hold(&self) -> bool {
        let right = |row: &Row| {
            let next = row.iter().skip(1).chain([&None]);
            row.iter()
                .zip(next)
                .all(|(a, b)| holds(*a, *b, |p| p.right))
        };
        let empty = [None; COLUMNS];
        let below = self.grid.iter().skip(1).chain([&empty]);
        let mut pairs = self.grid.iter().zip(below);
        self.grid.iter().all(right)
            && pairs.all(|(a, b)| a.iter().zip(b).all(|(a, b)| holds(*a, *b, |p| p.below)))
    }
}

fn holds(a: Option<Patch>, b: Option<Patch>, join: fn(&Patch) -> Join) -> bool {
    a.as_ref()
        .is_none_or(|a| join(a) == Join::Cut || b.is_some_and(|b| a.cloth == b.cloth))
}

fn patch_from(letter: char) -> Option<Patch> {
    let number = usize::try_from(letter.to_digit(36)?).ok()?;
    Some(Patch {
        cloth: *Cloth::ALL.get(number % 4)?,
        right: *Join::ALL.get(number / 4 % 3)?,
        below: *Join::ALL.get(number / 12)?,
    })
}

/// Place la pièce comme un joueur prudent : peu de trous, et une pile basse.
#[cfg(test)]
pub fn aim(game: &mut Game) {
    let cost = |game: &Game| {
        let Some(landing) = game.landing() else {
            return usize::MAX;
        };
        let mut grid = game.grid.map(|row| row.map(|patch| patch.is_some()));
        for (x, y) in landing.cells() {
            let cell = usize::try_from(x).ok().zip(usize::try_from(y).ok());
            if let Some(place) = cell.and_then(|(x, y)| grid.get_mut(y)?.get_mut(x)) {
                *place = true;
            }
        }
        let full = grid.iter().filter(|row| row.iter().all(|c| *c)).count();
        let columns = (0..COLUMNS).map(|x| grid.iter().map(move |row| row.get(x) == Some(&true)));
        let (mut holes, mut heights) = (0, 0);
        for column in columns {
            let filled = column.clone().filter(|c| *c).count();
            let height = column.skip_while(|c| !c).count();
            holes += height - filled;
            heights += height * height;
        }
        (100 + holes * 60 + heights).saturating_sub(full * 20)
    };
    let mut best = (usize::MAX, game.piece.clone());
    for _ in 0..4 {
        while game.slide(false) {}
        loop {
            let found = cost(game);
            if found < best.0 {
                best = (found, game.piece.clone());
            }
            if !game.slide(true) {
                break;
            }
        }
        game.turn();
    }
    game.piece = best.1;
}

#[cfg(test)]
mod tests {
    use super::*;

    const EMPTY: &str = "........\n";

    /// Une partie dont les derniers rangs sont donnés.
    fn game(piece: &str, rows: &[&str]) -> Option<Game> {
        let mut text = format!("0 0 {piece}\n{}", EMPTY.repeat(ROWS - rows.len()));
        for row in rows {
            text.push_str(row);
            text.push('\n');
        }
        Game::parse(&text)
    }

    #[test]
    fn every_shape_turns_and_comes_back() {
        for shape in 0..SHAPES.len() {
            let mut game = Game::seeded(1);
            let piece = Piece::new(shape, Cloth::Blue).moved(0, 4);
            assert!(game.take(piece.clone()));
            for _ in 0..4 {
                assert!(game.turn(), "{shape}");
            }
            assert_eq!(game.piece(), Some(&piece), "{shape}");
        }
    }

    #[test]
    fn a_shape_only_comes_back_after_the_others() {
        let mut game = Game::seeded(7);
        let mut seen: Vec<_> = (0..SHAPES.len())
            .filter_map(|_| {
                let shape = game.piece().map(|piece| piece.shape);
                game.deal();
                shape
            })
            .collect();
        seen.sort_unstable();
        assert_eq!(seen, (0..SHAPES.len()).collect::<Vec<_>>());
    }

    #[test]
    fn stays_inside_and_moves_away_from_the_wall_to_turn() {
        let mut game = game("2 0 1 2 4", &[]).unwrap_or_else(Game::new);
        while game.slide(false) {}
        assert!(game.piece().is_some_and(|p| p.cells().all(|(x, _)| x == 0)));
        assert!(game.turn());
        assert!(game.piece().is_some_and(|p| p.cells().all(|(x, _)| x >= 0)));
        while game.slide(true) {}
        assert!(game.piece().is_some_and(|p| p.cells().any(|(x, _)| x == 7)));
    }

    #[test]
    fn a_full_row_goes_and_the_rest_comes_down() {
        // Une barre de trois, jaune, au-dessus d'un trou de trois cases.
        let mut game = game("0 0 0 0 5", &[]).unwrap_or_else(Game::new);
        let pink = patch_from('1');
        if let Some(row) = game.grid.last_mut() {
            *row = [None, None, None, pink, pink, pink, pink, pink];
        }
        // Un morceau qui tient au rang du dessous.
        if let Some(row) = game.grid.get_mut(ROWS - 2) {
            *row = [None, None, None, patch_from('d'), None, None, None, None];
        }
        let landing = game.put();
        let expected = Landing {
            points: 105,
            sewn: false,
            rows: 1,
        };
        assert_eq!(landing, Some(expected));
        assert!(game.piece().is_none());
        assert_eq!(game.fall(), None, "rien ne tombe pendant la couture");
        game.mend();
        assert_eq!((game.rows(), game.score()), (1, 105));
        // Le morceau du dessus est descendu, et ne tient plus à rien.
        assert_eq!(game.patch((3, 12)), pink);
        assert_eq!(game.grid.iter().flatten().flatten().count(), 1);
        assert!(game.piece().is_some());
    }

    #[test]
    fn the_pill_sews_two_pieces_and_counts_double() {
        // Une pièce en L de trois cases, jaune, à gauche d'un carré jaune.
        let yellow = ["..40....", "..40...."];
        let sew = |turns: u8| {
            let mut game = game(&format!("1 0 {turns} 0 8"), &yellow)?;
            let landing = game.put()?;
            Some((landing, game))
        };
        // La pastille est en bas à gauche : elle ne touche pas le carré.
        let (landing, game) = sew(0).unwrap_or_else(|| panic!("pas posée"));
        assert_eq!((landing.sewn, landing.points), (false, 5));
        assert!(game.patch((1, 12)).is_some_and(|p| p.right == Join::Cut));
        // Trois quarts de tour plus loin, elle est en bas à droite.
        let (landing, game) = sew(3).unwrap_or_else(|| panic!("pas posée"));
        assert_eq!((landing.sewn, landing.points), (true, 10));
        assert!(game.patch((1, 12)).is_some_and(|p| p.right == Join::Sewn));
        assert!(game.joins_hold());
    }

    #[test]
    fn ends_when_the_next_piece_has_no_room() {
        let mut game = Game::seeded(3);
        for _ in 0..40 {
            if game.put().is_some_and(|landing| landing.rows > 0) {
                game.mend();
            }
        }
        assert!(game.is_over());
        assert_eq!(game.put(), None);
        assert!(game.piece().is_none());
    }

    #[test]
    fn a_careful_player_lasts() {
        let mut rows = 0;
        for seed in 0..8 {
            let mut game = Game::seeded(seed);
            for _ in 0..200 {
                aim(&mut game);
                game.put();
                game.mend();
                assert!(game.joins_hold() && game.full_rows().next().is_none());
            }
            rows += game.rows();
        }
        assert!(rows > 100, "{rows}");
    }

    #[test]
    fn survives_a_stop() {
        let mut game = Game::seeded(5);
        for turn in 0..6 {
            game.turn();
            for _ in 0..turn {
                game.slide(turn % 2 == 0);
            }
            if game.put().is_some_and(|landing| landing.rows > 0) {
                game.mend();
            }
        }
        let text = game.to_text().unwrap_or_default();
        let again = Game::parse(&text);
        assert_eq!(again.as_ref().and_then(Game::to_text), Some(text.clone()));
        assert_eq!(again.map(|again| again.grid), Some(game.grid));
        for damaged in [
            String::new(),
            text.replacen('\n', " \n", 2),
            text.replacen('.', "z", 1),
            format!("0 0 9 0 0 3 0\n{}", EMPTY.repeat(ROWS)),
            format!("0 0 0 0 0 7 0\n{}", EMPTY.repeat(ROWS)),
            format!("0 0 0 0 0 3 0\n{}", EMPTY.repeat(ROWS - 1)),
            format!("0 0 0 0 0 3 0\n{}11111111\n", EMPTY.repeat(ROWS - 1)),
            format!("0 0 0 0 0 3 0\n{}.......4\n", EMPTY.repeat(ROWS - 1)),
        ] {
            assert!(Game::parse(&damaged).is_none(), "{damaged}");
        }
    }

    #[test]
    fn speeds_up_every_ten_rows() {
        let mut game = Game::seeded(1);
        for (rows, pace) in [(0, 800), (9, 800), (10, 680), (119, 130), (4000, 130)] {
            game.rows = rows;
            assert_eq!(game.pace(), Duration::from_millis(pace));
        }
        while game.piece() != game.landing().as_ref() {
            assert_eq!(game.fall(), None);
        }
        assert_eq!(game.pace(), REST);
    }
}
