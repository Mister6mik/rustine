//! Écran : le symbole de Rustine et des disques de couleur.
//!
//! L'écran passe par l'interface `fbdev` (`/dev/fb0`), que le noyau du Wiko fournit
//! encore. On écrit les pixels avec `write` : pas de mémoire partagée à gérer.

use std::{
    fs::{File, OpenOptions},
    io,
    ops::Range,
    os::{fd::AsRawFd, unix::fs::FileExt},
    path::Path,
};

use nix::libc::{c_char, c_ulong};

/// Couleurs du thème « nuit » : rouge, vert, bleu.
pub type Rgb = [u8; 3];
const BACKGROUND: Rgb = [0x14, 0x17, 0x1a];
const TEXT: Rgb = [0xee, 0xf2, 0xf4];
const PATCH: Rgb = [0xff, 0x6b, 0x2c];

/// Le symbole est dessiné sur une grille de 64.
const GRID: i64 = 64;
/// Échantillons par pixel et par axe, pour adoucir les bords.
const SAMPLES: i64 = 4;

/// Place d'une couleur dans un pixel (`struct fb_bitfield`).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
struct Bitfield {
    offset: u32,
    length: u32,
    msb_right: u32,
}

/// Réglages modifiables de l'écran (`struct fb_var_screeninfo`).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
struct VarInfo {
    xres: u32,
    yres: u32,
    xres_virtual: u32,
    yres_virtual: u32,
    xoffset: u32,
    yoffset: u32,
    bits_per_pixel: u32,
    grayscale: u32,
    red: Bitfield,
    green: Bitfield,
    blue: Bitfield,
    transp: Bitfield,
    nonstd: u32,
    activate: u32,
    /// Dimensions physiques, cadences et champs réservés, rendus tels quels au noyau.
    rest: [u32; 18],
}

/// Caractéristiques fixes de l'écran (`struct fb_fix_screeninfo`).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
struct FixInfo {
    id: [c_char; 16],
    smem_start: c_ulong,
    smem_len: u32,
    kind: u32,
    type_aux: u32,
    visual: u32,
    xpanstep: u16,
    ypanstep: u16,
    ywrapstep: u16,
    line_length: u32,
    mmio_start: c_ulong,
    mmio_len: u32,
    accel: u32,
    capabilities: u16,
    reserved: [u16; 2],
}

// Les ioctl copient exactement ces tailles : une erreur ici écraserait la pile.
const _: () = assert!(size_of::<VarInfo>() == 160);
#[cfg(target_pointer_width = "32")]
const _: () = assert!(size_of::<FixInfo>() == 68);
#[cfg(target_pointer_width = "64")]
const _: () = assert!(size_of::<FixInfo>() == 80);

mod ioctl {
    use super::{FixInfo, VarInfo};
    nix::ioctl_read_bad!(get_var, 0x4600, VarInfo);
    nix::ioctl_read_bad!(get_fix, 0x4602, FixInfo);
    nix::ioctl_readwrite_bad!(pan_display, 0x4606, VarInfo);
}

/// L'écran, prêt à recevoir des dessins.
///
/// On dessine dans une copie en mémoire : chaque rafraîchissement n'envoie ainsi les
/// lignes modifiées qu'une fois, même si des dizaines de disques se recouvrent.
pub struct Display {
    file: File,
    var: VarInfo,
    line_length: u32,
    image: Vec<u8>,
    /// Lignes modifiées depuis le dernier rafraîchissement.
    dirty: Range<usize>,
}

impl Display {
    /// Ouvre l'écran et vérifie que son format est géré.
    pub fn open(device: &Path) -> io::Result<Self> {
        let file = OpenOptions::new().read(true).write(true).open(device)?;
        let (mut var, fix) = read_info(&file)?;
        // On dessine toujours dans la première page de la mémoire.
        var.xoffset = 0;
        var.yoffset = 0;
        let mut display = Self {
            file,
            var,
            line_length: fix.line_length,
            image: Vec::new(),
            dirty: 0..0,
        };
        let description = display.description();
        display.image = render(&display.var, display.line_length)
            .ok_or_else(|| io::Error::other(format!("format non gere : {description}")))?;
        Ok(display)
    }

    /// Format de l'écran, pour le journal.
    pub fn description(&self) -> String {
        let var = &self.var;
        format!(
            "{}x{} (virtuel {}x{}), {} bits, ligne {} octets, r{} v{} b{} a{}/{}",
            var.xres,
            var.yres,
            var.xres_virtual,
            var.yres_virtual,
            var.bits_per_pixel,
            self.line_length,
            var.red.offset,
            var.green.offset,
            var.blue.offset,
            var.transp.offset,
            var.transp.length
        )
    }

    /// Efface l'écran et dessine le symbole de Rustine.
    pub fn logo(&mut self) -> io::Result<()> {
        self.image = render(&self.var, self.line_length)
            .ok_or_else(|| io::Error::other("format non gere"))?;
        self.dirty = 0..usize::MAX;
        self.refresh()
    }

    /// Convertit une position en 65536es de l'écran en pixels.
    pub fn locate(&self, x: u32, y: u32) -> (u32, u32) {
        let scale = |part: u32, size: u32| {
            let pixel = (u64::from(part) * u64::from(size)) >> 16;
            u32::try_from(pixel).unwrap_or(0).min(size - 1)
        };
        (scale(x, self.var.xres), scale(y, self.var.yres))
    }

    /// Dessine un disque plein, coupé au bord de l'écran. Visible après `refresh`.
    pub fn disc(&mut self, x: u32, y: u32, radius: u32, color: Rgb) {
        let Some(pixel) = encode(&self.var, color) else {
            return;
        };
        let index = |n: u32| usize::try_from(n).unwrap_or(usize::MAX);
        let (top, bottom) = (
            y.saturating_sub(radius),
            (y + radius + 1).min(self.var.yres),
        );
        for row in top..bottom {
            let dy = row.abs_diff(y);
            let half = (radius * radius - dy * dy).isqrt();
            let columns = index(x.saturating_sub(half))..index((x + half + 1).min(self.var.xres));
            let line = self
                .image
                .chunks_exact_mut(index(self.line_length))
                .nth(index(row));
            let pixels = line.and_then(|line| line.as_chunks_mut().0.get_mut(columns));
            if let Some(pixels) = pixels {
                pixels.fill(pixel);
            }
        }
        let (top, bottom) = (index(top), index(bottom));
        self.dirty = if self.dirty.is_empty() {
            top..bottom
        } else {
            self.dirty.start.min(top)..self.dirty.end.max(bottom)
        };
    }

    /// Montre ce qui a été dessiné.
    ///
    /// Sans cet appel, le Wiko garde l'ancienne image : il ne relit pas la mémoire seul.
    pub fn refresh(&mut self) -> io::Result<()> {
        let rows = std::mem::take(&mut self.dirty);
        if rows.is_empty() {
            return Ok(());
        }
        let line = usize::try_from(self.line_length).unwrap_or(usize::MAX);
        let start = rows.start.saturating_mul(line).min(self.image.len());
        let end = rows.end.saturating_mul(line).min(self.image.len());
        let offset = u64::try_from(start).unwrap_or(u64::MAX);
        self.file
            .write_all_at(self.image.get(start..end).unwrap_or_default(), offset)?;
        let mut var = self.var;
        // SAFETY: le descripteur est ouvert et `var` a la taille exacte attendue par
        // FBIOPAN_DISPLAY, qui peut la modifier mais n'en garde pas l'adresse.
        unsafe { ioctl::pan_display(self.file.as_raw_fd(), &raw mut var) }?;
        Ok(())
    }
}

/// Vrai si l'écran est en 32 bits, de taille raisonnable et cohérent.
fn supported(var: &VarInfo, line_length: u32) -> bool {
    let sizes = 1..=8192;
    var.bits_per_pixel == 32
        && sizes.contains(&var.xres)
        && sizes.contains(&var.yres)
        && (var.xres * 4..=1 << 16).contains(&line_length)
        && encode(var, BACKGROUND).is_some()
}

fn read_info(file: &File) -> io::Result<(VarInfo, FixInfo)> {
    let mut var = VarInfo::default();
    let mut fix = FixInfo::default();
    // SAFETY: le descripteur est ouvert, et chaque structure a la taille exacte que
    // l'ioctl remplit. Toutes les valeurs de bits y sont valides (entiers seulement).
    unsafe {
        ioctl::get_var(file.as_raw_fd(), &raw mut var)?;
        ioctl::get_fix(file.as_raw_fd(), &raw mut fix)?;
    }
    Ok((var, fix))
}

/// Calcule une page entière. `None` si le format de l'écran n'est pas géré.
fn render(var: &VarInfo, line_length: u32) -> Option<Vec<u8>> {
    if !supported(var, line_length) {
        return None;
    }
    let (width, height) = (i64::from(var.xres), i64::from(var.yres));
    let line = usize::try_from(line_length).ok()?;
    let row_bytes = usize::try_from(var.xres).ok()? * 4;
    let background = encode(var, BACKGROUND)?;
    // 192 unités sur une dalle de 360 par 780, comme dans la maquette.
    let side = (width * 192 / 360).min(height * 192 / 780);
    let (left, top) = ((width - side) / 2, (height - side) / 2);

    let mut image = Vec::new();
    for y in 0..height {
        for x in 0..width {
            let (sx, sy) = (x - left, y - top);
            let inside = (0..side).contains(&sx) && (0..side).contains(&sy);
            let pixel = if inside {
                encode(var, symbol(sx, sy, side))?
            } else {
                background
            };
            image.extend_from_slice(&pixel);
        }
        image.resize(image.len() + line - row_bytes, 0);
    }
    Some(image)
}

/// Couleur moyenne d'un pixel du symbole, dont le côté mesure `side` pixels.
fn symbol(x: i64, y: i64, side: i64) -> Rgb {
    let mut sum = [0_u32; 3];
    for j in 0..SAMPLES {
        for i in 0..SAMPLES {
            // Une unité de la grille vaut `unit` : tout reste en nombres entiers.
            let unit = 2 * SAMPLES * side;
            let at = |p: i64, k: i64| (2 * (p * SAMPLES + k) + 1) * GRID;
            let color = color_at(at(x, i), at(y, j), unit);
            for (total, channel) in sum.iter_mut().zip(color) {
                *total += u32::from(channel);
            }
        }
    }
    sum.map(|total| u8::try_from(total / 16).unwrap_or(u8::MAX))
}

/// Les trois formes du symbole, de la plus haute à la plus basse.
fn color_at(x: i64, y: i64, unit: i64) -> Rgb {
    let within = |cx: i64, cy: i64, radius: i64| {
        let (dx, dy, r) = (x - cx, y - cy, radius * unit);
        dx * dx + dy * dy <= r * r
    };
    if within(39 * unit, 19 * unit, 13) {
        PATCH
    } else if within(39 * unit, 19 * unit, 17) {
        BACKGROUND
    } else if within(
        // Point le plus proche du rectangle intérieur : arrondit les coins de 6.
        x.clamp(18 * unit, 32 * unit),
        y.clamp(12 * unit, 52 * unit),
        6,
    ) {
        TEXT
    } else {
        BACKGROUND
    }
}

/// Range une couleur selon le format de l'écran. `None` si une couleur n'a pas 8 bits.
fn encode(var: &VarInfo, color: Rgb) -> Option<[u8; 4]> {
    // Les bits sans couleur restent à 1 : l'opacité éventuelle est donc totale.
    let mut pixel = u32::MAX;
    for (field, value) in [var.red, var.green, var.blue].into_iter().zip(color) {
        if field.length != 8 || field.offset > 24 {
            return None;
        }
        pixel &= !(0xff << field.offset);
        pixel |= u32::from(value) << field.offset;
    }
    Some(pixel.to_ne_bytes())
}

#[cfg(test)]
mod tests {
    use super::{BACKGROUND, Bitfield, PATCH, Rgb, TEXT, VarInfo, render};

    const LINE: u32 = 736 * 4;

    fn wiko() -> VarInfo {
        let field = |offset| Bitfield {
            offset,
            length: 8,
            msb_right: 0,
        };
        VarInfo {
            xres: 720,
            yres: 1560,
            bits_per_pixel: 32,
            red: field(16),
            green: field(8),
            blue: field(0),
            transp: field(24),
            ..VarInfo::default()
        }
    }

    /// Pixel situé au point (`x`, `y`) de la grille de 64 du symbole.
    fn at(image: &[u8], x: usize, y: usize) -> Option<&[u8]> {
        let start = (588 + y * 6) * LINE as usize + (168 + x * 6) * 4;
        image.get(start..start + 4)
    }

    fn bgra([r, g, b]: Rgb) -> [u8; 4] {
        [b, g, r, 0xff]
    }

    #[test]
    fn draws_the_three_shapes_at_the_design_position() -> Result<(), &'static str> {
        let image = render(&wiko(), LINE).ok_or("format refusé")?;
        assert_eq!(image.len(), LINE as usize * 1560);
        for (x, y, color) in [
            (20, 45, TEXT),
            (39, 19, PATCH),
            (39, 34, BACKGROUND), // entre le disque et le rectangle
            (12, 6, BACKGROUND),  // coin arrondi
            (50, 50, BACKGROUND),
        ] {
            assert_eq!(at(&image, x, y), Some(&bgra(color)[..]), "({x}, {y})");
        }
        Ok(())
    }

    #[test]
    fn follows_the_channel_order_of_the_screen() -> Result<(), &'static str> {
        let mut var = wiko();
        (var.red.offset, var.blue.offset) = (0, 16);
        let image = render(&var, LINE).ok_or("format refusé")?;
        let [r, g, b] = PATCH;
        assert_eq!(at(&image, 39, 19), Some(&[r, g, b, 0xff][..]));
        Ok(())
    }

    #[test]
    fn rejects_unsupported_or_absurd_screens() {
        assert!(render(&VarInfo::default(), 0).is_none());
        let mut var = wiko();
        var.bits_per_pixel = 16;
        assert!(render(&var, LINE).is_none());
        assert!(render(&wiko(), 720).is_none(), "ligne trop courte");
        assert!(render(&wiko(), u32::MAX).is_none(), "ligne trop longue");
        let mut var = wiko();
        var.xres = u32::MAX;
        assert!(render(&var, u32::MAX).is_none());
    }
}
