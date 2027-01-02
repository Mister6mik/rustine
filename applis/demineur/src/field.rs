//! Le terrain et ses mines.

use std::{
    collections::VecDeque,
    hash::{BuildHasher, Hasher, RandomState},
};

/// Taille d'un terrain.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Size {
    /// Huit cases sur onze.
    #[default]
    Large,
    /// Six sur huit, pour de plus grandes cases.
    Small,
}

impl Size {
    pub const ALL: [Self; 2] = [Self::Large, Self::Small];

    pub fn columns(self) -> usize {
        match self {
            Self::Large => 8,
            Self::Small => 6,
        }
    }

    pub fn rows(self) -> usize {
        match self {
            Self::Large => 11,
            Self::Small => 8,
        }
    }

    pub fn mines(self) -> usize {
        match self {
            Self::Large => 12,
            Self::Small => 6,
        }
    }

    pub fn other(self) -> Self {
        match self {
            Self::Large => Self::Small,
            Self::Small => Self::Large,
        }
    }
}

/// Ce qu'on a fait d'une case.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Cover {
    #[default]
    Closed,
    Marked,
    Open,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Plot {
    pub mine: bool,
    pub cover: Cover,
}

/// Des cases qui s'ouvrent, et leur distance à celle qu'on a touchée.
pub type Wave = Vec<(usize, u8)>;

/// Ce qu'un coup de pelle a donné.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Dug {
    Nothing,
    Opened(Wave),
    /// Une mine, à cette case.
    Mine(usize),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Field {
    pub size: Size,
    pub plots: Vec<Plot>,
}

impl Field {
    pub fn new(size: Size) -> Self {
        Self {
            size,
            plots: vec![Plot::default(); size.columns() * size.rows()],
        }
    }

    /// Les mines sont posées au premier coup de pelle.
    pub fn is_laid(&self) -> bool {
        self.plots.iter().any(|plot| plot.mine)
    }

    pub fn is_clean(&self) -> bool {
        let safe = |plot: &Plot| plot.mine || plot.cover == Cover::Open;
        self.is_laid() && self.plots.iter().all(safe)
    }

    pub fn marks(&self) -> usize {
        let marked = |plot: &&Plot| plot.cover == Cover::Marked;
        self.plots.iter().filter(marked).count()
    }

    fn cover(&self, index: usize) -> Option<Cover> {
        self.plots.get(index).map(|plot| plot.cover)
    }

    /// Les cases autour de celle-ci.
    fn around(&self, index: usize) -> impl Iterator<Item = usize> + use<> {
        let (columns, count) = (self.size.columns(), self.plots.len());
        let (x, y) = (index % columns, index / columns);
        let near = |place: usize| place.saturating_sub(1)..=place + 1;
        near(y)
            .flat_map(move |row| near(x).map(move |column| (column, row)))
            .filter(move |(column, _)| *column < columns)
            .map(move |(column, row)| row * columns + column)
            .filter(move |near| *near < count && *near != index)
    }

    /// Combien de mines touchent cette case.
    pub fn count(&self, index: usize) -> usize {
        let mined = |near: &usize| self.plots.get(*near).is_some_and(|plot| plot.mine);
        self.around(index).filter(mined).count()
    }

    /// Pose les mines au hasard, loin de la première case.
    fn lay(&mut self, first: usize) {
        let mut free: Vec<usize> = (0..self.plots.len())
            .filter(|index| *index != first && self.around(first).all(|near| near != *index))
            .collect();
        for _ in 0..self.size.mines() {
            // Les clés de `RandomState` sont tirées au hasard par le système.
            let random = RandomState::new().build_hasher().finish();
            let count = u64::try_from(free.len()).unwrap_or(1).max(1);
            let index = usize::try_from(random % count).unwrap_or(0);
            if let Some(plot) = self.plots.get_mut(free.swap_remove(index)) {
                plot.mine = true;
            }
        }
    }

    /// Ouvre une case, et de proche en proche celles qui ne touchent aucune mine. Sur un
    /// chiffre déjà ouvert, et s'il a toutes ses marques, ouvre ce qui l'entoure.
    pub fn dig(&mut self, index: usize) -> Dug {
        let from: Vec<usize> = match self.cover(index) {
            Some(Cover::Closed) => vec![index],
            Some(Cover::Open) => {
                let (marked, closed): (Vec<_>, Vec<_>) = self
                    .around(index)
                    .filter(|near| self.cover(*near) != Some(Cover::Open))
                    .partition(|near| self.cover(*near) == Some(Cover::Marked));
                if marked.len() != self.count(index) {
                    return Dug::Nothing;
                }
                closed
            }
            _ => return Dug::Nothing,
        };
        if !self.is_laid() {
            self.lay(index);
        }
        let mined = |near: &&usize| self.plots.get(**near).is_some_and(|plot| plot.mine);
        if let Some(mine) = from.iter().find(mined) {
            return Dug::Mine(*mine);
        }
        let mut wave = Wave::new();
        let mut next: VecDeque<(usize, u8)> = from.into_iter().map(|near| (near, 0)).collect();
        while let Some((index, distance)) = next.pop_front() {
            let Some(plot) = self.plots.get_mut(index) else {
                continue;
            };
            if plot.cover != Cover::Closed {
                continue;
            }
            plot.cover = Cover::Open;
            wave.push((index, distance));
            if self.count(index) == 0 {
                next.extend(self.around(index).map(|near| (near, distance + 1)));
            }
        }
        if wave.is_empty() {
            Dug::Nothing
        } else {
            Dug::Opened(wave)
        }
    }

    /// Pose une pastille, ou la retire. Faux si la case est ouverte.
    pub fn mark(&mut self, index: usize) -> bool {
        let Some(plot) = self.plots.get_mut(index) else {
            return false;
        };
        plot.cover = match plot.cover {
            Cover::Closed => Cover::Marked,
            Cover::Marked => Cover::Closed,
            Cover::Open => return false,
        };
        true
    }

    /// Les mines, et leur distance à cette case.
    pub fn mines_from(&self, index: usize) -> Wave {
        let columns = self.size.columns();
        let (x, y) = (index % columns, index / columns);
        let distance = |mine: usize| {
            let away = (mine % columns)
                .abs_diff(x)
                .max((mine / columns).abs_diff(y));
            u8::try_from(away).unwrap_or(u8::MAX)
        };
        let all = self.plots.iter().enumerate();
        all.filter(|(_, plot)| plot.mine)
            .map(|(mine, _)| (mine, distance(mine)))
            .collect()
    }

    /// Une lettre par case.
    pub fn to_text(&self) -> String {
        let letter = |plot: &Plot| match (plot.cover, plot.mine) {
            (Cover::Open, _) => 'o',
            (Cover::Closed, false) => '.',
            (Cover::Closed, true) => 'm',
            (Cover::Marked, false) => 'p',
            (Cover::Marked, true) => 'P',
        };
        self.plots.iter().map(letter).collect()
    }

    /// `None` si le texte n'est pas un terrain de cette taille, avec toutes ses mines.
    pub fn parse(size: Size, text: &str) -> Option<Self> {
        let plot = |letter| {
            let (cover, mine) = match letter {
                'o' => (Cover::Open, false),
                '.' => (Cover::Closed, false),
                'm' => (Cover::Closed, true),
                'p' => (Cover::Marked, false),
                'P' => (Cover::Marked, true),
                _ => return None,
            };
            Some(Plot { mine, cover })
        };
        let plots: Vec<Plot> = text.chars().map(plot).collect::<Option<_>>()?;
        let whole = plots.len() == size.columns() * size.rows();
        let mines = plots.iter().filter(|plot| plot.mine).count();
        (whole && mines == size.mines()).then_some(Self { size, plots })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Six mines dans un petit terrain : une colonne de cinq, et un coin.
    pub const SMALL: &str = "...m.....m.....m.....m.....m...................m";

    #[test]
    fn the_first_dig_is_always_safe() {
        for size in Size::ALL {
            for index in 0..size.columns() * size.rows() {
                let mut field = Field::new(size);
                field.mark(0);
                let Dug::Opened(wave) = field.dig(index) else {
                    assert_eq!((index, field.cover(0)), (0, Some(Cover::Marked)));
                    continue;
                };
                // Rien autour : plusieurs cases s'ouvrent.
                assert!(wave.len() >= 3, "{wave:?}");
                let mines = field.plots.iter().filter(|plot| plot.mine).count();
                assert_eq!(mines, size.mines());
                assert_eq!(Field::parse(size, &field.to_text()), Some(field));
            }
        }
    }

    #[test]
    fn empty_ground_opens_up_to_the_numbers() -> Result<(), &'static str> {
        let mut field = Field::parse(Size::Small, SMALL).ok_or("terrain")?;
        assert_eq!((field.count(2), field.count(8), field.count(0)), (2, 3, 0));
        let Dug::Opened(wave) = field.dig(0) else {
            return Err("rien d'ouvert");
        };
        // À droite de la colonne de mines, rien ne s'ouvre par le haut.
        assert!(!wave.iter().any(|(index, _)| *index == 4));
        assert_eq!(wave.first(), Some(&(0, 0)));
        assert!(!field.is_clean());
        // Un chiffre qui a ses marques ouvre le reste.
        assert_eq!(field.dig(8), Dug::Nothing);
        assert!([3, 9, 15].map(|mine| field.mark(mine)).iter().all(|m| *m));
        assert_eq!(field.dig(8), Dug::Nothing);
        for index in [4, 5, 10, 11, 16, 17, 22, 23, 28, 29] {
            field.dig(index);
        }
        assert!(field.is_clean(), "{}", field.to_text());
        Ok(())
    }

    #[test]
    fn a_wrong_mark_can_cost_the_game() -> Result<(), &'static str> {
        let mut field = Field::parse(Size::Small, SMALL).ok_or("terrain")?;
        field.dig(2);
        field.mark(8);
        field.mark(9);
        assert_eq!(field.dig(2), Dug::Mine(3));
        assert_eq!(field.dig(9), Dug::Nothing);
        let away = field.mines_from(3);
        assert_eq!(
            (away.len(), away.first(), away.last()),
            (6, Some(&(3, 0)), Some(&(47, 7)))
        );
        for bad in ["", "m", &"m".repeat(48), &"o".repeat(48)] {
            assert_eq!(Field::parse(Size::Small, bad), None);
        }
        Ok(())
    }
}
