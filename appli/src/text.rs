//! Polices et styles de texte.

use std::collections::HashMap;

use fontdue::{Font, FontSettings};

/// Une des quatre polices embarquées.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Face {
    /// Texte courant.
    Regular,
    /// Libellés.
    SemiBold,
    /// Titres.
    ExtraBold,
    /// Chasse fixe.
    Mono,
}

/// Un style du design system. Tailles en unités logiques, avant le réglage du téléphone.
#[derive(Clone, Copy, Debug)]
pub struct Style {
    /// Police.
    pub face: Face,
    /// Hauteur des lettres.
    pub size: f32,
    /// Hauteur de ligne.
    pub line: f32,
    /// Espace ajouté entre les lettres, en fraction de la taille.
    pub spacing: f32,
    /// Ce par quoi le réglage du téléphone peut le multiplier, au plus.
    pub most: f32,
}

impl Style {
    /// Le même, `factor` fois plus grand, et insensible au réglage du téléphone.
    #[must_use]
    pub const fn exactly(self, factor: f32) -> Self {
        Self {
            size: self.size * factor,
            line: self.line * factor,
            most: 1.0,
            ..self
        }
    }

    /// Le style à dessiner quand le téléphone demande ce facteur.
    #[must_use]
    pub const fn grown(self, factor: f32) -> Self {
        self.exactly(factor.min(self.most))
    }
}

/// Style qui suit le réglage du téléphone.
const fn style(face: Face, size: f32, line: f32) -> Style {
    Style {
        face,
        size,
        line,
        spacing: 0.0,
        most: 2.0,
    }
}

/// L'heure de l'écran d'accueil.
pub const HOUR: Style = Style {
    spacing: -0.03,
    ..style(Face::ExtraBold, 88.0, 80.0).exactly(1.0)
};
/// Titre d'un écran.
pub const TITLE: Style = Style {
    most: 1.25,
    ..style(Face::ExtraBold, 28.0, 32.0)
};
/// Nom d'une appli, sur sa tuile.
pub const TILE: Style = Style {
    most: 24.0 / 18.0,
    ..LABEL
};
/// Nom d'un bouton ou d'une ligne.
pub const LABEL: Style = style(Face::SemiBold, 18.0, 24.0);
/// Texte à lire ou à écrire.
pub const BODY: Style = style(Face::Regular, 16.0, 24.0);
/// Un mot qui compte, dans du texte ou en face de lui.
pub const BODY_STRONG: Style = style(Face::SemiBold, 16.0, 24.0);
/// Précision, sous un libellé.
pub const DETAIL: Style = style(Face::Regular, 14.0, 20.0);
/// Barre d'état : sa place est comptée, de chaque côté de l'encoche.
pub const STATUS: Style = DETAIL.exactly(1.0);
/// Texte du terminal.
pub const TERMINAL: Style = style(Face::Mono, 14.0, 20.0);
/// Lettres du clavier.
pub const KEY: Style = style(Face::Mono, 18.0, 24.0).exactly(1.0);
/// Touches spéciales du clavier.
pub const KEY_NAME: Style = style(Face::SemiBold, 14.0, 20.0).exactly(1.0);

/// Une lettre prête à dessiner. Mesures en pixels.
pub struct Glyph {
    /// Distance jusqu'à la lettre suivante.
    pub advance: f32,
    /// Décalage de l'image vers la droite.
    pub left: f32,
    /// Distance entre la ligne de base et le haut de l'image.
    pub top: f32,
    /// Largeur de l'image.
    pub width: usize,
    /// Opacité de chaque pixel, ligne par ligne.
    pub image: Vec<u8>,
}

const TITLES: &[u8] = include_bytes!("../polices/bricolage-800.ttf");
/// Au-delà de cette taille, en pixels, les courbes habituelles montrent leurs angles.
const GIANT: f32 = 200.0;

/// Les polices, et les lettres déjà calculées.
pub struct Fonts {
    regular: Font,
    semi_bold: Font,
    extra_bold: Font,
    mono: Font,
    /// Les titres aux courbes plus fines, lus au premier très grand chiffre.
    giant: Option<Font>,
    /// Rangées par numéro de lettre dans la police : sa taille est donc limitée, même
    /// si un programme affiche n'importe quoi.
    cache: HashMap<(Face, u16, u32), Glyph>,
}

impl Fonts {
    /// Lit les polices embarquées.
    ///
    /// # Errors
    ///
    /// Si l'une d'elles est illisible.
    pub fn load() -> Result<Self, &'static str> {
        let load = |data: &[u8]| Font::from_bytes(data, FontSettings::default());
        Ok(Self {
            regular: load(include_bytes!("../polices/bricolage-400.ttf"))?,
            semi_bold: load(include_bytes!("../polices/bricolage-600.ttf"))?,
            extra_bold: load(TITLES)?,
            mono: load(include_bytes!("../polices/atkinson-mono-400.ttf"))?,
            giant: None,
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
    #[must_use]
    pub fn baseline(&self, style: Style, scale: f32) -> f32 {
        let (ascent, descent) = self
            .font(style.face)
            .horizontal_line_metrics(style.size * scale)
            .map_or((style.size * scale, 0.0), |line| {
                (line.ascent, line.descent)
            });
        (style.line * scale - (ascent - descent)) / 2.0 + ascent
    }

    /// Vrai si la police a une lettre pour ce signe.
    #[must_use]
    pub fn has(&self, face: Face, c: char) -> bool {
        self.font(face).lookup_glyph_index(c) != 0
    }

    /// Lettre à la taille `px`, en pixels.
    pub fn glyph(&mut self, face: Face, c: char, px: f32) -> &Glyph {
        let index = self.font(face).lookup_glyph_index(c);
        let key = (face, index, px.to_bits());
        if !self.cache.contains_key(&key) {
            if face == Face::ExtraBold && px > GIANT && self.giant.is_none() {
                let settings = FontSettings {
                    scale: 2.0 * GIANT,
                    ..FontSettings::default()
                };
                self.giant = Font::from_bytes(TITLES, settings).ok();
            }
            let giant = self.giant.as_ref();
            let giant = giant.filter(|_| face == Face::ExtraBold && px > GIANT);
            let font = giant.unwrap_or_else(|| self.font(face));
            let (metrics, image) = font.rasterize_indexed(index, px);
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
