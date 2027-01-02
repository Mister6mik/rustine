//! Un fichier de musique : ce qu'il dit de lui, sa pochette, et son son. Il vient de l'extérieur :
//! tout peut y être faux.

use std::{fs::File, path::Path};

use appli::audio::Converter;
use serde::{Deserialize, Serialize};
use symphonia::{
    core::{
        codecs::audio::{AudioDecoder, AudioDecoderOptions},
        common::Limit,
        errors::Error,
        formats::{FormatOptions, FormatReader, SeekMode, SeekTo, TrackType, probe::Hint},
        io::{MediaSourceStream, MediaSourceStreamOptions},
        meta::{MetadataOptions, StandardTag},
        units::{Time, TimeBase},
    },
    default::{get_codecs, get_probe},
};

/// Une pochette plus lourde n'est pas lue.
const HEAVIEST: usize = 8 << 20;
/// Lettres gardées d'un nom.
const LONGEST: usize = 160;
/// Morceaux illisibles de suite avant d'abandonner un fichier.
const PATIENCE: u32 = 200;

/// Ce qu'un fichier dit de lui. Ce qu'il ne dit pas reste vide.
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq, Serialize)]
pub struct Tags {
    pub title: String,
    pub artist: String,
    pub album: String,
    /// L'artiste de tout le disque.
    pub band: String,
    /// Place sur le disque : sa face, puis son rang.
    pub place: (u64, u64),
    pub seconds: u32,
}

type Reader = Box<dyn FormatReader>;

fn open(path: &Path, heaviest: Limit) -> Result<Reader, Error> {
    let source = MediaSourceStream::new(
        Box::new(File::open(path)?),
        MediaSourceStreamOptions::default(),
    );
    let mut hint = Hint::new();
    if let Some(extension) = path.extension().and_then(|end| end.to_str()) {
        hint.with_extension(extension);
    }
    let meta = MetadataOptions::default().limit_visual_bytes(heaviest);
    get_probe().probe(&hint, source, FormatOptions::default(), meta)
}

fn clean(text: &str) -> String {
    let letters = text.chars().filter(|c| !c.is_control()).take(LONGEST);
    letters.collect::<String>().trim().to_owned()
}

/// Lit ce que dit ce fichier. `None` s'il ne peut pas être joué.
pub fn tags(path: &Path) -> Option<Tags> {
    let mut reader = open(path, Limit::Maximum(HEAVIEST)).ok()?;
    Tune::new(open(path, Limit::Maximum(0)).ok()?)?;
    let track = reader.default_track(TrackType::Audio)?;
    let length = track
        .time_base
        .zip(track.duration)
        .and_then(|(base, length)| base.calc_duration(length));
    let mut tags = Tags {
        seconds: length.map_or(0, |time| u32::try_from(time.as_secs()).unwrap_or(0)),
        ..Tags::default()
    };
    let mut metadata = reader.metadata();
    let Some(revision) = metadata.skip_to_latest() else {
        return Some(tags);
    };
    let tracks = revision.per_track.iter().flat_map(|t| &t.metadata.tags);
    for tag in revision.media.tags.iter().chain(tracks) {
        match &tag.std {
            Some(StandardTag::TrackTitle(text)) => tags.title = clean(text),
            Some(StandardTag::Artist(text)) if tags.artist.is_empty() => tags.artist = clean(text),
            Some(StandardTag::Album(text)) => tags.album = clean(text),
            Some(StandardTag::AlbumArtist(text)) => tags.band = clean(text),
            Some(StandardTag::DiscNumber(number)) => tags.place.0 = *number,
            Some(StandardTag::TrackNumber(number)) => tags.place.1 = *number,
            _ => {}
        }
    }
    Some(tags)
}

/// L'image rangée dans ce fichier, telle quelle.
pub fn cover(path: &Path) -> Option<Box<[u8]>> {
    let mut reader = open(path, Limit::Maximum(HEAVIEST)).ok()?;
    let mut metadata = reader.metadata();
    let revision = metadata.skip_to_latest()?;
    let tracks = revision.per_track.iter().flat_map(|t| &t.metadata.visuals);
    let mut visuals = revision.media.visuals.iter().chain(tracks);
    visuals
        .find(|visual| visual.data.len() <= HEAVIEST)
        .map(|visual| visual.data.clone())
}

/// Un fichier qu'on joue.
pub struct Tune {
    reader: Reader,
    decoder: Box<dyn AudioDecoder>,
    track: u32,
    base: TimeBase,
    /// Seconde du dernier morceau décodé.
    pub place: f64,
    raw: Vec<i16>,
    converter: Converter,
    samples: Vec<i16>,
}

impl Tune {
    pub fn open(path: &Path) -> Option<Self> {
        Self::new(open(path, Limit::Maximum(0)).ok()?)
    }

    fn new(reader: Reader) -> Option<Self> {
        let track = reader.default_track(TrackType::Audio)?;
        let codec = track.codec_params.as_ref()?.audio()?;
        let options = AudioDecoderOptions::default();
        let decoder = get_codecs().make_audio_decoder(codec, &options).ok()?;
        let rate = codec.sample_rate.and_then(TimeBase::try_from_recip);
        Some(Self {
            track: track.id,
            base: track.time_base.or(rate)?,
            reader,
            decoder,
            place: 0.0,
            raw: Vec::new(),
            converter: Converter::default(),
            samples: Vec::new(),
        })
    }

    /// Le morceau de son suivant, prêt pour la carte. `None` à la fin.
    pub fn next(&mut self) -> Option<&[i16]> {
        self.samples.clear();
        for _ in 0..PATIENCE {
            let packet = self.reader.next_packet().ok()??;
            if packet.track_id != self.track {
                continue;
            }
            let Ok(sound) = self.decoder.decode(&packet) else {
                continue;
            };
            let (rate, channels) = (sound.spec().rate(), sound.num_planes());
            sound.copy_to_vec_interleaved(&mut self.raw);
            if channels > 2 {
                // Les deux premières voies sont les côtés gauche et droit.
                let frames = self.raw.chunks_exact(channels);
                let sides = frames.filter_map(|frame| frame.get(..2)).flatten();
                self.raw = sides.copied().collect();
            }
            let channels = channels.min(2);
            self.converter
                .convert(&self.raw, rate, channels, &mut self.samples);
            if let Some(time) = self.base.calc_time(packet.pts) {
                self.place = time.as_secs_f64();
            }
            if !self.samples.is_empty() {
                return Some(&self.samples);
            }
        }
        None
    }

    /// Va à cette seconde. Sans effet si le fichier ne le permet pas, ou s'il est fini.
    pub fn seek(&mut self, seconds: f64) {
        let Some(time) = Time::try_from_secs_f64(seconds.max(0.0)) else {
            return;
        };
        let to = SeekTo::Time {
            time,
            track_id: Some(self.track),
        };
        if self.reader.seek(SeekMode::Coarse, to).is_ok() {
            self.decoder.reset();
            self.place = seconds;
        }
    }
}

/// Un fichier d'essai.
#[cfg(test)]
pub fn sample(name: &str) -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("samples")
        .join(name)
}

#[cfg(test)]
mod tests {
    use std::{env, fs, process};

    use super::*;

    /// Nombre de tours par seconde qu'on entend à gauche.
    fn pitch(samples: &[i16]) -> usize {
        let left: Vec<_> = samples.iter().step_by(2).skip(9600).take(48_000).collect();
        let pairs = left.iter().zip(left.iter().skip(1));
        pairs.filter(|(a, b)| ***a < 0 && ***b >= 0).count()
    }

    #[test]
    fn every_kind_of_file_is_read_and_heard() {
        for (name, title, album, place, seconds, hertz) in [
            ("grues.mp3", "Les grues dansent", "Quai 7", 2, 4, 440),
            ("train.flac", "Premier train", "Quai 7", 1, 2, 660),
            ("ecume.m4a", "Écume", "Marée haute", 0, 3, 550),
            ("galets.ogg", "Galets", "Marée haute", 2, 2, 330),
        ] {
            let tags = tags(&sample(name)).unwrap_or_default();
            assert_eq!((&*tags.title, &*tags.album), (title, album), "{name}");
            assert_eq!(tags.place.1, place, "{name}");
            assert!(tags.seconds.abs_diff(seconds) <= 1, "{name} : {tags:?}");

            let mut heard = Vec::new();
            if let Some(mut tune) = Tune::open(&sample(name)) {
                while let Some(samples) = tune.next() {
                    heard.extend(samples);
                }
                let gap = tune.place - f64::from(seconds);
                assert!(gap.abs() < 0.3, "{name} : {gap}");
            }
            if let Some(mut tune) = Tune::open(&sample(name)) {
                tune.seek(1.0);
                assert!(tune.next().is_some(), "{name}");
                assert!((tune.place - 1.0).abs() < 0.3, "{name} : {}", tune.place);
            }
            let length = heard.len() / 96;
            assert!(
                length.abs_diff(seconds as usize * 1000) < 120,
                "{name} : {length} ms"
            );
            assert!(
                pitch(&heard).abs_diff(hertz) <= 2,
                "{name} : {}",
                pitch(&heard)
            );
        }
    }

    #[test]
    fn only_some_files_have_a_cover() {
        let image = cover(&sample("grues.mp3")).unwrap_or_default();
        assert!(image.starts_with(&[0xff, 0xd8]));
        assert!(cover(&sample("train.flac")).is_none());
    }

    #[test]
    fn broken_files_do_no_harm() -> std::io::Result<()> {
        let path = env::temp_dir().join(format!("rustine-casse-{}.mp3", process::id()));
        for name in ["grues.mp3", "train.flac", "ecume.m4a", "galets.ogg"] {
            let whole = fs::read(sample(name))?;
            // Coupé, puis abîmé un octet sur cent.
            for cut in [0, 10, 300, whole.len() / 2] {
                fs::write(&path, whole.get(..cut).unwrap_or_default())?;
                let _ = (tags(&path), cover(&path));
            }
            for shift in 0..20 {
                let mut bytes = whole.clone();
                for byte in bytes.iter_mut().skip(shift * 5).step_by(97) {
                    *byte ^= 0x55;
                }
                fs::write(&path, &bytes)?;
                let _ = (tags(&path), cover(&path));
                if let Some(mut tune) = Tune::open(&path) {
                    while tune.next().is_some() {}
                    tune.seek(1.0);
                    let _ = tune.next();
                }
            }
        }
        fs::remove_file(path)
    }
}
