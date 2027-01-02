//! Le dessin de la grille, case par case.

use appli::{
    canvas::{Canvas, Rect, at},
    theme::{self, Color},
};

use crate::game::{self, COLUMNS, Cloth, Game, Join, Patch, ROWS, Row};

/// Côté d'une case.
pub const CELL: f32 = 36.0;
/// Place de la grille.
pub const BOARD: Rect = Rect::new(36.0, 44.0, 288.0, 468.0);
/// Tissus et pastille gardent leur teinte de jour comme de nuit, cernés de cette encre. De
/// nuit, elle se confond avec le fond.
pub const INK: Color = Color::Exact([0x14, 0x17, 0x1a]);
pub const BLUE: Color = Color::Exact([0x5c, 0xc8, 0xde]);
pub const LINEN: Color = Color::Exact([0xee, 0xf2, 0xf4]);
const YELLOW: Color = Color::Exact([0xff, 0xd2, 0x3f]);
const PINK: Color = Color::Exact([0xff, 0xa3, 0xb1]);
const PILL: Color = Color::Exact([0xff, 0x6b, 0x2c]);

/// Ce que montre une case.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tile {
    /// Vide. Elle est marquée si la pièce en main va s'y poser.
    Free { aimed: bool },
    Cloth {
        cloth: Cloth,
        /// À gauche, à droite, au-dessus, au-dessous.
        joins: [Join; 4],
        /// Vrai si elle porte la pastille.
        pill: bool,
        /// Vrai si son rang est plein : il va disparaître.
        mended: bool,
    },
}

pub type Tiles = [[Tile; COLUMNS]; ROWS];

/// Les cases à montrer. `aim` marque aussi où la pièce en main va se poser.
pub fn tiles(game: &Game, aim: bool) -> Tiles {
    let mut grid = *game.grid();
    let cell = |(x, y): (i8, i8)| Some((usize::try_from(x).ok()?, usize::try_from(y).ok()?));
    let pieces = game.piece().into_iter();
    for (place, patch) in pieces.flat_map(game::Piece::patches) {
        let spot = cell(place).and_then(|(x, y)| grid.get_mut(y)?.get_mut(x));
        if let Some(spot) = spot {
            *spot = Some(patch);
        }
    }
    let pill = game.piece().and_then(|piece| piece.cells().next());
    let pill = pill.and_then(cell);
    let landing = aim.then(|| game.landing()).flatten();
    let aimed: Vec<_> = landing
        .iter()
        .flat_map(|piece| piece.cells().filter_map(cell))
        .collect();
    let full: Vec<_> = game.full_rows().collect();
    from_grid(&grid, pill, &aimed, &full)
}

fn from_grid(
    grid: &[Row; ROWS],
    pill: Option<(usize, usize)>,
    aimed: &[(usize, usize)],
    full: &[usize],
) -> Tiles {
    let patch = |x: Option<usize>, y: Option<usize>| -> Option<Patch> { *grid.get(y?)?.get(x?)? };
    std::array::from_fn(|y| {
        std::array::from_fn(|x| {
            let Some(here) = patch(Some(x), Some(y)) else {
                let aimed = aimed.contains(&(x, y));
                return Tile::Free { aimed };
            };
            let left = patch(x.checked_sub(1), Some(y)).map_or(Join::Cut, |p| p.right);
            let above = patch(Some(x), y.checked_sub(1)).map_or(Join::Cut, |p| p.below);
            Tile::Cloth {
                cloth: here.cloth,
                joins: [left, here.right, above, here.below],
                pill: pill == Some((x, y)),
                mended: full.contains(&y),
            }
        })
    })
}

/// Deux pièces jaunes cousues par la pastille, pour expliquer la règle.
pub fn example() -> [[Tile; 4]; 2] {
    use Join::{Cut, Sewn, Whole};
    let cloth = |joins, pill| Tile::Cloth {
        cloth: Cloth::Yellow,
        joins,
        pill,
        mended: false,
    };
    let free = Tile::Free { aimed: false };
    let tower = cloth([Cut, Cut, Cut, Whole], false);
    [
        [tower, free, free, tower],
        [
            cloth([Cut, Whole, Whole, Cut], false),
            cloth([Whole, Sewn, Cut, Cut], true),
            cloth([Sewn, Whole, Cut, Cut], false),
            cloth([Whole, Cut, Whole, Cut], false),
        ],
    ]
}

/// Dessine une case. Elle ne déborde pas sur ses voisines.
pub fn draw(canvas: &mut Canvas, (left, top): (f32, f32), tile: Tile) {
    canvas.fill(Rect::new(left, top, CELL, CELL), theme::BACKGROUND);
    let center = at(left + CELL / 2.0, top + CELL / 2.0);
    let (cloth, joins, pill, mended) = match tile {
        Tile::Free { aimed: false } => {
            canvas.disc(center, 2.0, theme::LINE);
            return;
        }
        Tile::Free { aimed: true } => {
            canvas.disc(center, 4.0, theme::TEXT_SOFT);
            return;
        }
        Tile::Cloth {
            cloth,
            joins,
            pill,
            mended,
        } => (cloth, joins, pill, mended),
    };
    let cut = joins.map(|join| join == Join::Cut);
    let color = match cloth {
        Cloth::Yellow => YELLOW,
        Cloth::Pink => PINK,
        Cloth::Blue => BLUE,
        Cloth::Linen => LINEN,
    };
    shape(canvas, (left, top), cut, 0.0, INK);
    shape(canvas, (left, top), cut, 1.0, color);

    // Chaque case dessine sa moitié des points de couture.
    let [west, east, north, south] = joins.map(|join| join == Join::Sewn);
    let (long, thin) = (6.0, 2.0);
    for step in [8.0, 17.0, 26.0] {
        let stitches = [
            (west, Rect::new(left, top + step, long, thin)),
            (east, Rect::new(left + CELL - long, top + step, long, thin)),
            (north, Rect::new(left + step, top, thin, long)),
            (south, Rect::new(left + step, top + CELL - long, thin, long)),
        ];
        for (_, stitch) in stitches.into_iter().filter(|(sewn, _)| *sewn) {
            canvas.fill(stitch, INK);
        }
    }
    if mended {
        let thread = Rect::new(left + 8.0, center.y - 2.0, CELL - 16.0, 4.0);
        canvas.rounded(thread, 2.0, INK);
    }
    if pill {
        canvas.disc(center, 10.5, INK);
        canvas.disc(center, 7.5, PILL);
    }
}

/// Une case, arrondie aux coins libres, et en retrait de `margin` sur ses bords libres.
fn shape(
    canvas: &mut Canvas,
    (left, top): (f32, f32),
    [west, east, north, south]: [bool; 4],
    margin: f32,
    color: Color,
) {
    let inset = |free| if free { margin } else { 0.0 };
    let (x, y) = (left + inset(west), top + inset(north));
    let (right, bottom) = (left + CELL - inset(east), top + CELL - inset(south));
    let radius = theme::RADIUS_SMALL;
    canvas.rounded(Rect::new(x, y, right - x, bottom - y), radius, color);
    for (round, x, y) in [
        (west && north, x, y),
        (east && north, right - radius, y),
        (west && south, x, bottom - radius),
        (east && south, right - radius, bottom - radius),
    ] {
        if !round {
            canvas.fill(Rect::new(x, y, radius, radius), color);
        }
    }
}

/// Coins haut gauche des cases, avec ce qu'elles montrent.
pub fn places(tiles: &Tiles) -> impl Iterator<Item = ((f32, f32), Tile)> {
    let steps = |start: f32| std::iter::successors(Some(start), |place| Some(place + CELL));
    tiles.iter().zip(steps(BOARD.y)).flat_map(move |(row, y)| {
        let row = row.iter().zip(steps(BOARD.x));
        row.map(move |(tile, x)| ((x, y), *tile))
    })
}
