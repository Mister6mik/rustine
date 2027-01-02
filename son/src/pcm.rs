//! Sortie et entrée son ALSA (`/dev/snd/pcmC0D0p`, `/dev/snd/pcmC0D1c`). Structures de `include/uapi/sound/asound.h`.

use std::{
    ffi::{c_long, c_ulong},
    fs::{File, OpenOptions},
    io,
    os::{fd::AsRawFd, unix::fs::OpenOptionsExt},
    path::Path,
};

use nix::{
    errno::Errno,
    fcntl::{FcntlArg, OFlag, fcntl},
};

/// Échantillons par seconde.
pub const RATE: u16 = 48_000;
pub const CHANNELS: usize = 2;
/// Trames écrites à la fois : 21 millisecondes. Le pilote du Wiko veut des blocs entiers.
pub const PERIOD: usize = 1024;
/// Blocs dans la mémoire de la carte.
pub const PERIODS: usize = 4;

const ACCESS_INTERLEAVED: u32 = 3;
const FORMAT_S16_LE: u32 = 2;
const SUBFORMAT_STANDARD: u32 = 0;

/// Un ensemble de valeurs possibles (`struct snd_mask`).
type Mask = [u32; 8];

/// Un intervalle (`struct snd_interval`).
#[repr(C)]
#[derive(Clone, Copy)]
struct Interval {
    min: u32,
    max: u32,
    flags: u32,
}

const ANYTHING: Interval = Interval {
    min: 0,
    max: u32::MAX,
    flags: 0,
};
/// La valeur est un nombre entier.
const INTEGER: u32 = 1 << 2;

fn exactly(value: u32) -> Interval {
    Interval {
        min: value,
        max: value,
        flags: INTEGER,
    }
}

/// `struct snd_pcm_hw_params`.
#[repr(C)]
struct Hardware {
    flags: u32,
    /// Accès, format, variante du format.
    masks: [Mask; 3],
    reserved_masks: [Mask; 5],
    /// Bits par échantillon, bits par trame, voies, fréquence, durée du bloc, trames du bloc,
    /// octets du bloc, blocs, puis la mémoire : durée, trames, octets, et l'horloge.
    intervals: [Interval; 12],
    reserved_intervals: [Interval; 9],
    wanted: u32,
    changed: u32,
    info: u32,
    bits: u32,
    rate_numerator: u32,
    rate_denominator: u32,
    fifo: c_ulong,
    reserved: [u8; 64],
}

/// `struct snd_xferi`.
#[repr(C)]
struct Transfer {
    result: c_long,
    buffer: *mut i16,
    frames: c_ulong,
}

// Les ioctl copient exactement ces tailles.
#[cfg(target_pointer_width = "32")]
const _: () = assert!(size_of::<Hardware>() == 604 && size_of::<Transfer>() == 12);
#[cfg(target_pointer_width = "64")]
const _: () = assert!(size_of::<Hardware>() == 608 && size_of::<Transfer>() == 24);

mod ioctl {
    use super::{Hardware, Transfer};
    nix::ioctl_readwrite!(hardware, b'A', 0x11, Hardware);
    nix::ioctl_none!(prepare, b'A', 0x40);
    nix::ioctl_none!(stop, b'A', 0x43);
    nix::ioctl_write_ptr!(write, b'A', 0x50, Transfer);
    nix::ioctl_read!(read, b'A', 0x51, Transfer);
}

fn mask(value: u32) -> Mask {
    let mut mask = [0; 8];
    if let Some(first) = mask.first_mut() {
        *first = 1 << value;
    }
    mask
}

/// Ouvre une carte pour deux voies de 16 bits.
fn open(device: &Path, options: &mut OpenOptions) -> io::Result<File> {
    // Sans cela, l'ouverture attendrait qu'un autre programme ait fini.
    let file = options
        .custom_flags(OFlag::O_NONBLOCK.bits())
        .open(device)?;
    fcntl(&file, FcntlArg::F_SETFL(OFlag::empty()))?;
    let number = |value: usize| u32::try_from(value).map_err(io::Error::other);
    let mut wanted = Hardware {
        flags: 0,
        masks: [
            mask(ACCESS_INTERLEAVED),
            mask(FORMAT_S16_LE),
            mask(SUBFORMAT_STANDARD),
        ],
        reserved_masks: [[0; 8]; 5],
        intervals: [
            exactly(16),
            exactly(16 * number(CHANNELS)?),
            exactly(number(CHANNELS)?),
            exactly(RATE.into()),
            ANYTHING,
            exactly(number(PERIOD)?),
            ANYTHING,
            exactly(number(PERIODS)?),
            ANYTHING,
            ANYTHING,
            ANYTHING,
            ANYTHING,
        ],
        reserved_intervals: [ANYTHING; 9],
        wanted: u32::MAX,
        changed: 0,
        info: 0,
        bits: 0,
        rate_numerator: 0,
        rate_denominator: 0,
        fifo: 0,
        reserved: [0; 64],
    };
    // SAFETY: le descripteur est ouvert et `wanted` a la taille attendue.
    unsafe { ioctl::hardware(file.as_raw_fd(), &raw mut wanted) }?;
    prepare(&file)?;
    Ok(file)
}

fn prepare(file: &File) -> io::Result<()> {
    // SAFETY: le descripteur est ouvert, et cet appel ne touche pas notre mémoire.
    unsafe { ioctl::prepare(file.as_raw_fd()) }?;
    Ok(())
}

fn stop(file: &File) {
    // SAFETY: comme `prepare`. Fermer suffirait : rien à faire d'une erreur.
    let _ = unsafe { ioctl::stop(file.as_raw_fd()) };
}

/// La sortie, prête à jouer deux voies de 16 bits.
#[derive(Debug)]
pub struct Output(File);

impl Output {
    pub fn open(device: &Path) -> io::Result<Self> {
        open(device, OpenOptions::new().write(true)).map(Self)
    }

    /// Joue un bloc. Attend qu'il y ait de la place.
    pub fn write(&self, block: &[i16; PERIOD * CHANNELS]) -> io::Result<()> {
        let mut rest = block.as_slice();
        let mut stumbles = 0;
        while !rest.is_empty() {
            let mut transfer = Transfer {
                result: 0,
                buffer: rest.as_ptr().cast_mut(),
                frames: c_ulong::try_from(rest.len() / CHANNELS).map_err(io::Error::other)?,
            };
            // SAFETY: `buffer` et `frames` décrivent `rest`, qui vit jusqu'après l'appel et que
            // le noyau ne fait que lire. Il écrit `result`, d'où un pointeur pris en `mut`.
            let done =
                unsafe { ioctl::write(self.0.as_raw_fd(), (&raw mut transfer).cast_const()) };
            match done {
                Ok(_) => {
                    let frames = usize::try_from(transfer.result).map_err(io::Error::other)?;
                    if frames == 0 {
                        return Err(io::ErrorKind::WriteZero.into());
                    }
                    rest = rest.get(frames * CHANNELS..).unwrap_or_default();
                }
                Err(Errno::EINTR) => {}
                // La carte a manqué de son : elle repart.
                Err(Errno::EPIPE) if stumbles < 3 => {
                    stumbles += 1;
                    prepare(&self.0)?;
                }
                Err(e) => return Err(e.into()),
            }
        }
        Ok(())
    }
}

impl Drop for Output {
    fn drop(&mut self) {
        stop(&self.0);
    }
}

/// L'entrée, prête à écouter deux voies de 16 bits.
#[derive(Debug)]
pub struct Input(File);

impl Input {
    pub fn open(device: &Path) -> io::Result<Self> {
        open(device, OpenOptions::new().read(true)).map(Self)
    }

    /// Écoute un bloc. Attend qu'il soit plein.
    pub fn read(&self, block: &mut [i16; PERIOD * CHANNELS]) -> io::Result<()> {
        let mut rest = block.as_mut_slice();
        let mut stumbles = 0;
        while !rest.is_empty() {
            let mut transfer = Transfer {
                result: 0,
                buffer: rest.as_mut_ptr(),
                frames: c_ulong::try_from(rest.len() / CHANNELS).map_err(io::Error::other)?,
            };
            // SAFETY: `buffer` et `frames` décrivent `rest`, que nous sommes seuls à tenir et
            // qui vit jusqu'après l'appel. Le noyau y écrit `frames` trames au plus.
            let done = unsafe { ioctl::read(self.0.as_raw_fd(), &raw mut transfer) };
            match done {
                Ok(_) => {
                    let frames = usize::try_from(transfer.result).map_err(io::Error::other)?;
                    if frames == 0 {
                        return Err(io::ErrorKind::UnexpectedEof.into());
                    }
                    rest = rest.get_mut(frames * CHANNELS..).unwrap_or_default();
                }
                Err(Errno::EINTR) => {}
                // Nous n'avons pas lu assez vite : elle repart.
                Err(Errno::EPIPE) if stumbles < 3 => {
                    stumbles += 1;
                    prepare(&self.0)?;
                }
                Err(e) => return Err(e.into()),
            }
        }
        Ok(())
    }
}

impl Drop for Input {
    fn drop(&mut self) {
        stop(&self.0);
    }
}
