//! What the weather service says, and what the dock makes of it.

use serde::{Deserialize, Serialize};

const HOUR: u64 = 3_600;
const DAY: u64 = 86_400;

/// A forecast older than this says nothing about now any more.
pub const TOO_OLD: u64 = 6 * HOUR;

/// How far ahead rain or snow is announced.
const AHEAD: u64 = 12 * HOUR;

/// The look of the sky. The order is that of the pictures in icons.rgba.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sky {
    Clear,
    ClearNight,
    Partly,
    PartlyNight,
    Cloudy,
    Fog,
    Rain,
    Snow,
    Ice,
    Storm,
}

/// What falls, in the words used for it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Fall {
    Rain,
    Snow,
    Sleet,
    FreezingRain,
    Storm,
}

impl Fall {
    const fn word(self) -> &'static str {
        match self {
            Self::Rain => "Rain",
            Self::Snow => "Snow",
            Self::Sleet => "Sleet",
            Self::FreezingRain => "Freezing rain",
            Self::Storm => "Thunderstorm",
        }
    }

    /// From a WMO weather code.
    const fn of(code: u8) -> Option<Self> {
        match code {
            56 | 57 | 66 | 67 => Some(Self::FreezingRain),
            51..=65 | 80..=82 => Some(Self::Rain),
            68 | 69 | 79 | 83 | 84 => Some(Self::Sleet),
            71..=77 | 85 | 86 => Some(Self::Snow),
            95..=99 => Some(Self::Storm),
            _ => None,
        }
    }
}

/// Whether the code is for rain, snow or the like.
pub fn falls(code: u8) -> bool {
    Fall::of(code).is_some()
}

pub fn sky(code: u8, day: bool) -> Sky {
    match (code, Fall::of(code)) {
        (_, Some(Fall::Rain)) => Sky::Rain,
        (_, Some(Fall::Snow)) => Sky::Snow,
        (_, Some(Fall::FreezingRain | Fall::Sleet)) => Sky::Ice,
        (_, Some(Fall::Storm)) => Sky::Storm,
        (0 | 1, _) if day => Sky::Clear,
        (0 | 1, _) => Sky::ClearNight,
        (2, _) if day => Sky::Partly,
        (2, _) => Sky::PartlyNight,
        (4..=6 | 10 | 45 | 48, _) => Sky::Fog,
        _ => Sky::Cloudy,
    }
}

pub const fn words(code: u8, day: bool) -> &'static str {
    match code {
        0 if day => "Sunny",
        0 => "Clear",
        1 if day => "Mostly sunny",
        1 => "Mostly clear",
        2 => "Partly cloudy",
        4 => "Smoke",
        5 => "Haze",
        6 => "Dust",
        10 => "Mist",
        45 | 48 => "Fog",
        51 | 53 | 55 => "Drizzle",
        56 | 57 => "Freezing drizzle",
        61 => "Light rain",
        63 => "Rain",
        65 => "Heavy rain",
        66 | 67 => "Freezing rain",
        68 | 69 | 83 | 84 => "Sleet",
        79 => "Ice pellets",
        71 => "Light snow",
        73 => "Snow",
        75 => "Heavy snow",
        77 => "Snow grains",
        80 | 81 => "Rain showers",
        82 => "Heavy showers",
        85 | 86 => "Snow showers",
        95..=99 => "Thunderstorm",
        _ => "Cloudy",
    }
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct Hour {
    /// Seconds since 1970, as all times here.
    pub at: u64,
    pub celsius: f64,
    pub code: u8,
    /// Of rain or snow, in percent.
    pub chance: Option<u8>,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct Day {
    pub at: u64,
    pub low: f64,
    pub high: f64,
    pub code: u8,
    pub chance: Option<u8>,
}

const fn too_old() -> u64 {
    TOO_OLD
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Forecast {
    /// When it was fetched.
    pub at: u64,
    /// For how many seconds it says something about now.
    #[serde(default = "too_old")]
    pub lasts: u64,
    /// Open-Meteo's own mix, because the model asked for had no answer.
    #[serde(default)]
    pub general: bool,
    /// The city's clock, in seconds ahead of UTC.
    pub offset: i64,
    pub celsius: f64,
    pub feels: f64,
    pub code: u8,
    pub day: bool,
    pub hours: Vec<Hour>,
    pub days: Vec<Day>,
}

/// Open-Meteo's answers.
pub mod open_meteo {
    use super::{Day, Forecast, Hour, TOO_OLD};
    use serde::Deserialize;

    /// The service's own form.
    #[derive(Deserialize)]
    struct Answer {
        utc_offset_seconds: i64,
        current: Current,
        hourly: Hourly,
        daily: Daily,
    }

    #[derive(Deserialize)]
    struct Current {
        temperature_2m: f64,
        apparent_temperature: Option<f64>,
        weather_code: Option<f64>,
        is_day: Option<f64>,
    }

    #[derive(Deserialize)]
    struct Hourly {
        time: Vec<u64>,
        temperature_2m: Vec<Option<f64>>,
        weather_code: Vec<Option<f64>>,
        precipitation_probability: Vec<Option<f64>>,
    }

    #[derive(Deserialize)]
    struct Daily {
        time: Vec<u64>,
        temperature_2m_max: Vec<Option<f64>>,
        temperature_2m_min: Vec<Option<f64>>,
        weather_code: Vec<Option<f64>>,
        precipitation_probability_max: Vec<Option<f64>>,
    }

    /// The part of the address after the host.
    pub fn path(latitude: f64, longitude: f64, model: Option<&str>) -> String {
        let model = model.map_or(String::new(), |model| format!("&models={model}"));
        format!(
            "/v1/forecast?latitude={latitude:.4}&longitude={longitude:.4}\
         &current=temperature_2m,apparent_temperature,weather_code,is_day\
         &hourly=temperature_2m,weather_code,precipitation_probability&forecast_hours=25\
         &daily=weather_code,temperature_2m_max,temperature_2m_min,precipitation_probability_max&forecast_days=6\
         &timezone=auto&timeformat=unixtime{model}"
        )
    }

    pub fn parse(body: &[u8], now: u64) -> Option<Forecast> {
        let answer: Answer = serde_json::from_slice(body).ok()?;
        let at = |list: &[Option<f64>], index: usize| list.get(index).copied().flatten();
        // A float cast to u8 stays within 0 and 255.
        let small = |list: &[Option<f64>], index: usize| at(list, index).map(|value| value.round() as u8);
        let hourly = &answer.hourly;
        let hours = hourly.time.iter().enumerate().filter_map(|(index, &time)| {
            Some(Hour {
                at: time,
                celsius: at(&hourly.temperature_2m, index)?,
                code: small(&hourly.weather_code, index)?,
                chance: small(&hourly.precipitation_probability, index).map(|chance| chance.min(100)),
            })
        });
        let daily = &answer.daily;
        let days = daily.time.iter().enumerate().filter_map(|(index, &time)| {
            Some(Day {
                at: time,
                low: at(&daily.temperature_2m_min, index)?,
                high: at(&daily.temperature_2m_max, index)?,
                code: small(&daily.weather_code, index)?,
                chance: small(&daily.precipitation_probability_max, index).map(|chance| chance.min(100)),
            })
        });
        let current = &answer.current;
        let forecast = Forecast {
            at: now,
            lasts: TOO_OLD,
            general: false,
            offset: answer.utc_offset_seconds.clamp(-86_400, 86_400),
            celsius: current.temperature_2m,
            feels: current.apparent_temperature.unwrap_or(current.temperature_2m),
            code: current.weather_code.unwrap_or(3.0).round() as u8,
            day: current.is_day.is_none_or(|day| day > 0.5),
            hours: hours.collect(),
            days: days.collect(),
        };
        (!forecast.days.is_empty()).then_some(forecast)
    }
}

/// How numbers and times are written.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Style {
    pub fahrenheit: bool,
    pub clock24: bool,
}

impl Style {
    pub fn degrees(self, celsius: f64) -> String {
        let value = if self.fahrenheit { celsius * 1.8 + 32.0 } else { celsius };
        let value = value.round() as i64;
        // A true minus sign is as wide as a digit.
        format!("{}{}\u{b0}", if value < 0 { "\u{2212}" } else { "" }, value.abs())
    }

    fn hour(self, at: u64, offset: i64) -> String {
        // To the nearest hour: some cities are half an hour off.
        let hour = (local(at, offset) + HOUR / 2) / HOUR % 24;
        match (self.clock24, hour) {
            (true, _) => format!("{hour}:00"),
            (_, 0) => "midnight".into(),
            (_, 12) => "noon".into(),
            (_, 1..=11) => format!("{hour} AM"),
            _ => format!("{} PM", hour - 12),
        }
    }
}

const fn local(at: u64, offset: i64) -> u64 {
    at.saturating_add_signed(offset)
}

impl Hour {
    /// What falls in this hour, if that is likely enough to say.
    fn fall(&self) -> Option<Fall> {
        let chance = self.chance.unwrap_or(100);
        match Fall::of(self.code) {
            Some(fall) if chance >= 40 => Some(fall),
            None if self.chance.is_some() && chance >= 70 => {
                Some(if self.celsius <= 0.5 { Fall::Snow } else { Fall::Rain })
            }
            _ => None,
        }
    }
}

impl Forecast {
    pub const fn fresh(&self, now: u64) -> bool {
        now.saturating_sub(self.at) < self.lasts
    }

    /// The hours that are not over yet.
    fn ahead(&self, now: u64) -> impl Iterator<Item = &Hour> + Clone {
        self.hours.iter().filter(move |hour| hour.at + HOUR > now)
    }

    /// "Snow at 3 PM", "Rain until 5 PM", or nothing if it stays dry.
    pub fn coming(&self, now: u64, style: Style) -> Option<String> {
        let limit = now + AHEAD;
        let soon = self.ahead(now).take_while(|hour| hour.at <= limit);
        if let Some(fall) = Fall::of(self.code) {
            // An hour's break doesn't count as the end.
            let end = soon
                .clone()
                .zip(soon.clone().skip(1))
                .find(|(hour, next)| hour.at > now && hour.fall().is_none() && next.fall().is_none());
            return Some(match end {
                Some((hour, _)) => format!("{} until {}", fall.word(), style.hour(hour.at, self.offset)),
                None => format!("{} all {}", fall.word(), if self.day { "day" } else { "night" }),
            });
        }
        let (hour, fall) = soon.clone().find_map(|hour| Some((hour, hour.fall()?)))?;
        Some(if hour.at <= now + HOUR / 2 {
            format!("{} soon", fall.word())
        } else {
            format!("{} at {}", fall.word(), style.hour(hour.at, self.offset))
        })
    }

    /// The picture for what `coming` says, or for now.
    pub fn next_sky(&self, now: u64) -> Sky {
        let limit = now + AHEAD;
        let fall =
            Fall::of(self.code).or_else(|| self.ahead(now).take_while(|hour| hour.at <= limit).find_map(Hour::fall));
        match fall {
            Some(Fall::Rain) => Sky::Rain,
            Some(Fall::Snow) => Sky::Snow,
            Some(Fall::FreezingRain | Fall::Sleet) => Sky::Ice,
            Some(Fall::Storm) => Sky::Storm,
            None => sky(self.code, self.day),
        }
    }

    /// The coming day's temperatures: a line from 0 to 100, the lowest and the
    /// highest. Nothing with less than two hours to draw.
    pub fn graph(&self, now: u64) -> Option<(Vec<u8>, f64, f64)> {
        let line: Vec<f64> = self.ahead(now).take(24).map(|hour| hour.celsius).collect();
        let low = line.iter().copied().reduce(f64::min)?;
        let high = line.iter().copied().reduce(f64::max)?;
        // A steady day looks steady: the line needs 6 degrees for its full height.
        let span = (high - low).max(6.0);
        let middle = f64::midpoint(low, high);
        let points = line.iter().map(|degrees| ((degrees - middle) / span * 80.0 + 50.0) as u8).collect();
        (line.len() > 1).then_some((points, low, high))
    }

    /// Each day that is not over, with its name.
    pub fn named_days(&self, now: u64) -> impl Iterator<Item = (&'static str, &Day)> {
        const NAMES: [&str; 7] = ["Thursday", "Friday", "Saturday", "Sunday", "Monday", "Tuesday", "Wednesday"];
        let today = local(now, self.offset) / DAY;
        self.days.iter().filter_map(move |day| {
            // From the middle of the day, so a clock change doesn't matter.
            let number = local(day.at + DAY / 2, self.offset) / DAY;
            match number.checked_sub(today)? {
                0 => Some(("Today", day)),
                _ => Some((NAMES[(number % 7) as usize], day)),
            }
        })
    }
}

#[cfg(test)]
pub mod tests {
    use super::open_meteo::parse;
    use super::*;

    /// Wednesday 30 December 2026, 14:20 in Ottawa.
    pub const NOW: u64 = 1_798_658_400;
    const C12: Style = Style { fahrenheit: false, clock24: false };

    /// The service's answer, by the shape its documentation gives.
    pub fn answer(code: u8, hour_codes: &[u8], chance: Option<u8>) -> String {
        let hour = NOW / HOUR * HOUR;
        let midnight = 1_798_606_800;
        let list = |values: Vec<String>| format!("[{}]", values.join(","));
        let hours = 25;
        let chance = chance.map_or("null".into(), |chance| chance.to_string());
        format!(
            r#"{{"latitude":45.4,"longitude":-75.7,"generationtime_ms":0.1,"utc_offset_seconds":-18000,
            "timezone":"America/Toronto","timezone_abbreviation":"EST","elevation":70.0,
            "current_units":{{"time":"unixtime"}},
            "current":{{"time":{hour},"interval":900,"temperature_2m":-3.4,"apparent_temperature":-8.2,"weather_code":{code},"is_day":1}},
            "hourly":{{"time":{},"temperature_2m":{},"weather_code":{},"precipitation_probability":{}}},
            "daily":{{"time":{},"weather_code":[73,3,0,61,2,95],"temperature_2m_max":[-1.2,3.4,-0.3,5,6,7],
            "temperature_2m_min":[-9.8,-6,-12.5,1,2,3],"precipitation_probability_max":[80,10,0,null,20,90]}}}}"#,
            list((0..hours).map(|h| (hour + h * HOUR).to_string()).collect()),
            list((0..hours).map(|h| format!("{:.1}", -3.0 - h as f64 / 4.0)).collect()),
            list((0..hours as usize).map(|h| hour_codes.get(h).copied().unwrap_or(3).to_string()).collect()),
            list((0..hours).map(|_| chance.clone()).collect()),
            list((0..6).map(|d| (midnight + d * DAY).to_string()).collect()),
        )
    }

    fn read(code: u8, hours: &[u8]) -> Forecast {
        parse(answer(code, hours, Some(60)).as_bytes(), NOW).unwrap()
    }

    #[test]
    fn reads_the_services_answer() {
        let forecast = read(3, &[]);
        assert_eq!((forecast.hours.len(), forecast.days.len(), forecast.offset), (25, 6, -18_000));
        assert_eq!(
            (C12.degrees(forecast.celsius), C12.degrees(forecast.feels)),
            ("\u{2212}3\u{b0}".into(), "\u{2212}8\u{b0}".into())
        );
        assert_eq!(forecast.days[3].chance, None);
        for broken in ["", "{}", r#"{"error":true,"reason":"No"}"#, "<html>"] {
            assert!(parse(broken.as_bytes(), NOW).is_none());
        }
        let empty = answer(3, &[], None).replace("-1.2,3.4,-0.3,5,6,7", "null,null,null,null,null,null");
        assert!(parse(empty.as_bytes(), NOW).is_none());
    }

    #[test]
    fn writes_degrees_and_hours() {
        let f = Style { fahrenheit: true, clock24: true };
        assert_eq!(f.degrees(-40.0), "\u{2212}40\u{b0}");
        assert_eq!(f.degrees(40.0), "104\u{b0}");
        assert_eq!(C12.degrees(-0.4), "0\u{b0}");
        let hour = |h: u64| (C12.hour(h * HOUR, 0), f.hour(h * HOUR, 0));
        assert_eq!(hour(0), ("midnight".into(), "0:00".into()));
        assert_eq!(hour(12), ("noon".into(), "12:00".into()));
        assert_eq!(hour(9), ("9 AM".into(), "9:00".into()));
        assert_eq!(hour(23), ("11 PM".into(), "23:00".into()));
    }

    #[test]
    fn says_what_is_coming() {
        let coming = |code, hours: &[u8]| read(code, hours).coming(NOW, C12);
        // The first hour is the one that began at 14:00.
        assert_eq!(coming(3, &[]), None);
        assert_eq!(coming(3, &[3, 3, 73]).as_deref(), Some("Snow at 4 PM"));
        assert_eq!(coming(3, &[61]).as_deref(), Some("Rain soon"));
        assert_eq!(coming(3, &[3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 66]).as_deref(), Some("Freezing rain at midnight"));
        assert_eq!(coming(63, &[63, 63, 61, 3, 3]).as_deref(), Some("Rain until 5 PM"));
        assert_eq!(coming(63, &[63, 3, 61, 61, 3, 3]).as_deref(), Some("Rain until 6 PM"), "a short break");
        assert_eq!(coming(75, &[75; 25]).as_deref(), Some("Snow all day"));
        // Too far off, or too unlikely.
        let mut late = [3; 20];
        late[16] = 95;
        assert_eq!(coming(3, &late), None);
        let unlikely = parse(answer(3, &[3, 3, 73], Some(20)).as_bytes(), NOW).unwrap();
        assert_eq!(unlikely.coming(NOW, C12), None);
        assert_eq!(unlikely.next_sky(NOW), Sky::Cloudy);
        // Sure to fall, though the code doesn't say what.
        let sure = parse(answer(3, &[], Some(90)).as_bytes(), NOW).unwrap();
        assert_eq!(sure.coming(NOW, C12).as_deref(), Some("Snow soon"));
        // Hours that have passed since the fetch no longer count.
        assert_eq!(read(3, &[3, 73]).coming(NOW + 2 * HOUR, C12), None);
    }

    #[test]
    fn names_days_by_the_citys_clock() {
        let forecast = read(3, &[]);
        let names = |now| forecast.named_days(now).map(|(name, _)| name).collect::<Vec<_>>();
        assert_eq!(names(NOW), ["Today", "Thursday", "Friday", "Saturday", "Sunday", "Monday"]);
        // 23:30 in Ottawa is the next day in London.
        assert_eq!(names(1_798_691_400)[..2], ["Today", "Thursday"]);
        assert_eq!(names(1_798_693_300)[..2], ["Today", "Friday"]);
    }

    #[test]
    fn draws_the_next_day() {
        let (line, low, high) = read(3, &[]).graph(NOW).unwrap();
        assert_eq!(line.len(), 24);
        assert!(line.iter().all(|point| (10..=90).contains(point)) && line[0] > line[23]);
        assert_eq!((low, high), (-8.8, -3.0));
        assert!(read(3, &[]).graph(NOW + 3 * DAY).is_none());
    }

    #[test]
    fn every_code_has_words_and_a_picture() {
        for code in 0..=255 {
            for day in [true, false] {
                assert!(!words(code, day).is_empty());
                let _ = sky(code, day);
            }
        }
        assert_eq!((sky(0, false), sky(2, true), sky(67, true)), (Sky::ClearNight, Sky::Partly, Sky::Ice));
    }
}
