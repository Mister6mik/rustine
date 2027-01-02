//! État du téléphone : heure, batterie, USB et luminosité.

use std::{
    fs::{self, File},
    io,
    path::{Path, PathBuf},
    time::Instant,
};

use commun::{Reading, backlights, battery, contacts, modem, wifi};
use nix::{
    sys::signal::{Signal, kill},
    unistd::Pid,
};

use crate::{
    access::{Grants, Right},
    alarms::{self, Alarms},
    app::Place,
    code::{self, Code, Tries},
    desk::{self, Desk},
    files,
    log::log,
    packages::data_is_mounted,
    preferences::{self, Preferences},
    updates::Updates,
    version_page,
};
use appli::protocol::RECEIVED;
use appli::{
    canvas::Rect,
    clock::Clock,
    theme::{Color, GLUE, Look, VALVE},
};
use son::{LOUDEST, Player, Sound};

/// Luminosité la plus basse au réglage : l'écran doit rester lisible.
pub const BRIGHTNESS_MIN: u8 = 16;

/// Ce que fait l'antenne du réseau mobile.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Antenna {
    #[default]
    Off,
    /// Allumée, mais sans réseau ou sans carte.
    Alone,
    /// Un réseau, et la force de son signal, de 0 à 4.
    Found(u8),
}

/// Ce que montre la barre d'état.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Status {
    pub clock: Clock,
    pub battery: Option<Reading>,
    /// Vrai si un ordinateur a reconnu le port USB.
    pub usb: bool,
    /// Vrai si le Wi-Fi est connecté.
    pub wifi: bool,
    pub mobile: Antenna,
    /// Vrai si une appli écoute le micro.
    pub microphone: bool,
}

/// Comment arrêter le téléphone.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stop {
    PowerOff,
    Reboot,
    /// Redémarrer vers fastboot, pour installer une nouvelle version.
    Fastboot,
}

/// Ce qu'un écran demande à l'interface, et qui arrête le téléphone.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Errand {
    /// À confirmer par l'utilisateur.
    Stop(Stop),
    /// Redémarrer avec la version téléchargée : l'écran a déjà prévenu.
    Install,
    /// Revenir à cette version, à confirmer.
    GoBack(u32),
    /// Ouvrir l'appli de ce numéro, qui grandit depuis cette place.
    Open(usize, Option<Rect>),
    /// Ouvrir cet écran des réglages.
    Settings(Place),
    /// Ouvrir le journal.
    Journal,
}

/// Ce qu'on entend en continu.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Playing {
    #[default]
    Nothing,
    App,
}

/// Le téléphone, tel que l'interface le voit.
#[derive(Debug, Default)]
pub struct Phone {
    pub status: Status,
    pub errand: Option<Errand>,
    pub updates: Updates,
    /// Les applis, et ce qui est sur l'accueil.
    pub desk: Desk,
    /// Les réveils, confiés par leur appli.
    pub alarms: Alarms,
    backlights: Vec<PathBuf>,
    /// Luminosité à rétablir si l'écran est éteint.
    asleep: Option<u8>,
    /// Luminosité à rétablir après un signal lumineux, ou après l'assombrissement qui
    /// annonce la veille.
    usual: Option<u8>,
    dimmed: bool,
    /// État du Wi-Fi. `None` si son service ne tourne pas.
    pub wifi: Option<wifi::State>,
    /// État de la puce mobile. `None` si son service ne tourne pas.
    pub modem: Option<modem::State>,
    preferences: Preferences,
    /// Le fichier des réglages est lu, ou n'a plus à l'être.
    loaded: bool,
    /// Les réglages sont gardés d'un démarrage à l'autre.
    lasting: bool,
    /// Code de verrouillage, s'il y en a un, et essais ratés.
    code: Option<Code>,
    tries: Tries,
    /// Applis qui ont demandé internet, et réponses.
    grants: Grants,
    /// Applis qui ont demandé les fichiers reçus, et réponses.
    readers: Grants,
    /// Applis qui ont demandé le micro, et réponses.
    listeners: Grants,
    /// Joue les sons. `None` tant que rien n'a sonné.
    player: Option<Player>,
    /// Ce qu'on entend en continu.
    playing: Playing,
}

impl Phone {
    pub fn new() -> Self {
        let mut phone = Self::with_backlights(backlights(Path::new("/sys/class")));
        phone.updates = Updates::new();
        phone.update();
        phone
    }

    pub fn with_backlights(backlights: Vec<PathBuf>) -> Self {
        Self {
            backlights,
            ..Self::default()
        }
    }

    /// Relit l'état. Renvoie `true` s'il a changé.
    pub fn update(&mut self) -> bool {
        // `/data` est montée un peu après le lancement de l'interface.
        if !self.loaded && data_is_mounted() {
            self.loaded = true;
            self.lasting = true;
            self.code = Code::read(Path::new(code::FILE));
            self.updates.open(Path::new(versions::FOLDER));
            self.alarms.open(Path::new(alarms::FILE));
            self.desk.open(Path::new(desk::FILE));
            let answers = |right: Right| Grants::read(Path::new(right.file())).unwrap_or_default();
            self.grants = answers(Right::Internet);
            self.readers = answers(Right::Files);
            self.listeners = answers(Right::Microphone);
            if let Err(e) = files::prepare(Path::new(RECEIVED)) {
                log(&format!("fichiers recus : {e}"));
            }
            if let Err(e) = files::prepare_book(Path::new(contacts::FOLDER)) {
                log(&format!("carnet : {e}"));
            }
            if let Ok(text) = fs::read_to_string(preferences::FILE) {
                self.preferences = Preferences::parse(&text);
            } else if self.preferences != Preferences::default() {
                // Un choix fait avant l'ouverture de `/data` n'a pas pu être gardé.
                self.set_preferences(self.preferences);
            }
        }
        self.wifi = wifi::State::read();
        self.modem = modem::State::read();
        let status = Status {
            clock: Clock::now(),
            // La tension bouge sans arrêt et la barre ne la montre pas.
            battery: battery(Path::new("/sys/class/power_supply")).map(|reading| Reading {
                microvolts: None,
                ..reading.steadied(self.status.battery.as_ref())
            }),
            usb: usb_connected(),
            microphone: self.status.microphone,
            mobile: (self.modem.as_ref())
                .filter(|state| state.phase == modem::Phase::On)
                .map_or(Antenna::Off, |state| {
                    let signal = state.network.as_ref().map(|network| network.signal);
                    signal.map_or(Antenna::Alone, Antenna::Found)
                }),
            wifi: (self.wifi.as_ref()).is_some_and(|state| state.phase == wifi::Phase::Connected),
        };
        self.updates.tick(status.wifi, version_page::now());
        let changed = status != self.status;
        self.status = status;
        changed
    }

    pub fn preferences(&self) -> Preferences {
        self.preferences
    }

    /// Change les réglages, et les garde s'il y a où les écrire.
    pub fn set_preferences(&mut self, wanted: Preferences) {
        self.preferences = wanted;
        if data_is_mounted()
            && let Err(e) = wanted.save(Path::new(preferences::FILE))
        {
            log(&format!("reglages : {e}"));
        }
    }

    pub fn grants(&self, right: Right) -> &Grants {
        match right {
            Right::Internet => &self.grants,
            Right::Files => &self.readers,
            Right::Microphone => &self.listeners,
        }
    }

    fn grants_mut(&mut self, right: Right) -> &mut Grants {
        match right {
            Right::Internet => &mut self.grants,
            Right::Files => &mut self.readers,
            Right::Microphone => &mut self.listeners,
        }
    }

    /// Donne ou retire un droit à une appli, et garde la réponse.
    pub fn grant(&mut self, right: Right, id: &str, name: &str, allowed: bool) {
        let answer = if allowed { "oui" } else { "non" };
        log(&format!("{} pour {id} : {answer}", right.name()));
        self.grants_mut(right).set(id, name, allowed);
        self.save_grants(right);
    }

    /// Oublie ce qui a été répondu à cette appli.
    pub fn forget_grant(&mut self, id: &str) {
        for right in Right::ALL {
            self.grants_mut(right).forget(id);
            self.save_grants(right);
        }
    }

    fn save_grants(&self, right: Right) {
        if data_is_mounted()
            && let Err(e) = self.grants(right).save(Path::new(right.file()))
        {
            log(&format!("autorisations : {e}"));
        }
    }

    /// Vrai quand `/data` est ouverte.
    pub fn is_open(&self) -> bool {
        self.loaded
    }

    pub fn code(&self) -> Option<&Code> {
        self.code.as_ref()
    }

    /// Change ou retire le code.
    pub fn set_code(&mut self, wanted: Option<Code>) -> io::Result<()> {
        if data_is_mounted() {
            let path = Path::new(code::FILE);
            match wanted {
                Some(code) => code.save(path)?,
                None => fs::remove_file(path)?,
            }
        }
        self.code = wanted;
        Ok(())
    }

    /// Essais ratés depuis le dernier bon code.
    pub fn tries(&self) -> Tries {
        self.tries
    }

    /// Vrai si c'est le bon code, et s'il n'y a pas à attendre.
    pub fn try_code(&mut self, digits: &str) -> bool {
        let now = Instant::now();
        let Some(code) = self.code.filter(|_| self.tries.wait(now).is_none()) else {
            return self.code.is_none();
        };
        let right = code.matches(digits);
        if right {
            self.tries = Tries::default();
        } else {
            self.tries.miss(now);
            self.vibrate(200);
        }
        right
    }

    /// Vrai au tout premier démarrage. Sans endroit où le noter, on n'en parle pas.
    pub fn is_new(&self) -> bool {
        self.lasting && !self.preferences.welcomed
    }

    /// Version qui vient d'arriver, tant que l'utilisateur ne l'a pas vue.
    pub fn new_version(&self) -> Option<u32> {
        let running = self.updates.running()?;
        let unseen = self.lasting && running > self.preferences.version;
        unseen.then_some(running)
    }

    /// Couleurs et taille du texte du moment.
    pub fn look(&self) -> Look {
        self.preferences.look(self.status.clock.is_day())
    }

    /// Fait vibrer le téléphone, si l'utilisateur le veut bien.
    pub fn vibrate(&self, milliseconds: u16) {
        if self.preferences.vibration {
            log(&format!("vibration {milliseconds} ms"));
            vibrate(milliseconds);
        }
    }

    /// La même chaque seconde, pour un réveil : sans une ligne au journal à chaque fois.
    pub fn throb(&self, milliseconds: u16) {
        if self.preferences.vibration {
            vibrate(milliseconds);
        }
    }

    /// Joue un son au volume choisi.
    pub fn play(&mut self, sound: Sound) {
        if self.lasting {
            self.play_at(sound, self.preferences.volume);
        }
    }

    fn player(&mut self) -> Option<&Player> {
        if self.player.is_none() {
            // Une carte absente ou occupée n'empêche rien d'autre.
            let started = Player::start(|e| log(&format!("son : {e}")));
            self.player = started.inspect_err(|e| log(&format!("son : {e}"))).ok();
        }
        self.player.as_ref()
    }

    /// Retient si une appli écoute le micro. Renvoie `true` si cela change.
    pub fn set_listening(&mut self, listening: bool) -> bool {
        std::mem::replace(&mut self.status.microphone, listening) != listening
    }

    /// Fait entendre ce qu'une appli envoie dans ce tuyau, ou plus rien.
    pub fn listen(&mut self, pipe: Option<File>) {
        self.playing = if pipe.is_some() {
            Playing::App
        } else {
            Playing::Nothing
        };
        let volume = self.preferences.volume;
        if let Some(player) = self.player() {
            player.set_volume(volume);
            player.listen(pipe);
        }
    }

    /// Joue un son à ce volume, même si l'utilisateur a coupé les sons.
    pub fn play_at(&mut self, sound: Sound, volume: u8) {
        if volume == 0 {
            return;
        }
        if let Some(player) = self.player() {
            player.play(sound, volume);
        }
    }

    /// Change le volume, sans encore le garder : un curseur en demande beaucoup de suite.
    pub fn set_volume(&mut self, volume: u8) {
        self.preferences.volume = volume.min(LOUDEST);
        if let Some(player) = &self.player {
            player.set_volume(self.preferences.volume);
        }
    }

    /// Garde le volume choisi, et le fait entendre.
    pub fn keep_volume(&mut self) {
        self.set_preferences(self.preferences);
        log(&format!("volume {}", self.preferences.volume));
        // Ce qu'une appli joue dit déjà si c'est fort.
        if self.playing == Playing::Nothing {
            self.play(Sound::Blip);
        }
    }

    /// Un cran de plus ou de moins, pour les boutons de volume.
    pub fn step_volume(&mut self, up: bool) {
        let volume = self.preferences.volume;
        self.set_volume(if up {
            volume.saturating_add(1)
        } else {
            volume.saturating_sub(1)
        });
        self.keep_volume();
    }

    /// Sans vibration, un signal se voit : l'écran passe à sa pleine luminosité, jusqu'au
    /// prochain geste.
    pub fn flash(&mut self) {
        if !self.preferences.vibration && !self.is_asleep() {
            self.usual = Some(self.brightness());
            self.dimmed = false;
            self.write(u8::MAX);
        }
    }

    /// Assombrit l'écran : la veille approche.
    pub fn dim(&mut self) {
        if !self.dimmed && !self.is_asleep() {
            let level = self.brightness();
            self.usual = Some(level);
            self.dimmed = true;
            self.write((level / 4).max(4));
        }
    }

    /// Rend à l'écran sa luminosité habituelle. Renvoie vrai s'il était assombri.
    pub fn stop_signal(&mut self) -> bool {
        if let Some(level) = self.usual.take() {
            self.write(level);
        }
        std::mem::take(&mut self.dimmed)
    }

    pub fn is_asleep(&self) -> bool {
        self.asleep.is_some()
    }

    pub fn brightness(&self) -> u8 {
        self.asleep.or(self.usual).unwrap_or_else(|| {
            self.backlights
                .iter()
                .find_map(|path| fs::read_to_string(path).ok()?.trim().parse().ok())
                .unwrap_or(128)
        })
    }

    pub fn set_brightness(&mut self, level: u8) {
        if !self.is_asleep() {
            self.stop_signal();
            self.write(level.max(BRIGHTNESS_MIN));
        }
    }

    pub fn sleep(&mut self) {
        self.stop_signal();
        if !self.is_asleep() {
            self.asleep = Some(self.brightness().max(BRIGHTNESS_MIN));
            self.write(0);
            log("ecran eteint");
        }
    }

    pub fn wake(&mut self) {
        if let Some(level) = self.asleep.take() {
            self.write(level);
            log("ecran rallume");
        }
    }

    fn write(&self, level: u8) {
        for path in &self.backlights {
            // Rien de mieux à faire qu'ignorer un écran qui refuse.
            let _ = fs::write(path, level.to_string());
        }
    }
}

/// État particulier de la batterie, et sa couleur. `None` s'il n'y a rien à signaler.
pub fn battery_state(battery: &Reading) -> Option<(&'static str, Color)> {
    if battery.charging {
        Some(("en charge", VALVE))
    } else if is_low(battery) {
        Some(("faible, à brancher", GLUE))
    } else {
        None
    }
}

/// Vrai s'il faut brancher le téléphone.
pub fn is_low(battery: &Reading) -> bool {
    !battery.charging && battery.percent < 20
}

/// Demande l'arrêt à l'init, comme les commandes `poweroff` et `reboot`.
pub fn stop(stop: Stop) {
    let signal = match stop {
        Stop::PowerOff => Signal::SIGUSR2,
        Stop::Reboot => Signal::SIGTERM,
        Stop::Fastboot => Signal::SIGQUIT,
    };
    log(&format!("arret demande : {stop:?}"));
    if let Err(e) = kill(Pid::from_raw(1), signal) {
        log(&format!("arret impossible : {e}"));
    }
}

/// Fait vibrer le téléphone, une seconde au plus.
fn vibrate(milliseconds: u16) {
    let time = milliseconds.min(1000).to_string();
    let led = Path::new("/sys/class/leds/vibrator");
    // Rien de mieux à faire qu'ignorer un téléphone sans vibreur.
    let _ = fs::write(led.join("state"), "1")
        .and_then(|()| fs::write(led.join("duration"), &time))
        .and_then(|()| fs::write(led.join("activate"), "1"));
}

fn usb_connected() -> bool {
    fs::read_dir("/sys/class/udc")
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|port| fs::read_to_string(port.path().join("state")).ok())
        .any(|state| state.trim() == "configured")
}

#[cfg(test)]
mod tests {
    use std::{env, fs, process};

    use super::{LOUDEST, Phone};

    #[test]
    fn a_silent_phone_shines_until_it_is_touched() -> std::io::Result<()> {
        let path = env::temp_dir().join(format!("rustine-signal-{}", process::id()));
        fs::write(&path, "100")?;
        let mut phone = Phone::with_backlights(vec![path.clone()]);
        phone.flash();
        assert_eq!(fs::read_to_string(&path)?, "100", "la vibration suffit");
        phone.preferences.vibration = false;
        phone.sleep();
        phone.wake();
        phone.flash();
        phone.flash();
        assert_eq!(fs::read_to_string(&path)?, "255");
        phone.sleep();
        phone.wake();
        assert_eq!(fs::read_to_string(&path)?, "100");
        phone.dim();
        phone.dim();
        assert_eq!(fs::read_to_string(&path)?, "25");
        assert_eq!(phone.brightness(), 100);
        assert!(phone.stop_signal() && !phone.stop_signal());
        assert_eq!(fs::read_to_string(&path)?, "100");
        fs::remove_file(path)
    }

    #[test]
    fn volume_stays_within_bounds() {
        let mut phone = Phone::default();
        for (up, last) in [(true, LOUDEST), (false, 0)] {
            for _ in 0..20 {
                phone.step_volume(up);
            }
            assert_eq!(phone.preferences().volume, last);
        }
    }

    #[test]
    fn brightness_is_kept_while_asleep_and_never_black() -> std::io::Result<()> {
        let path = env::temp_dir().join(format!("rustine-lumiere-{}", process::id()));
        fs::write(&path, "200\n")?;
        let mut phone = Phone::with_backlights(vec![path.clone()]);
        phone.set_brightness(255);
        assert_eq!(fs::read_to_string(&path)?, "255");
        phone.set_brightness(223);
        phone.sleep();
        assert_eq!(fs::read_to_string(&path)?, "0");
        phone.set_brightness(255);
        phone.sleep();
        assert_eq!(fs::read_to_string(&path)?, "0", "écran éteint");
        phone.wake();
        assert_eq!(fs::read_to_string(&path)?, "223");
        phone.set_brightness(0);
        assert_eq!(fs::read_to_string(&path)?, "16", "jamais noir au réglage");
        fs::remove_file(path)
    }
}
