//! Le volet, tiré depuis la barre d'état : réglages rapides et alertes.

use appli::{
    canvas::{Canvas, Rect, WIDTH},
    icons,
    theme::{self, MARGIN},
    widgets::{Kind, Phase, TOUCH, Touch},
};
use commun::wifi::{self, Order};
use son::LOUDEST;

use crate::{
    alerts::Alerts,
    app::BAR,
    page::{Button, End, Gauge, Hit, Item, Page, Row},
    phone::Phone,
    settings::{release, slide, wifi_state},
};

/// Sous la page : la poignée et le bord.
const FOOT: f32 = 20.0;

/// Ce que fait un appui.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Action {
    Wifi,
    Apps,
    ClearAlerts,
    Settings,
    Home,
}

/// Ce que l'interface doit faire ensuite.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Wish {
    Close,
    Settings,
    /// Montrer les applis ouvertes.
    Apps,
    Home,
    /// Le volet a raccourci : ce qu'il couvrait est à redessiner.
    Redraw,
}

/// Le volet ouvert.
#[derive(Debug, Default)]
pub struct Shade {
    page: Page<Action>,
    /// Bas du volet.
    bottom: f32,
    start: Option<(usize, f32)>,
}

impl Shade {
    pub fn touch(&mut self, touch: Touch, phone: &mut Phone, alerts: &mut Alerts) -> Option<Wish> {
        let hit = self.page.touch(touch);
        match (touch.phase, self.start) {
            (Phase::Down, None) => self.start = Some((touch.finger, touch.at.y)),
            (Phase::Up, Some((finger, start))) if finger == touch.finger => {
                self.start = None;
                let outside = |y: f32| y < BAR || y >= self.bottom;
                if outside(start) && outside(touch.at.y) {
                    return Some(Wish::Close);
                }
            }
            _ => {}
        }
        match hit? {
            Hit::Slid(gauge, level) => slide(phone, gauge, level),
            Hit::Released(gauge) => release(phone, gauge),
            Hit::Chosen(Action::Wifi) => {
                let off = phone.wifi.as_ref().map(|state| state.phase) == Some(wifi::Phase::Off);
                let order = if off { Order::TurnOn } else { Order::TurnOff };
                // Un service absent se voit déjà à son état.
                let _ = order.send();
            }
            Hit::Chosen(Action::ClearAlerts) => {
                alerts.clear_all();
                return Some(Wish::Redraw);
            }
            Hit::Chosen(Action::Apps) => return Some(Wish::Apps),
            Hit::Chosen(Action::Settings) => return Some(Wish::Settings),
            Hit::Chosen(Action::Home) => return Some(Wish::Home),
        }
        None
    }

    /// Bas du volet, une fois dessiné.
    pub fn bottom(&self) -> f32 {
        self.bottom
    }

    /// Vrai si un doigt parti de cette hauteur ferme le volet en montant. Sinon, il fait
    /// défiler une longue liste d'alertes.
    pub fn follows(&self, start: f32) -> bool {
        !self.page.scrolls() || start >= self.bottom - FOOT - 12.0
    }

    /// `open` est le nombre d'applis ouvertes.
    pub fn draw(
        &mut self,
        canvas: &mut Canvas,
        phone: &Phone,
        (alerts, open): (&Alerts, usize),
        full: bool,
    ) {
        self.page.set(items(phone, alerts, open));
        if !full && !self.page.has_changed() {
            return;
        }
        // Il reste toujours de quoi toucher au-dessous.
        let most = canvas.height() - TOUCH - MARGIN - FOOT;
        let end = (BAR + self.page.height(canvas)).min(most);
        self.bottom = end + FOOT;
        self.page.draw(canvas, (BAR, end), full);
        canvas.fill(Rect::new(0.0, end, WIDTH, FOOT), theme::BACKGROUND);
        let handle = Rect::new((WIDTH - 48.0) / 2.0, end, 48.0, 4.0);
        canvas.rounded(handle, 2.0, theme::OUTLINE);
        canvas.fill(
            Rect::new(0.0, self.bottom - 2.0, WIDTH, 2.0),
            theme::OUTLINE,
        );
    }
}

fn items(phone: &Phone, alerts: &Alerts, open: usize) -> Vec<Item<Action>> {
    let wifi = phone.wifi.as_ref();
    let on = wifi.is_some_and(|state| state.phase != wifi::Phase::Off);
    let row = Row {
        action: wifi.map(|_| Action::Wifi),
        dim: wifi.is_none(),
        ..Row::reading("Wi-Fi", wifi_state(wifi))
    };
    let level = brightness_percent(phone);
    let mut rows = vec![row.icon(icons::WIFI).end(End::Switch(on))];
    if open > 0 {
        let s = if open > 1 { "s" } else { "" };
        let row = Row::new("Applis ouvertes", format!("{open} appli{s}"), Action::Apps);
        rows.push(row.icon(icons::WINDOWS).end(End::Open));
    }
    let mut items = vec![
        Item::Rows(rows),
        Item::Slider(Gauge::Brightness, level),
        Item::Slider(Gauge::Volume, volume_percent(phone)),
    ];
    let rows: Vec<_> = alerts
        .list()
        .map(|alert| Row::reading(alert.title.clone(), alert.words()).icon(alert.icon.clone()))
        .collect();
    if !rows.is_empty() {
        let (title, label) = ("Alertes".to_owned(), "Tout retirer");
        items.push(Item::HeadingButton(title, label, Action::ClearAlerts));
        items.push(Item::Rows(rows));
    }
    let button = |label, icon, action| Button {
        label,
        icon,
        kind: Kind::Secondary,
        action,
    };
    items.push(Item::Buttons(vec![
        button("Réglages", Some(icons::SETTINGS), Action::Settings),
        button("Accueil", None, Action::Home),
    ]));
    items
}

/// Volume, en pour cent.
pub fn volume_percent(phone: &Phone) -> u8 {
    phone.preferences().volume * (100 / LOUDEST)
}

/// Luminosité, en pour cent.
pub fn brightness_percent(phone: &Phone) -> u8 {
    let percent = u32::from(phone.brightness()) * 100 / 255;
    u8::try_from(percent).unwrap_or(100)
}
