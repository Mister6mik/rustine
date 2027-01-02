//! Ce qui répond au doigt : des boutons fixes, et une page qui défile.

use appli::{
    canvas::Rect,
    scroll::Scroll,
    widgets::{Press, Touch},
};

/// Les zones de l'écran, remplies à chaque dessin.
pub struct Pad<A> {
    press: Press,
    fixed: Vec<(Rect, A)>,
    scroll: Scroll,
    /// Zones de la page, comptées depuis son début.
    page: Vec<(Rect, A)>,
    /// Hauteur de la page, et la fenêtre où elle se voit.
    height: f32,
    window: Rect,
}

impl<A: Clone + PartialEq> Pad<A> {
    pub fn new() -> Self {
        Self {
            press: Press::default(),
            fixed: Vec::new(),
            scroll: Scroll::default(),
            page: Vec::new(),
            height: 0.0,
            window: Rect::default(),
        }
    }

    /// Oublie le doigt posé.
    pub fn release(&mut self) {
        self.press = Press::default();
        self.scroll.release();
    }

    /// Un autre écran : il commence en haut.
    pub fn reset(&mut self) {
        *self = Self::new();
    }

    /// Vide les zones avant un dessin.
    pub fn clear(&mut self) {
        self.fixed.clear();
        self.page.clear();
    }

    pub fn fix(&mut self, place: Rect, action: A) -> bool {
        let pressed = self.press.current() == Some(self.fixed.len());
        self.fixed.push((place, action));
        pressed
    }

    /// Prépare la page : sa fenêtre, et sa hauteur. Renvoie de combien elle est remontée.
    pub fn open(&mut self, window: Rect, height: f32) -> f32 {
        (self.window, self.height) = (window, height);
        let most = (height - window.h).max(0.0);
        if self.scroll.offset() > most {
            self.scroll.jump(most);
        }
        self.scroll.offset()
    }

    /// Montre la fin de la page.
    pub fn jump_to_end(&mut self) {
        self.scroll.jump(f32::MAX);
    }

    /// Ajoute une zone de la page. Renvoie vrai si elle est pressée.
    pub fn add(&mut self, place: Rect, action: A) -> bool {
        let pressed = self
            .scroll
            .held()
            .is_some_and(|point| place.contains(point));
        self.page.push((place, action));
        pressed
    }

    /// Renvoie ce qui a été choisi, et vrai si l'écran est à redessiner.
    pub fn touch(&mut self, touch: Touch) -> (Option<A>, bool) {
        let before = (
            self.press.current(),
            self.scroll.held(),
            self.scroll.offset(),
        );
        let places: Vec<Rect> = self.fixed.iter().map(|(place, _)| *place).collect();
        let fixed = self.press.handle(touch, &places);
        let fixed = fixed.and_then(|index| self.fixed.get(index));
        let mut chosen = fixed.map(|(_, action)| action.clone());
        if self.press.current().is_none() && chosen.is_none() {
            let point = self.scroll.touch(touch, self.window, self.height);
            let mut page = self.page.iter().rev();
            let found = point.and_then(|point| page.find(|(place, _)| place.contains(point)));
            chosen = found.map(|(_, action)| action.clone());
        }
        let after = (
            self.press.current(),
            self.scroll.held(),
            self.scroll.offset(),
        );
        (chosen, before != after)
    }

    /// Où se touche cette action, si elle est à l'écran.
    #[cfg(test)]
    pub fn place(&self, wanted: &A) -> Option<Rect> {
        let found = |(_, action): &&(Rect, A)| action == wanted;
        if let Some((place, _)) = self.fixed.iter().find(found) {
            return Some(*place);
        }
        let (place, _) = self.page.iter().find(found)?;
        Some(Rect::new(
            place.x,
            place.y - self.scroll.offset(),
            place.w,
            place.h,
        ))
    }

    #[cfg(test)]
    pub fn offset(&self) -> f32 {
        self.scroll.offset()
    }
}
