//! L'écran : envoie la toile au framebuffer.
//!
//! L'écran passe par l'interface `fbdev` (`/dev/fb0`), que le noyau du Wiko fournit
//! encore. On écrit les pixels avec `write` : pas de mémoire partagée à gérer.

use std::{
    fs::{File, OpenOptions},
    io,
    os::{fd::AsRawFd, unix::fs::FileExt},
    path::Path,
};

use nix::libc::{c_char, c_ulong};

use appli::{canvas::Canvas, theme::Rgb};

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

/// L'écran ouvert, dans un format géré.
pub struct Display {
    file: File,
    var: VarInfo,
    line_length: u32,
    format: Format,
    /// Octets à envoyer, gardés pour ne pas réserver de la mémoire à chaque image.
    buffer: Vec<u8>,
}

impl Display {
    /// Ouvre l'écran et vérifie que son format est géré.
    pub fn open(device: &Path) -> io::Result<Self> {
        let file = OpenOptions::new().read(true).write(true).open(device)?;
        let (mut var, fix) = read_info(&file)?;
        // On dessine toujours dans la première page de la mémoire.
        var.xoffset = 0;
        var.yoffset = 0;
        let description = describe(&var, fix.line_length);
        let format = Format::new(&var, fix.line_length)
            .ok_or_else(|| io::Error::other(format!("format non gere : {description}")))?;
        crate::log::log(&format!("ecran : {description}"));
        Ok(Self {
            file,
            var,
            line_length: fix.line_length,
            format,
            buffer: Vec::new(),
        })
    }

    /// Largeur et hauteur, en pixels.
    pub fn size(&self) -> (usize, usize) {
        let size = |n: u32| usize::try_from(n).unwrap_or(0);
        (size(self.var.xres), size(self.var.yres))
    }

    /// Montre les lignes de la toile qui ont changé.
    ///
    /// Sans l'ioctl final, le Wiko garde l'ancienne image : il ne relit pas la mémoire seul.
    pub fn show(&mut self, canvas: &mut Canvas) -> io::Result<()> {
        let (rows, lines) = canvas.take_changes();
        if rows.is_empty() {
            return Ok(());
        }
        let line = usize::try_from(self.line_length).map_err(io::Error::other)?;
        self.buffer.resize(rows.len() * line, 0);
        for (bytes, pixels) in self.buffer.chunks_exact_mut(line).zip(lines) {
            let (places, _) = bytes.as_chunks_mut::<4>();
            for (place, pixel) in places.iter_mut().zip(pixels) {
                *place = self.format.encode(*pixel);
            }
        }
        let offset = u64::try_from(rows.start * line).map_err(io::Error::other)?;
        self.file.write_all_at(&self.buffer, offset)?;
        let mut var = self.var;
        // SAFETY: le descripteur est ouvert et `var` a la taille exacte attendue par
        // FBIOPAN_DISPLAY, qui peut la modifier mais n'en garde pas l'adresse.
        unsafe { ioctl::pan_display(self.file.as_raw_fd(), &raw mut var) }?;
        Ok(())
    }
}

/// Format de l'écran, pour le journal.
fn describe(var: &VarInfo, line_length: u32) -> String {
    format!(
        "{}x{} (virtuel {}x{}), {} bits, ligne {line_length} octets, r{} v{} b{} a{}/{}",
        var.xres,
        var.yres,
        var.xres_virtual,
        var.yres_virtual,
        var.bits_per_pixel,
        var.red.offset,
        var.green.offset,
        var.blue.offset,
        var.transp.offset,
        var.transp.length
    )
}

/// Place de chaque couleur dans un pixel de 32 bits.
#[derive(Clone, Copy, Debug)]
struct Format {
    offsets: [u32; 3],
    /// Bits sans couleur, laissés à 1 : l'opacité éventuelle est donc totale.
    opaque: u32,
}

impl Format {
    /// `None` si l'écran n'est pas en 32 bits avec 8 bits par couleur, ou si ses
    /// dimensions sont incohérentes.
    fn new(var: &VarInfo, line_length: u32) -> Option<Self> {
        let fields = [var.red, var.green, var.blue];
        let sizes = 1..=8192;
        let supported = var.bits_per_pixel == 32
            && sizes.contains(&var.xres)
            && sizes.contains(&var.yres)
            && (var.xres * 4..=1 << 16).contains(&line_length)
            && fields.iter().all(|f| f.length == 8 && f.offset <= 24);
        supported.then(|| {
            let offsets = fields.map(|field| field.offset);
            Self {
                offsets,
                opaque: !offsets.iter().fold(0, |bits, offset| bits | 0xff << offset),
            }
        })
    }

    fn encode(self, color: Rgb) -> [u8; 4] {
        let mut pixel = self.opaque;
        for (offset, value) in self.offsets.into_iter().zip(color) {
            pixel |= u32::from(value) << offset;
        }
        pixel.to_ne_bytes()
    }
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

#[cfg(test)]
mod tests {
    use super::{Bitfield, Format, VarInfo};

    const LINE: u32 = 736 * 4;

    /// Écran du Wiko, tel que lu sur le téléphone : rouge en premier.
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
            red: field(0),
            green: field(8),
            blue: field(16),
            transp: field(24),
            ..VarInfo::default()
        }
    }

    #[test]
    fn follows_the_channel_order_of_the_screen() {
        let mut var = wiko();
        let encode = |var: &VarInfo| Format::new(var, LINE).map(|f| f.encode([1, 2, 3]));
        assert_eq!(encode(&var), Some([1, 2, 3, 0xff]));
        (var.red.offset, var.blue.offset) = (16, 0);
        assert_eq!(encode(&var), Some([3, 2, 1, 0xff]));
    }

    #[test]
    fn rejects_unsupported_or_absurd_screens() {
        assert!(Format::new(&VarInfo::default(), 0).is_none());
        assert!(Format::new(&wiko(), 720).is_none(), "ligne trop courte");
        assert!(
            Format::new(&wiko(), u32::MAX).is_none(),
            "ligne trop longue"
        );
        let change = |change: fn(&mut VarInfo)| {
            let mut var = wiko();
            change(&mut var);
            Format::new(&var, LINE)
        };
        assert!(change(|var| var.bits_per_pixel = 16).is_none());
        assert!(change(|var| var.xres = u32::MAX).is_none());
        assert!(change(|var| var.red.length = 5).is_none());
    }
}
