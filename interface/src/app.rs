//! Ce que l'interface attend d'une appli, intégrée ou installée.
//!
//! L'interface dessine la barre d'état et l'en-tête : on peut ainsi toujours sortir.
//! L'appli occupe le reste.

use std::{fs::File, os::fd::BorrowedFd, time::Instant};

use appli::{
    alarm::Alarm,
    canvas::Canvas,
    icons::Icon,
    protocol::{About, Activity, Header, Media, Needs, Outcome, Wanted},
    theme::Look,
    widgets::Touch,
};

use crate::{
    access::{Right, Rights},
    packages::Package,
    phone::Phone,
};

/// Encoche du Wiko : zone invisible, centrée en haut de l'écran.
#[cfg(test)]
pub const NOTCH_WIDTH: f32 = 96.0;
const NOTCH_HEIGHT: f32 = 32.0;

/// Hauteur de la barre d'état, qui occupe les deux côtés de l'encoche.
pub const BAR: f32 = NOTCH_HEIGHT.max(32.0);

/// Haut de la zone d'une appli, sous la barre d'état et l'en-tête (56).
pub const TOP: f32 = BAR + 56.0;

/// Ce qu'une appli demande à l'interface.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Request {
    /// Dire que l'appli s'est arrêtée sans qu'on le lui demande. Vrai si elle travaillait.
    Crashed(bool),
    /// Vibrer, en millisecondes.
    Vibrate(u16),
    /// Jouer la sonnerie, une fois.
    Ring,
    /// Passer au premier plan et rallumer l'écran.
    Forward,
    /// Montrer ce qu'on peut faire de l'appli de ce numéro.
    Sheet(usize),
    /// Revenir à l'accueil, si l'appli est affichée.
    Home,
    /// Obtenir ce droit, pour cette raison.
    Access(Right, String),
    /// Une demande du magasin.
    Store(Order),
    /// Les réveils qui doivent sonner.
    Alarms(Vec<Alarm>),
    /// Oublier le réveil repoussé.
    Unsnooze,
    /// Passer au branchement suivant du micro.
    Rewire,
    /// Changer le volume, et le garder si c'est vrai.
    Volume(u8, bool),
}

/// Ce que demande le magasin.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Order {
    /// Demander à l'utilisateur s'il veut cette appli de la liste.
    Ask(Wanted),
    /// Installer le paquet téléchargé, qui vient de là.
    Install(String),
    /// Retirer l'appli de cet identifiant, l'ouvrir, ou dire ce qu'on en sait.
    Remove(String),
    Open(String),
    About(String),
    /// Ouvrir les réglages du Wi-Fi.
    Wifi,
}

/// Un écran des réglages, ouvert depuis un autre endroit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    Wifi,
    /// Le réseau mobile.
    Mobile,
    /// Le code de la carte SIM.
    Sim,
    Display,
    /// La version de Rustine.
    Version,
    Sound,
    Sleep,
    Code,
    Access,
    Battery,
    /// Ranger l'accueil.
    Arrange,
}

/// Une appli de l'écran d'accueil.
pub trait App {
    fn name(&self) -> &str;
    fn icon(&self) -> Icon;

    /// Son paquet, si elle n'est pas intégrée à l'interface.
    fn package(&self) -> Option<&Package> {
        None
    }

    /// Vrai si l'utilisateur la trouve sur l'accueil et dans la liste des applis.
    fn is_listed(&self) -> bool {
        true
    }

    fn header(&self) -> Header {
        Header::new(self.name())
    }

    /// Vrai si l'appli est ouverte même cachée : sa tuile porte alors une pastille.
    fn is_running(&self) -> bool {
        self.activity().is_some()
    }

    /// Ce qu'elle fait en ce moment, même cachée.
    fn activity(&self) -> Option<Activity> {
        None
    }

    /// Ce qu'elle demande à l'écran quand elle est affichée.
    fn needs(&self) -> Needs {
        Needs::default()
    }

    /// Ce qu'elle a enregistré, en une phrase. Peut être vide.
    fn kept(&self) -> String {
        String::new()
    }

    /// Arrête l'appli, et oublie ce qu'elle faisait.
    fn quit(&mut self) {}

    /// Relance sans l'afficher une appli qui s'est arrêtée en plein travail.
    fn relaunch(&mut self) {}

    /// Va à cet écran, si l'appli l'a. Elle vient d'être ouverte.
    fn go_to(&mut self, place: Place) {
        let _ = place;
    }

    /// Les couleurs ou la taille du texte ont changé. `height` est celle de l'écran. Un
    /// dessin complet suit.
    fn set_look(&mut self, look: Look, height: f32) {
        let _ = (look, height);
    }

    /// Dit à l'appli ce qu'elle peut faire. Elle redémarre si cela change pour son programme.
    fn set_access(&mut self, rights: Rights) {
        let _ = rights;
    }

    /// Redit un refus à une appli qui demande encore.
    fn refuse(&mut self, right: Right) {
        let _ = right;
    }

    /// Dit au magasin où en est ce qu'il demandait.
    fn packages_changed(&mut self, outcome: Outcome) {
        let _ = outcome;
    }

    /// Répond au magasin sur une appli.
    fn describe(&mut self, about: About) {
        let _ = about;
    }

    /// Dit à l'appli Réveil quand un réveil repoussé sonnera de nouveau.
    fn snoozed(&mut self, at: Option<i64>) {
        let _ = at;
    }

    /// Ce qu'elle fait entendre.
    fn media(&self) -> Media {
        Media::Off
    }

    /// Le tuyau où lire ce qu'elle joue.
    fn sound(&self) -> Option<File> {
        None
    }

    /// Vrai si elle veut écouter le micro.
    fn listens(&self) -> bool {
        false
    }

    /// Le tuyau où écrire ce qu'entend le micro. `None` sans accord.
    fn voice(&self) -> Option<File> {
        None
    }

    /// Lui dit qu'elle n'entend plus rien.
    fn deafen(&mut self) {}

    /// Lui dit de jouer, ou de se mettre en pause.
    fn set_playing(&mut self, play: bool) {
        let _ = play;
    }

    /// Lui dit le volume du téléphone, de 0 à 10.
    fn set_volume(&mut self, volume: u8) {
        let _ = volume;
    }

    /// L'appli va être affichée.
    fn open(&mut self) {}

    /// L'appli n'est plus affichée.
    fn close(&mut self) {}

    /// L'écran s'éteint, ou une question couvre l'appli.
    fn sleep(&mut self) {}

    /// L'appli est de nouveau visible.
    fn wake(&mut self) {}

    /// Flèche retour. Renvoie `false` s'il faut revenir à l'accueil.
    fn back(&mut self) -> bool {
        false
    }

    /// Action de l'en-tête.
    fn action(&mut self) {}

    fn touch(&mut self, touch: Touch, phone: &mut Phone);

    /// Dessine ce qui a changé, ou tout si `full`. La zone est alors déjà effacée.
    fn draw(&mut self, canvas: &mut Canvas, phone: &Phone, full: bool);

    /// Moment où `tick` doit être appelé.
    fn deadline(&self) -> Option<Instant> {
        None
    }

    fn tick(&mut self) {}

    /// Descripteur à surveiller : `read` est appelé quand il est lisible.
    fn descriptor(&self) -> Option<BorrowedFd<'_>> {
        None
    }

    fn read(&mut self) {}

    /// Demandes faites depuis le dernier appel.
    fn take_requests(&mut self) -> Vec<Request> {
        Vec::new()
    }
}
