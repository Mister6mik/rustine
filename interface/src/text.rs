//! Polices et styles de texte.

use std::collections::HashMap;

use fontdue::{Font, FontSettings};

/// Une des quatre polices embarquées.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Face {
    Regular,
    SemiBold,
    ExtraBold,
    Mono,
}

/// Un style du design system. Tailles en unités logiques.
#[derive(Clone, Copy, Debug)]
pub struct Style {
    pub face: Face,
    pub size: f32,
    /// Hauteur de ligne.
    pub line: f32,
    /// Espace ajouté entre les lettres, en fraction de la taille.
    pub spacing: f32,
}

const fn style(face: Face, size: f32, line: f32) -> Style {
    Style {
        face,
        size,
        line,
        spacing: 0.0,
    }
}

/// L'heure de l'écran d'accueil.
pub const HOUR: Style = Style {
    spacing: -0.03,
    ..style(Face::ExtraBold, 88.0, 80.0)
};
pub const TITLE: Style = style(Face::ExtraBold, 28.0, 32.0);
pub const LABEL: Style = style(Face::SemiBold, 18.0, 24.0);
pub const BODY: Style = style(Face::Regular, 16.0, 24.0);
pub const DETAIL: Style = style(Face::Regular, 14.0, 20.0);
pub const TERMINAL: Style = style(Face::Mono, 14.0, 20.0);
/// Lettres du clavier.
pub const KEY: Style = style(Face::Mono, 18.0, 24.0);
/// Touches spéciales du clavier.
pub const KEY_NAME: Style = style(Face::SemiBold, 14.0, 20.0);

/// Une lettre prête à dessiner. Mesures en pixels.
pub struct Glyph {
    pub advance: f32,
    pub left: f32,
    /// Distance entre la ligne de base et le haut de l'image.
    pub top: f32,
    pub width: usize,
    /// Opacité de chaque pixel, ligne par ligne.
    pub image: Vec<u8>,
}

/// Les polices, et les lettres déjà calculées.
pub struct Fonts {
    regular: Font,
    semi_bold: Font,
    extra_bold: Font,
    mono: Font,
    /// Rangées par numéro de lettre dans la police : sa taille est donc limitée, même
    /// si un programme affiche n'importe quoi.
    cache: HashMap<(Face, u16, u32), Glyph>,
}

impl Fonts {
    pub fn load() -> Result<Self, &'static str> {
        let load = |data: &[u8]| Font::from_bytes(data, FontSettings::default());
        Ok(Self {
            regular: load(include_bytes!("../polices/bricolage-400.ttf"))?,
            semi_bold: load(include_bytes!("../polices/bricolage-600.ttf"))?,
            extra_bold: load(include_bytes!("../polices/bricolage-800.ttf"))?,
            mono: load(include_bytes!("../polices/atkinson-mono-400.ttf"))?,
            cache: HashMap::new(),
        })
    }

    fn font(&self, face: Face) -> &Font {
        match face {
            Face::Regular => &self.regular,
            Face::SemiBold => &self.semi_bold,
            Face::ExtraBold => &self.extra_bold,
            Face::Mono => &self.mono,
        }
    }

    /// Distance entre le haut de la ligne et la ligne de base, en pixels.
    pub fn baseline(&self, style: Style, scale: f32) -> f32 {
        let (ascent, descent) = self
            .font(style.face)
            .horizontal_line_metrics(style.size * scale)
            .map_or((style.size * scale, 0.0), |line| {
                (line.ascent, line.descent)
            });
        (style.line * scale - (ascent - descent)) / 2.0 + ascent
    }

    /// Lettre à la taille `px`, en pixels.
    pub fn glyph(&mut self, face: Face, c: char, px: f32) -> &Glyph {
        let index = self.font(face).lookup_glyph_index(c);
        let key = (face, index, px.to_bits());
        if !self.cache.contains_key(&key) {
            let (metrics, image) = self.font(face).rasterize_indexed(index, px);
            // Une lettre ne dépasse jamais quelques centaines de pixels : pas de perte.
            #[allow(clippy::cast_precision_loss)]
            let glyph = Glyph {
                advance: metrics.advance_width,
                left: metrics.xmin as f32,
                top: metrics.ymin as f32 + metrics.height as f32,
                width: metrics.width,
                image,
            };
            self.cache.insert(key, glyph);
        }
        self.cache.entry(key).or_insert(Glyph {
            advance: 0.0,
            left: 0.0,
            top: 0.0,
            width: 0,
            image: Vec::new(),
        })
    }
}
