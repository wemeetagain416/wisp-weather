//! What the plugin knows, and what it shows of it. No Windows and no network
//! here: `main.rs` carries the jobs out and brings the answers back.

use wisp_plugin_api::{
    self as api, Action, Button, Buttons, Card, DockView, Graph, HoverCard, HoverRow, Icon, LauncherItem,
    LauncherItems, Menu, MenuItem, Settings, Text,
};

use crate::forecast::{Forecast, Sky, Style, falls, sky, words};
use crate::icons::{Set, Shelf, tile};
use crate::local::Saved;
use crate::net::{Answer, Asker, Failed, Job, Order};
use crate::places::Place;
use crate::services::{Service, key_ok};

pub const REFRESH: u16 = 1;
pub const PAGE: u16 = 2;
pub const CREDIT: u16 = 3;

/// The service has new numbers every hour or so.
const EVERY: u64 = 30 * 60;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Units {
    #[default]
    City,
    Celsius,
    Fahrenheit,
}

/// Looking up the City setting.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
enum Search {
    #[default]
    Done,
    Asked,
    Unknown,
    /// No connection. To be asked again at this time.
    Later(u64),
}

/// Why there is no forecast yet.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Trouble {
    #[default]
    None,
    Offline,
    /// The service didn't take the API key.
    Refused,
}

/// What a launcher row does.
#[derive(Clone, Debug, PartialEq)]
pub enum Choice {
    Use(Box<Place>),
    Page,
    Credit,
    Nothing,
}

#[derive(Default)]
pub struct Weather {
    pub saved: Saved,
    pub clock24: bool,
    pub light: bool,
    /// Whether the settings are known. Nothing is fetched before.
    pub settled: bool,
    set: Set,
    service: Service,
    key: String,
    units: Units,
    small: bool,
    search: Search,
    /// When to fetch next, the last ticket, and whether that is still out.
    next: u64,
    ticket: u64,
    asked: bool,
    last: u64,
    failures: u32,
    trouble: Trouble,
    choices: Vec<Choice>,
}

/// `words` cut to fit `N` bytes. Never empty, which Wisp refuses.
pub fn text<const N: usize>(words: &str) -> Result<Text<N>, api::Error> {
    let words: String = words.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
    if words.len() <= N {
        return Text::new(if words.is_empty() { "\u{a0}" } else { &words });
    }
    let end = (0..=N - 3).rev().find(|end| words.is_char_boundary(*end)).unwrap_or(0);
    Text::new(&format!("{}\u{2026}", words[..end].trim_end()))
}

/// The wait after this many failures in a row, unless the service names one.
fn wait(failures: u32, failed: Failed) -> u64 {
    let own = [60, 120, 300, 900, 1_800][failures.min(4) as usize];
    failed.wait.map_or(own, |asked| asked.as_secs().clamp(own, 6 * 3_600))
}

impl Weather {
    pub fn new(saved: Saved, clock24: bool) -> Self {
        // A forecast from before a restart is as good as it is old.
        let next = saved.forecast.as_ref().map_or(0, |forecast| forecast.at + EVERY);
        Self { saved, clock24, next, ..Self::default() }
    }

    fn style(&self) -> Style {
        let fahrenheit = match self.units {
            Units::Celsius => false,
            Units::Fahrenheit => true,
            Units::City => self.saved.place.as_ref().is_some_and(Place::fahrenheit),
        };
        Style { fahrenheit, clock24: self.clock24 }
    }

    /// What has to be asked by now.
    pub fn jobs(&mut self, now: u64) -> Vec<Job> {
        let mut jobs = Vec::new();
        if !self.settled {
            return jobs;
        }
        if matches!(self.search, Search::Later(at) if at <= now) {
            self.search = Search::Asked;
            jobs.push(Job::Find(Asker::Setting, self.saved.typed.clone()));
        }
        // A clock that was set back must not put it off for good.
        let due = self.next <= now || self.next > now + 6 * 3_600;
        if let Some(place) = &self.saved.place
            && !self.asked
            && due
            && !self.lacks_key()
        {
            let place = place.clone();
            let key = if self.service.needs_key() { self.key.clone() } else { String::new() };
            self.ticket += 1;
            (self.asked, self.last) = (true, now);
            jobs.push(Job::Forecast(Order { ticket: self.ticket, place, service: self.service, key }));
        }
        jobs
    }

    /// Whether the service needs a key and what was typed can't be one.
    fn lacks_key(&self) -> bool {
        self.service.needs_key() && !key_ok(&self.key)
    }

    /// Asks again at once. An answer that is still out no longer counts.
    fn restart(&mut self) {
        (self.next, self.asked, self.failures, self.trouble) = (0, false, 0, Trouble::None);
    }

    /// The Refresh menu item. At most once a minute.
    pub fn refresh(&mut self, now: u64) {
        if now.abs_diff(self.last) >= 60 {
            self.next = 0;
        }
    }

    /// Takes the settings over. Returns whether there is something to save.
    pub fn settings(&mut self, settings: &Settings) -> bool {
        let mut changed = false;
        for (key, value) in settings.iter() {
            let Some(value) = value.as_text() else { continue };
            match (key, value) {
                ("icons", "outline") => self.set = Set::Outline,
                ("icons", "solid") => self.set = Set::Solid,
                ("icons", "pixel") => self.set = Set::Pixel,
                ("icons", _) => self.set = Set::Color,
                ("service", name) => self.service = Service::named(name),
                ("key", typed) if typed.trim() != self.key => {
                    self.key = typed.trim().to_owned();
                    // Wisp gives the key again at every start.
                    if self.settled {
                        self.restart();
                    }
                }
                ("units", "c") => self.units = Units::Celsius,
                ("units", "f") => self.units = Units::Fahrenheit,
                ("units", _) => self.units = Units::City,
                ("dock", choice) => self.small = choice == "small",
                // The setting counts when it changes. Until then a city picked
                // in the launcher stays.
                ("city", city) if city.trim() != self.saved.typed => {
                    self.saved.typed = city.trim().to_owned();
                    self.search = if self.saved.typed.is_empty() { Search::Done } else { Search::Later(0) };
                    changed = true;
                }
                _ => {}
            }
        }
        if self.saved.service != self.service.name() {
            // Before there was a choice, it was the first one.
            if !(self.saved.service.is_empty() && self.service == Service::Best) {
                self.saved.forecast = None;
                self.restart();
            }
            self.saved.service = self.service.name().to_owned();
            changed = true;
        }
        self.settled = true;
        // It was typed before the last restart, but never found.
        if self.search == Search::Done && self.saved.place.is_none() && !self.saved.typed.is_empty() {
            self.search = Search::Later(0);
        }
        changed
    }

    pub fn choose(&mut self, place: Place) {
        self.search = Search::Done;
        if self.saved.place.as_ref().is_none_or(|old| old.id != place.id) {
            self.saved.forecast = None;
            self.restart();
        }
        self.saved.place = Some(place);
    }

    /// Takes an answer in. Launcher rows come back for the query they answer.
    pub fn answered(&mut self, answer: Answer, now: u64) -> Result<Option<(u64, LauncherItems)>, api::Error> {
        match answer {
            Answer::Forecast(ticket, result) => {
                if !self.asked || ticket != self.ticket {
                    return Ok(None);
                }
                self.asked = false;
                match result {
                    Ok(forecast) => {
                        self.saved.forecast = Some(forecast);
                        (self.next, self.failures, self.trouble) = (now + EVERY, 0, Trouble::None);
                    }
                    Err(failed) if self.service.needs_key() && matches!(failed.status, 401 | 403) => {
                        // A new key can take a while to work.
                        (self.next, self.trouble) = (now + EVERY, Trouble::Refused);
                    }
                    Err(failed) => {
                        self.next = now + wait(self.failures, failed);
                        self.failures += 1;
                        self.trouble = Trouble::Offline;
                    }
                }
            }
            Answer::Found(Asker::Setting, asked, result) if asked == self.saved.typed => {
                match (self.search == Search::Asked, result) {
                    (false, _) => {}
                    (true, Ok(places)) => match places.into_iter().next() {
                        Some(place) => self.choose(place),
                        None => self.search = Search::Unknown,
                    },
                    (true, Err(failed)) => self.search = Search::Later(now + wait(0, failed)),
                }
            }
            Answer::Found(Asker::Setting, ..) => {}
            Answer::Found(Asker::Launcher(query), asked, result) => {
                return Ok(Some((query, self.found(&asked, result)?)));
            }
        }
        Ok(None)
    }

    // ------------------------------------------------------------- launcher

    /// Rows for what follows `weather`, or nothing if a city has to be looked
    /// up first.
    pub fn rows(&mut self, query: &str, now: u64) -> Result<Option<LauncherItems>, api::Error> {
        if query.trim().chars().count() > 1 {
            return Ok(None);
        }
        self.choices.clear();
        let mut items = LauncherItems::default();
        let style = self.style();
        let Some(place) = self.saved.place.clone() else {
            let picture = self.icon(Sky::Partly);
            self.row(&mut items, "Type your city", "For example: weather ottawa", picture, Choice::Nothing)?;
            return Ok(Some(items));
        };
        match self.forecast(now).cloned() {
            _ if self.lacks_key() || self.trouble == Trouble::Refused => {
                let home = self.service.home();
                let title = if self.key.is_empty() {
                    format!("Get a free API key at {home}")
                } else {
                    format!("{home} didn't accept the API key")
                };
                let picture = self.icon(Sky::Cloudy);
                self.row(
                    &mut items,
                    &title,
                    "Paste it in Wisp's Settings > Plugins > Weather",
                    picture,
                    Choice::Credit,
                )?;
            }
            Some(forecast) => {
                let title = format!(
                    "{} in {}, {}",
                    style.degrees(forecast.celsius),
                    place.name,
                    lower(words(forecast.code, forecast.day))
                );
                let mut about = format!("Feels like {}", style.degrees(forecast.feels));
                if let Some(coming) = forecast.coming(now, style) {
                    about = format!("{coming} \u{b7} {about}");
                }
                let picture = self.icon(sky(forecast.code, forecast.day));
                self.row(&mut items, &title, &about, picture, Choice::Page)?;
                for (name, day) in forecast.named_days(now).take(api::MAX_LAUNCHER_ITEMS - 2) {
                    let title = format!("{name}: {} / {}", style.degrees(day.high), style.degrees(day.low));
                    let mut about = words(day.code, true).to_owned();
                    if let Some(chance) = day.chance.filter(|chance| *chance >= 10) {
                        let of = if falls(day.code) { "" } else { " of rain or snow" };
                        about.push_str(&format!(", {chance}% chance{of}"));
                    }
                    let picture = self.icon(sky(day.code, true));
                    self.row(&mut items, &title, &about, picture, Choice::Page)?;
                }
            }
            None => {
                let picture = self.icon(Sky::Cloudy);
                self.row(&mut items, &place.short(), self.waiting(), picture, Choice::Page)?;
            }
        }
        let picture = self.icon(Sky::Partly);
        let about = "Type a city to change yours. Not for decisions about safety";
        self.row(&mut items, &self.credit(), about, picture, Choice::Credit)?;
        Ok(Some(items))
    }

    fn found(&mut self, asked: &str, result: Result<Vec<Place>, Failed>) -> Result<LauncherItems, api::Error> {
        self.choices.clear();
        let mut items = LauncherItems::default();
        let picture = self.icon(Sky::Partly);
        match result {
            Err(_) => {
                self.row(&mut items, "Can't look up cities now", "Check your connection", picture, Choice::Nothing)?
            }
            Ok(places) if places.is_empty() => {
                let title = format!("No city called \u{201c}{}\u{201d}", asked.trim());
                self.row(&mut items, &title, "Try only its name, or add the country", picture, Choice::Nothing)?;
            }
            Ok(places) => {
                for place in places.into_iter().take(api::MAX_LAUNCHER_ITEMS) {
                    let title = place.full();
                    self.row(
                        &mut items,
                        &title,
                        "Show its weather in the dock",
                        picture.clone(),
                        Choice::Use(place.into()),
                    )?;
                }
            }
        }
        Ok(items)
    }

    /// A row's action is its place in `choices`.
    fn row(
        &mut self,
        items: &mut LauncherItems,
        title: &str,
        about: &str,
        icon: Icon,
        choice: Choice,
    ) -> Result<(), api::Error> {
        let mut row = LauncherItem::new(text(title)?, self.choices.len() as u16);
        self.choices.push(choice);
        row.subtitle = Some(text(about)?);
        row.icon = Some(icon);
        items.push(row)
    }

    pub fn choice(&self, action: u16) -> Option<Choice> {
        self.choices.get(usize::from(action)).cloned()
    }

    // ----------------------------------------------------------------- dock

    /// The forecast, unless it says nothing about now any more.
    fn forecast(&self, now: u64) -> Option<&Forecast> {
        self.saved.forecast.as_ref().filter(|forecast| forecast.fresh(now))
    }

    /// Who the numbers on show are from.
    fn credit(&self) -> String {
        let general = self.saved.forecast.as_ref().is_some_and(|forecast| forecast.general);
        let service = if general { Service::Best } else { self.service };
        service.credit().to_owned()
    }

    pub const fn site(&self) -> &'static str {
        self.service.site()
    }

    /// The icons in use, which Wisp has to have first.
    pub const fn shelf(&self) -> Shelf {
        Shelf::new(self.set, self.light)
    }

    fn icon(&self, sky: Sky) -> Icon {
        Icon::Custom(self.shelf().id(sky as usize))
    }

    /// Why there are no numbers.
    fn waiting(&self) -> &'static str {
        match self.trouble {
            _ if self.lacks_key() && self.key.is_empty() => "Add your API key",
            _ if self.lacks_key() => "Check your API key",
            Trouble::Refused => "Check your API key",
            Trouble::Offline => "No connection",
            Trouble::None => "Loading\u{2026}",
        }
    }

    pub fn view(&self, now: u64) -> Result<DockView, api::Error> {
        let style = self.style();
        let place = self.saved.place.as_ref();
        let keyless = self.lacks_key() || self.trouble == Trouble::Refused;
        let forecast = self.forecast(now).filter(|_| !keyless);

        let mut menu = Menu::default();
        if place.is_some() {
            menu.push(MenuItem::new(Text::new("Refresh")?, Action::Plugin(REFRESH)))?;
            menu.push(MenuItem::new(Text::new("Full forecast on Yr")?, Action::Plugin(PAGE)))?;
        }
        menu.push(MenuItem::new(Text::new("Change city")?, Action::OpenLauncher))?;
        menu.push(MenuItem::Separator)?;
        menu.push(MenuItem::new(text(&self.credit())?, Action::Plugin(CREDIT)))?;

        let (sky, title, about) = match (place, forecast, &self.search) {
            (_, _, Search::Unknown) => {
                (Sky::Partly, "City not found".into(), format!("\u{201c}{}\u{201d}", self.saved.typed))
            }
            (None, _, Search::Done) => (Sky::Partly, "Weather".into(), "Choose your city".into()),
            (None, _, Search::Later(at)) if *at > 0 => (Sky::Cloudy, "Weather".into(), "No connection".into()),
            (None, ..) => (Sky::Partly, "Weather".into(), "Finding your city\u{2026}".into()),
            (Some(place), None, _) => (Sky::Cloudy, place.name.clone(), self.waiting().into()),
            (Some(_), Some(forecast), _) => (
                sky(forecast.code, forecast.day),
                style.degrees(forecast.celsius),
                forecast.coming(now, style).unwrap_or_else(|| words(forecast.code, forecast.day).into()),
            ),
        };
        // It opens on this plugin's own rows: the days ahead, or a city to type.
        let action = Some(Action::OpenLauncher);
        let numbers = forecast.is_some() && self.search != Search::Unknown;
        let tooltip = text(&format!("{title} \u{b7} {about}"))?;
        let mut view = if self.small && numbers {
            let mut buttons = Buttons::default();
            buttons.push(Button { icon: self.icon(sky), action, ..Button::default() })?;
            buttons.push(Button { icon: Icon::Label(text(&title)?), action, ..Button::default() })?;
            DockView::new(tooltip, buttons, menu)?
        } else {
            let card = Card {
                title: text(&title)?,
                subtitle: Some(text(&about)?),
                app: None,
                icon: None,
                art: Some(tile(self.set, sky)?),
                action,
                scroll: None,
                swipe: None,
                graph: None,
                layout: api::CardLayout::Full,
                indicator: false,
            };
            DockView::card_only(tooltip, card, menu)
        };
        if let (Some(place), Some(forecast), true) = (place, forecast, numbers) {
            view.hover = Some(self.hover(place, forecast, now)?);
        }
        Ok(view)
    }

    fn hover(&self, place: &Place, forecast: &Forecast, now: u64) -> Result<HoverCard, api::Error> {
        let style = self.style();
        let mut hover = HoverCard::new(text(&place.short())?);
        let sentence = format!(
            "{}, {}. Feels like {}.",
            style.degrees(forecast.celsius),
            lower(words(forecast.code, forecast.day)),
            style.degrees(forecast.feels)
        );
        hover.push(HoverRow::Line { text: text(&sentence)? })?;
        let coming = forecast.coming(now, style).unwrap_or_else(|| "Dry for the next 12 hours".into());
        hover.push(HoverRow::IconText { icon: self.icon(forecast.next_sky(now)), text: text(&coming)? })?;
        if let Some((points, low, high)) = forecast.graph(now) {
            hover.push(HoverRow::Graph {
                label: Text::new("Next 24 hours")?,
                value: text(&format!("{} to {}", style.degrees(low), style.degrees(high)))?,
                graph: Graph::new(&points)?,
            })?;
        }
        for (name, day) in forecast.named_days(now).take(4) {
            let mut line = format!("{name}  {} / {}", style.degrees(day.high), style.degrees(day.low));
            if let Some(chance) = day.chance.filter(|chance| *chance >= 30) {
                line.push_str(&format!("  \u{b7}  {chance}%"));
            }
            hover.push(HoverRow::IconText { icon: self.icon(sky(day.code, true)), text: text(&line)? })?;
        }
        let age = now.saturating_sub(forecast.at) / 3_600;
        let mut source = self.credit();
        if age > 0 {
            source.push_str(&format!(", {age} hr ago"));
        }
        hover.push(HoverRow::Line { text: text(&source)? })?;
        Ok(hover)
    }
}

fn lower(words: &str) -> String {
    words.to_lowercase()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::forecast::tests::{NOW, answer};
    use crate::places::tests::ottawa;
    use std::time::Duration;
    use wisp_plugin_api::SettingValue;

    fn forecast(code: u8, hours: &[u8]) -> Forecast {
        crate::forecast::open_meteo::parse(answer(code, hours, Some(60)).as_bytes(), NOW).unwrap()
    }

    fn settings(pairs: &[(&str, &str)]) -> Settings {
        let mut settings = Settings::default();
        for (key, value) in pairs {
            settings.push(key, SettingValue::text(value).unwrap()).unwrap();
        }
        settings
    }

    fn card(weather: &Weather, now: u64) -> (String, String) {
        let card = weather.view(now).unwrap().card.unwrap();
        (card.title.as_str().into(), card.subtitle.unwrap().as_str().into())
    }

    fn pair(title: &str, about: &str) -> (String, String) {
        (title.into(), about.into())
    }

    #[test]
    fn finds_the_city_and_fetches_its_weather() {
        let mut weather = Weather::default();
        assert_eq!(card(&weather, NOW), pair("Weather", "Choose your city"));
        assert!(weather.jobs(NOW).is_empty());
        assert!(weather.settings(&settings(&[("city", " Ottawa "), ("units", "auto"), ("dock", "card")])));
        assert_eq!(card(&weather, NOW), pair("Weather", "Finding your city\u{2026}"));
        assert!(matches!(&weather.jobs(NOW)[..], [Job::Find(Asker::Setting, city)] if city == "Ottawa"));
        assert!(weather.jobs(NOW).is_empty(), "asked once");
        // No connection: again after a minute.
        weather.answered(Answer::Found(Asker::Setting, "Ottawa".into(), Err(Failed::default())), NOW).unwrap();
        assert_eq!(card(&weather, NOW), pair("Weather", "No connection"));
        assert!(weather.jobs(NOW + 59).is_empty());
        assert_eq!(weather.jobs(NOW + 60).len(), 1);
        weather.answered(Answer::Found(Asker::Setting, "Ottawa".into(), Ok(vec![ottawa()])), NOW).unwrap();
        assert_eq!(card(&weather, NOW), pair("Ottawa", "Loading\u{2026}"));
        assert!(matches!(&weather.jobs(NOW)[..], [Job::Forecast(order)] if order.place.id == ottawa().id));
        weather.answered(Answer::Forecast(weather.ticket, Err(Failed::default())), NOW).unwrap();
        assert_eq!(card(&weather, NOW), pair("Ottawa", "No connection"));
        assert_eq!(weather.jobs(NOW + 60).len(), 1);
        weather.answered(Answer::Forecast(weather.ticket, Ok(forecast(3, &[3, 3, 73]))), NOW).unwrap();
        assert_eq!(card(&weather, NOW), pair("\u{2212}3\u{b0}", "Snow at 4 PM"));
        assert!(weather.jobs(NOW + EVERY - 1).is_empty());
        assert_eq!(weather.jobs(NOW + EVERY).len(), 1);
        // The same settings again change nothing.
        assert!(!weather.settings(&settings(&[("city", "Ottawa")])));
        // Hours without a connection: old numbers are not shown as new ones.
        weather.answered(Answer::Forecast(weather.ticket, Err(Failed::default())), NOW).unwrap();
        assert_eq!(card(&weather, NOW + 7 * 3_600), pair("Ottawa", "No connection"));
    }

    #[test]
    fn the_newest_choice_of_city_wins() {
        let mut weather = Weather::default();
        weather.settings(&settings(&[("city", "Nowhere")]));
        weather.jobs(NOW);
        weather.answered(Answer::Found(Asker::Setting, "Nowhere".into(), Ok(vec![])), NOW).unwrap();
        assert_eq!(card(&weather, NOW), pair("City not found", "\u{201c}Nowhere\u{201d}"));
        // From the launcher.
        weather.choose(ottawa());
        assert_eq!(card(&weather, NOW).0, "Ottawa");
        // After a restart the old setting comes in again and doesn't undo that.
        let mut weather = Weather::new(std::mem::take(&mut weather.saved), false);
        assert!(!weather.settings(&settings(&[("city", "Nowhere")])));
        assert!(matches!(&weather.jobs(NOW)[..], [Job::Forecast(_)]));
        // A late answer for a city that was replaced is dropped.
        let other = Place { id: 7, name: "Paris".into(), ..ottawa() };
        weather.choose(other);
        weather.answered(Answer::Forecast(weather.ticket, Ok(forecast(3, &[]))), NOW).unwrap();
        assert!(weather.saved.forecast.is_none());
        assert!(matches!(&weather.jobs(NOW)[..], [Job::Forecast(order)] if order.place.id == 7));
        // Typed, but the PC restarted before it was found.
        let mut weather = Weather::new(Saved { typed: "Ottawa".into(), ..Saved::default() }, false);
        weather.settings(&settings(&[("city", "Ottawa")]));
        assert_eq!(weather.jobs(NOW).len(), 1);
    }

    #[test]
    fn waits_as_long_as_the_service_asks() {
        assert_eq!([0, 1, 4, 99].map(|failures| wait(failures, Failed::default())), [60, 120, 1_800, 1_800]);
        assert_eq!(wait(0, Failed { wait: Some(Duration::from_secs(600)), ..Failed::default() }), 600);
        assert_eq!(wait(2, Failed { wait: Some(Duration::from_secs(1)), ..Failed::default() }), 300);
        let saved = Saved { place: Some(ottawa()), ..Saved::default() };
        let mut weather = Weather { saved, settled: true, ..Weather::default() };
        weather.jobs(NOW);
        weather.answered(Answer::Forecast(weather.ticket, Ok(forecast(3, &[]))), NOW).unwrap();
        weather.refresh(NOW + 30);
        assert!(weather.jobs(NOW + 30).is_empty(), "not twice a minute");
        weather.refresh(NOW + 61);
        assert_eq!(weather.jobs(NOW + 61).len(), 1);
    }

    #[test]
    fn the_popup_has_the_days_and_the_source() {
        let saved =
            Saved { place: Some(ottawa()), forecast: Some(forecast(71, &[71, 71, 71, 3, 3])), ..Saved::default() };
        let mut weather = Weather::new(saved, false);
        let lines = |weather: &Weather, now| {
            let hover = weather.view(now).unwrap().hover.unwrap();
            let rows = hover.rows().map(|row| match row {
                HoverRow::Line { text } | HoverRow::IconText { text, .. } => text.as_str().to_owned(),
                HoverRow::Graph { label, value, .. } => format!("{}: {}", label.as_str(), value.as_str()),
                _ => panic!("no such row"),
            });
            std::iter::once(hover.title.as_str().to_owned()).chain(rows).collect::<Vec<_>>()
        };
        assert_eq!(
            lines(&weather, NOW),
            [
                "Ottawa, Ontario",
                "\u{2212}3\u{b0}, light snow. Feels like \u{2212}8\u{b0}.",
                "Snow until 5 PM",
                "Next 24 hours: \u{2212}9\u{b0} to \u{2212}3\u{b0}",
                "Today  \u{2212}1\u{b0} / \u{2212}10\u{b0}  \u{b7}  80%",
                "Thursday  3\u{b0} / \u{2212}6\u{b0}",
                "Friday  0\u{b0} / \u{2212}13\u{b0}",
                "Saturday  5\u{b0} / 1\u{b0}",
                "Weather data by Open-Meteo.com",
            ]
        );
        weather.settings(&settings(&[("units", "f"), ("dock", "small")]));
        assert!(lines(&weather, NOW + 7_300)[1].starts_with("26\u{b0}"));
        assert!(lines(&weather, NOW + 7_300).last().unwrap().ends_with(", 2 hr ago"));
        let view = weather.view(NOW).unwrap();
        assert!(view.card.is_none());
        assert_eq!(view.buttons()[1].icon, Icon::Label(Text::new("26\u{b0}").unwrap()));
        weather.light = true;
        assert_eq!(
            weather.view(NOW).unwrap().buttons()[0].icon,
            Icon::Custom(Shelf::new(Set::Color, true).id(Sky::Snow as usize))
        );
    }

    #[test]
    fn the_launcher_shows_days_and_finds_cities() {
        let mut weather = Weather::default();
        let titles =
            |items: &LauncherItems| items.iter().map(|item| item.title.as_str().to_owned()).collect::<Vec<_>>();
        assert_eq!(titles(&weather.rows("", NOW).unwrap().unwrap()), ["Type your city"]);
        assert_eq!(weather.choice(0), Some(Choice::Nothing));
        assert!(weather.rows("ot", NOW).unwrap().is_none());
        let places = vec![ottawa(), Place { id: 9, ..ottawa() }];
        let found = Answer::Found(Asker::Launcher(4), "ot".into(), Ok(places));
        let (query, items) = weather.answered(found, NOW).unwrap().unwrap();
        assert_eq!((query, items.len(), titles(&items)[0].as_str()), (4, 2, "Ottawa, Ontario, Canada"));
        assert!(matches!(weather.choice(1), Some(Choice::Use(place)) if place.id == 9));
        assert_eq!(weather.choice(2), None);
        weather.choose(ottawa());
        weather.saved.forecast = Some(forecast(3, &[]));
        let items = weather.rows(" ", NOW).unwrap().unwrap();
        assert_eq!(items.len(), api::MAX_LAUNCHER_ITEMS);
        assert_eq!(
            titles(&items)[..3],
            [
                "\u{2212}3\u{b0} in Ottawa, cloudy",
                "Today: \u{2212}1\u{b0} / \u{2212}10\u{b0}",
                "Thursday: 3\u{b0} / \u{2212}6\u{b0}"
            ]
        );
        assert_eq!(weather.choice(7), Some(Choice::Credit));
        for result in [Ok(vec![]), Err(Failed::default())] {
            let answer = Answer::Found(Asker::Launcher(5), "x\u{7}".repeat(99), result);
            assert_eq!(weather.answered(answer, NOW).unwrap().unwrap().1.len(), 1);
        }
    }

    #[test]
    fn a_service_with_a_key_says_what_is_missing() {
        let saved = Saved { place: Some(ottawa()), forecast: Some(forecast(3, &[])), ..Saved::default() };
        let mut weather = Weather::new(saved, false);
        assert!(weather.jobs(NOW + EVERY).is_empty(), "not before the settings are known");
        let set = |weather: &mut Weather, service: &str, key: &str| {
            let mut all = settings(&[("city", ""), ("service", service)]);
            all.push("key", SettingValue::secret(key).unwrap()).unwrap();
            weather.settings(&all)
        };
        // The first service is what 0.1 had: its forecast stays.
        set(&mut weather, "best", "");
        assert_eq!(card(&weather, NOW), pair("\u{2212}3\u{b0}", "Cloudy"));
        assert!(set(&mut weather, "weatherapi", ""));
        assert!(weather.jobs(NOW).is_empty());
        assert_eq!(card(&weather, NOW), pair("Ottawa", "Add your API key"));
        let title = |weather: &mut Weather| weather.rows("", NOW).unwrap().unwrap()[0].title.as_str().to_owned();
        assert_eq!(title(&mut weather), "Get a free API key at weatherapi.com");
        assert_eq!((weather.choice(0), weather.site()), (Some(Choice::Credit), "https://www.weatherapi.com/"));
        set(&mut weather, "weatherapi", "not a key");
        assert_eq!(card(&weather, NOW).1, "Check your API key");
        assert!(weather.jobs(NOW).is_empty());

        set(&mut weather, "weatherapi", " abc123 ");
        assert!(
            matches!(&weather.jobs(NOW)[..], [Job::Forecast(order)] if order.key == "abc123" && order.service == Service::WeatherApi)
        );
        let refused = Failed { status: 401, wait: None };
        weather.answered(Answer::Forecast(weather.ticket, Err(refused)), NOW).unwrap();
        assert_eq!(card(&weather, NOW).1, "Check your API key");
        assert_eq!(title(&mut weather), "weatherapi.com didn't accept the API key");
        assert!(weather.jobs(NOW + 60).is_empty());
        // Another key is tried at once, and an answer to the old one dropped.
        set(&mut weather, "weatherapi", "def456");
        let old = weather.ticket;
        assert_eq!(weather.jobs(NOW + 61).len(), 1);
        weather.answered(Answer::Forecast(old, Err(refused)), NOW).unwrap();
        weather.answered(Answer::Forecast(weather.ticket, Ok(forecast(3, &[]))), NOW).unwrap();
        assert_eq!(card(&weather, NOW).1, "Cloudy");
        assert!(
            weather
                .view(NOW)
                .unwrap()
                .hover
                .unwrap()
                .rows()
                .any(|row| matches!(row, HoverRow::Line { text } if text.as_str() == "Weather data by WeatherAPI.com"))
        );
        // The key never goes to a service that needs none, nor to the disk.
        assert!(!serde_json::to_string(&weather.saved).unwrap().contains("def456"));
        set(&mut weather, "canada", "def456");
        assert!(matches!(&weather.jobs(NOW)[..], [Job::Forecast(order)] if order.key.is_empty()));
        let general = Forecast { general: true, ..forecast(3, &[]) };
        assert_eq!(weather.credit(), "Environment Canada model, by Open-Meteo.com");
        weather.answered(Answer::Forecast(weather.ticket, Ok(general)), NOW).unwrap();
        assert_eq!(weather.credit(), "Weather data by Open-Meteo.com");

        // A restart: the same service and key fetch nothing new.
        let mut again = Weather::new(std::mem::take(&mut weather.saved), false);
        set(&mut again, "canada", "def456");
        assert!(again.jobs(NOW + 60).is_empty());
        assert_eq!(card(&again, NOW + 60).1, "Cloudy");
    }

    #[test]
    fn long_names_fit() {
        let name = "\u{e9}\u{1f327}\u{7}".repeat(300);
        let place = Place { name: name.clone(), admin1: Some(name.clone()), country: Some(name), ..ottawa() };
        let mut weather =
            Weather::new(Saved { place: Some(place), typed: "\u{e9}".repeat(300), ..Saved::default() }, true);
        assert!(weather.view(NOW).is_ok() && weather.rows("", NOW).is_ok());
        weather.saved.forecast = Some(forecast(95, &[95; 25]));
        assert!(weather.view(NOW).is_ok() && weather.rows("", NOW).is_ok());
        weather.search = Search::Unknown;
        assert!(weather.view(NOW).is_ok());
    }
}
