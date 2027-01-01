//! Couleurs du thème « nuit » du design system.

/// Rouge, vert, bleu.
pub type Rgb = [u8; 3];

/// Fond de l'écran.
pub const BACKGROUND: Rgb = [0x14, 0x17, 0x1a];
/// Tuiles, listes et plateau.
pub const SURFACE: Rgb = [0x1e, 0x23, 0x27];
/// Éléments posés sur une surface.
pub const SURFACE_HIGH: Rgb = [0x2a, 0x30, 0x36];
/// Trait fin entre deux éléments.
pub const LINE: Rgb = [0x3a, 0x42, 0x49];
/// Bord d'un bouton secondaire.
pub const OUTLINE: Rgb = [0x87, 0x92, 0x9a];
/// Texte.
pub const TEXT: Rgb = [0xee, 0xf2, 0xf4];
/// Texte secondaire.
pub const TEXT_SOFT: Rgb = [0xaa, 0xb5, 0xbd];
/// La pastille : elle marque ce qui est actif, jamais un décor.
pub const PATCH: Rgb = [0xff, 0x6b, 0x2c];
/// Texte posé sur une pastille.
pub const ON_PATCH: Rgb = BACKGROUND;
/// Batterie faible.
pub const GLUE: Rgb = [0xff, 0xd2, 0x3f];
/// En charge, USB branché.
pub const VALVE: Rgb = [0x5c, 0xc8, 0xde];
/// Action qui perd quelque chose.
pub const DANGER: Rgb = [0xff, 0xa3, 0xb1];

/// Rayon des touches.
pub const RADIUS_SMALL: f32 = 6.0;
/// Rayon des tuiles et des boutons.
pub const RADIUS: f32 = 14.0;
/// Marge des côtés de l'écran.
pub const MARGIN: f32 = 16.0;
