//! The services a forecast can come from.

use serde::Deserialize;
use serde_json::Value;

use crate::forecast::{Day, Forecast, Hour, TOO_OLD, open_meteo};
use crate::http::Server;
use crate::places::Place;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Service {
    /// Open-Meteo picks the best models for the place.
    #[default]
    Best,
    /// One weather service's own model, still through Open-Meteo.
    Canada,
    Usa,
    Europe,
    WeatherApi,
    Pirate,
}

impl Service {
    /// By the setting's value.
    pub fn named(name: &str) -> Self {
        match name {
            "canada" => Self::Canada,
            "usa" => Self::Usa,
            "europe" => Self::Europe,
            "weatherapi" => Self::WeatherApi,
            "pirate" => Self::Pirate,
            _ => Self::Best,
        }
    }

    pub const fn name(self) -> &'static str {
        match self {
            Self::Best => "best",
            Self::Canada => "canada",
            Self::Usa => "usa",
            Self::Europe => "europe",
            Self::WeatherApi => "weatherapi",
            Self::Pirate => "pirate",
        }
    }

    /// Open-Meteo's name for the one model asked for.
    pub const fn model(self) -> Option<&'static str> {
        match self {
            Self::Canada => Some("gem_seamless"),
            Self::Usa => Some("gfs_seamless"),
            Self::Europe => Some("ecmwf_ifs025"),
            _ => None,
        }
    }

    pub const fn needs_key(self) -> bool {
        matches!(self, Self::WeatherApi | Self::Pirate)
    }

    /// Who the numbers are from. Each service asks for this.
    pub const fn credit(self) -> &'static str {
        match self {
            Self::Best => "Weather data by Open-Meteo.com",
            Self::Canada => "Environment Canada model, by Open-Meteo.com",
            Self::Usa => "NOAA model, by Open-Meteo.com",
            Self::Europe => "ECMWF model, by Open-Meteo.com",
            Self::WeatherApi => "Weather data by WeatherAPI.com",
            Self::Pirate => "Weather data by Pirate Weather",
        }
    }

    pub const fn site(self) -> &'static str {
        match self {
            Self::WeatherApi => "https://www.weatherapi.com/",
            Self::Pirate => "https://pirateweather.net/",
            _ => "https://open-meteo.com/",
        }
    }

    /// The site's name, for whoever still has to get a key there.
    pub const fn home(self) -> &'static str {
        match self {
            Self::WeatherApi => "weatherapi.com",
            Self::Pirate => "pirateweather.net",
            _ => "open-meteo.com",
        }
    }

    #[cfg(not(feature = "rehearsal"))]
    pub const fn server(self) -> Server {
        let host = match self {
            Self::WeatherApi => "api.weatherapi.com",
            Self::Pirate => "api.pirateweather.net",
            _ => "api.open-meteo.com",
        };
        Server { host, port: 443, secure: true }
    }

    #[cfg(feature = "rehearsal")]
    pub const fn server(self) -> Server {
        Server { host: "127.0.0.1", port: 8416, secure: false }
    }

    /// The part of the address after the host. `key` holds only characters
    /// that need no escape: see `key_ok`.
    pub fn path(self, place: &Place, key: &str) -> String {
        let (latitude, longitude) = (place.latitude, place.longitude);
        match self {
            Self::WeatherApi => {
                format!("/v1/forecast.json?key={key}&q={latitude:.4},{longitude:.4}&days=3&aqi=no&alerts=no")
            }
            Self::Pirate => {
                format!("/forecast/{key}/{latitude:.4},{longitude:.4}?units=si&exclude=minutely,alerts,flags")
            }
            _ => open_meteo::path(latitude, longitude, self.model()),
        }
    }

    pub fn parse(self, body: &[u8], now: u64) -> Option<Forecast> {
        let forecast = match self {
            Self::WeatherApi => weather_api(body, now)?,
            Self::Pirate => pirate(body, now)?,
            _ => open_meteo::parse(body, now)?,
        };
        (!forecast.days.is_empty()).then_some(forecast)
    }
}

pub fn key_ok(key: &str) -> bool {
    (1..=128).contains(&key.len()) && key.bytes().all(|byte| byte.is_ascii_alphanumeric() || b"-_".contains(&byte))
}

/// Percent, from a number or, as one service has done, from its text.
fn percent(value: Option<&Value>, scale: f64) -> Option<u8> {
    let value = value?;
    let number = value.as_f64().or_else(|| value.as_str()?.trim().parse().ok())?;
    Some((number * scale).round().clamp(0.0, 100.0) as u8)
}

fn weather_api(body: &[u8], now: u64) -> Option<Forecast> {
    #[derive(Deserialize)]
    struct Answer {
        current: Current,
        forecast: Days,
    }
    #[derive(Deserialize)]
    struct Current {
        temp_c: f64,
        feelslike_c: Option<f64>,
        is_day: Option<f64>,
        condition: Condition,
    }
    #[derive(Deserialize)]
    struct Condition {
        code: u32,
    }
    #[derive(Deserialize)]
    struct Days {
        forecastday: Vec<OneDay>,
    }
    #[derive(Deserialize)]
    struct OneDay {
        /// Midnight in UTC of the date that is meant.
        date_epoch: u64,
        day: Summary,
        hour: Vec<OneHour>,
    }
    #[derive(Deserialize)]
    struct Summary {
        maxtemp_c: f64,
        mintemp_c: f64,
        condition: Condition,
        daily_chance_of_rain: Option<Value>,
        daily_chance_of_snow: Option<Value>,
    }
    #[derive(Deserialize)]
    struct OneHour {
        time_epoch: u64,
        temp_c: f64,
        condition: Condition,
        chance_of_rain: Option<Value>,
        chance_of_snow: Option<Value>,
    }
    let chance =
        |rain: &Option<Value>, snow: &Option<Value>| percent(rain.as_ref(), 1.0).max(percent(snow.as_ref(), 1.0));
    let answer: Answer = serde_json::from_slice(body).ok()?;
    let days = &answer.forecast.forecastday;
    // A day's first hour is midnight on the city's clock.
    let offset = days.iter().find_map(|day| Some(day.date_epoch as i64 - day.hour.first()?.time_epoch as i64));
    let offset = offset.filter(|offset| offset.abs() <= 86_400).unwrap_or(0);
    let current = &answer.current;
    Some(Forecast {
        at: now,
        // Their terms: current conditions are kept for an hour at most.
        lasts: 3_600,
        general: false,
        offset,
        celsius: current.temp_c,
        feels: current.feelslike_c.unwrap_or(current.temp_c),
        code: weather_api_code(current.condition.code),
        day: current.is_day.is_none_or(|day| day > 0.5),
        hours: days
            .iter()
            .flat_map(|day| &day.hour)
            .filter(|hour| hour.time_epoch + 3_600 > now)
            .take(25)
            .map(|hour| Hour {
                at: hour.time_epoch,
                celsius: hour.temp_c,
                code: weather_api_code(hour.condition.code),
                chance: chance(&hour.chance_of_rain, &hour.chance_of_snow),
            })
            .collect(),
        days: days
            .iter()
            .map(|day| Day {
                at: day.date_epoch.saturating_add_signed(-offset),
                low: day.day.mintemp_c,
                high: day.day.maxtemp_c,
                code: weather_api_code(day.day.condition.code),
                chance: chance(&day.day.daily_chance_of_rain, &day.day.daily_chance_of_snow),
            })
            .collect(),
    })
}

/// Their conditions as WMO codes.
const fn weather_api_code(code: u32) -> u8 {
    match code {
        1000 => 0,
        1003 => 2,
        1030 => 10,
        1033 | 1036 => 4,
        1012 | 1039 | 1042 => 5,
        1015..=1027 | 1045 | 1048 => 6,
        1135 => 45,
        1147 => 48,
        1150 | 1153 => 51,
        1072 | 1168 | 1171 => 56,
        1063 | 1180 | 1183 => 61,
        1186 | 1189 => 63,
        1192 | 1195 => 65,
        1198 => 66,
        1201 => 67,
        1069 | 1204 | 1207 | 1249 | 1252 => 68,
        1066 | 1210 | 1213 => 71,
        1114 | 1216 | 1219 => 73,
        1117 | 1222 | 1225 => 75,
        1237 | 1261 | 1264 => 79,
        1240 => 80,
        1243 => 81,
        1246 => 82,
        1255 | 1258 => 85,
        1087 | 1273..=1282 => 95,
        _ => 3,
    }
}

fn pirate(body: &[u8], now: u64) -> Option<Forecast> {
    #[derive(Deserialize)]
    struct Answer {
        #[serde(default)]
        offset: f64,
        currently: Point,
        hourly: Block<Point>,
        daily: Block<Whole>,
    }
    #[derive(Deserialize)]
    struct Block<T> {
        data: Vec<T>,
    }
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Point {
        time: u64,
        temperature: Option<f64>,
        apparent_temperature: Option<f64>,
        icon: Option<String>,
        cloud_cover: Option<f64>,
        precip_probability: Option<Value>,
    }
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Whole {
        time: u64,
        temperature_max: Option<f64>,
        temperature_min: Option<f64>,
        icon: Option<String>,
        cloud_cover: Option<f64>,
        precip_probability: Option<Value>,
        sunrise_time: Option<u64>,
        sunset_time: Option<u64>,
    }
    let answer: Answer = serde_json::from_slice(body).ok()?;
    let now_there = &answer.currently;
    let icon = now_there.icon.as_deref().unwrap_or_default();
    let celsius = now_there.temperature?;
    let sun = answer.daily.data.first().and_then(|day| Some(day.sunrise_time?..day.sunset_time?));
    let code = |icon: &Option<String>, clouds| pirate_code(icon.as_deref().unwrap_or_default(), clouds);
    Some(Forecast {
        at: now,
        lasts: TOO_OLD,
        general: false,
        offset: (answer.offset.clamp(-24.0, 24.0) * 3_600.0) as i64,
        celsius,
        feels: now_there.apparent_temperature.unwrap_or(celsius),
        code: code(&now_there.icon, now_there.cloud_cover),
        day: match icon.rsplit('-').next() {
            Some("day") => true,
            Some("night") => false,
            _ => sun.is_none_or(|sun| sun.contains(&now)),
        },
        hours: answer
            .hourly
            .data
            .iter()
            .filter(|hour| hour.time + 3_600 > now)
            .take(25)
            .filter_map(|hour| {
                Some(Hour {
                    at: hour.time,
                    celsius: hour.temperature?,
                    code: code(&hour.icon, hour.cloud_cover),
                    chance: percent(hour.precip_probability.as_ref(), 100.0),
                })
            })
            .collect(),
        days: answer
            .daily
            .data
            .iter()
            .filter_map(|day| {
                Some(Day {
                    at: day.time,
                    low: day.temperature_min?,
                    high: day.temperature_max?,
                    code: code(&day.icon, day.cloud_cover),
                    chance: percent(day.precip_probability.as_ref(), 100.0),
                })
            })
            .collect(),
    })
}

/// Their icon names as WMO codes. "wind" says nothing of the sky.
fn pirate_code(icon: &str, clouds: Option<f64>) -> u8 {
    match icon {
        "clear-day" | "clear-night" => 0,
        "partly-cloudy-day" | "partly-cloudy-night" => 2,
        "fog" => 45,
        "rain" => 63,
        "snow" => 73,
        "sleet" => 68,
        "thunderstorm" | "hail" => 95,
        "cloudy" => 3,
        _ => match clouds {
            Some(clouds) if clouds < 0.3 => 0,
            Some(clouds) if clouds < 0.7 => 2,
            _ => 3,
        },
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::forecast::Style;
    use crate::forecast::tests::NOW;
    use crate::places::tests::ottawa;

    const HOUR: u64 = 3_600;
    /// Midnight in Ottawa.
    const DAY: u64 = 1_798_606_800;
    pub const ALL: [Service; 6] =
        [Service::Best, Service::Canada, Service::Usa, Service::Europe, Service::WeatherApi, Service::Pirate];

    /// By the examples and field lists in their documentation.
    pub fn weather_api_answer() -> String {
        let day = |d: u64| {
            let hours: Vec<_> = (0..24)
                .map(|h| {
                    let snow = d == 0 && (16..20).contains(&h);
                    let code = if snow { 1219 } else { 1006 };
                    // Chances have come as numbers and as text.
                    format!(
                        r#"{{"time_epoch":{},"time":"x","temp_c":{}.5,"is_day":1,"condition":{{"text":"x","icon":"x","code":{code}}},
                        "will_it_rain":0,"chance_of_rain":"0","will_it_snow":1,"chance_of_snow":{}}}"#,
                        DAY + d * 86_400 + h * HOUR,
                        -(h as i64) / 4 - 1,
                        if snow { 85 } else { 5 }
                    )
                })
                .collect();
            format!(
                r#"{{"date":"2026-12-30","date_epoch":{},"day":{{"maxtemp_c":-1.2,"mintemp_c":-9.8,"daily_chance_of_rain":0,
                "daily_chance_of_snow":"89","condition":{{"text":"x","code":1225}}}},"astro":{{}},"hour":[{}]}}"#,
                DAY - 5 * HOUR + d * 86_400,
                hours.join(",")
            )
        };
        format!(
            r#"{{"location":{{"name":"Ottawa","tz_id":"America/Toronto","localtime_epoch":{NOW}}},
            "current":{{"temp_c":-3.4,"is_day":1,"condition":{{"text":"Overcast","code":1009}},"feelslike_c":-8.2}},
            "forecast":{{"forecastday":[{}]}}}}"#,
            (0..3).map(day).collect::<Vec<_>>().join(",")
        )
    }

    pub fn pirate_answer() -> String {
        let first = NOW / HOUR * HOUR;
        let hours: Vec<_> = (0..48)
            .map(|h| {
                let (icon, chance) = if (2..5).contains(&h) { ("snow", 0.8) } else { ("cloudy", 0.05) };
                format!(
                    r#"{{"time":{},"icon":"{icon}","summary":"x","precipProbability":{chance},"precipType":"none","temperature":-3.1,
                    "apparentTemperature":-7,"cloudCover":0.9}}"#,
                    first + h * HOUR
                )
            })
            .collect();
        let days: Vec<_> = (0..8)
            .map(|d| {
                format!(
                    r#"{{"time":{},"icon":"wind","sunriseTime":{},"sunsetTime":{},"precipProbability":0.89,"cloudCover":0.1,
                    "temperatureHigh":-1,"temperatureLow":-11,"temperatureMin":-9.8,"temperatureMax":-1.2}}"#,
                    DAY + d * 86_400,
                    DAY + d * 86_400 + 8 * HOUR,
                    DAY + d * 86_400 + 16 * HOUR
                )
            })
            .collect();
        format!(
            r#"{{"latitude":45.41,"longitude":-75.7,"timezone":"America/Toronto","offset":-5.0,"elevation":70,
            "currently":{{"time":{NOW},"summary":"Cloudy","icon":"cloudy","precipProbability":0,"temperature":-3.4,
            "apparentTemperature":-8.2,"cloudCover":0.95}},"hourly":{{"data":[{}]}},"daily":{{"data":[{}]}}}}"#,
            hours.join(","),
            days.join(",")
        )
    }

    #[test]
    fn both_other_services_give_the_same_picture() {
        for (service, body, count) in
            [(Service::WeatherApi, weather_api_answer(), 3), (Service::Pirate, pirate_answer(), 8)]
        {
            let forecast = service.parse(body.as_bytes(), NOW).unwrap();
            assert_eq!((forecast.celsius, forecast.feels, forecast.code, forecast.day), (-3.4, -8.2, 3, true));
            assert_eq!(
                (forecast.offset, forecast.days.len(), forecast.hours[0].at),
                (-5 * 3_600, count, NOW / HOUR * HOUR)
            );
            assert_eq!(forecast.hours.len(), 25);
            assert_eq!(forecast.coming(NOW, Style::default()).as_deref(), Some("Snow at 4 PM"), "{service:?}");
            let names: Vec<_> = forecast.named_days(NOW).map(|(name, _)| name).take(3).collect();
            assert_eq!(names, ["Today", "Thursday", "Friday"], "{service:?}");
            let today = &forecast.days[0];
            assert_eq!((today.low, today.high, today.chance), (-9.8, -1.2, Some(89)));
        }
        assert!(!Service::WeatherApi.parse(weather_api_answer().as_bytes(), NOW).unwrap().fresh(NOW + HOUR));
        for service in ALL {
            for body in ["", "{}", "[]", r#"{"error":{"code":2006,"message":"API key is invalid."}}"#] {
                assert!(service.parse(body.as_bytes(), NOW).is_none());
            }
        }
    }

    #[test]
    fn asks_each_service_its_own_way() {
        let place = ottawa();
        let path = |service: Service| service.path(&place, "abc_1-2");
        assert!(path(Service::Best).starts_with("/v1/forecast?latitude=45.4112&longitude=-75.6981&"));
        assert!(!path(Service::Best).contains("models=") && path(Service::Canada).ends_with("&models=gem_seamless"));
        assert_eq!(
            path(Service::WeatherApi),
            "/v1/forecast.json?key=abc_1-2&q=45.4112,-75.6981&days=3&aqi=no&alerts=no"
        );
        assert_eq!(path(Service::Pirate), "/forecast/abc_1-2/45.4112,-75.6981?units=si&exclude=minutely,alerts,flags");
        for service in ALL {
            assert_eq!(Service::named(service.name()), service);
            assert!(service.site().starts_with("https://"));
        }
        for bad in ["", "a b", "a/b", "a&q=1", "caf\u{e9}"] {
            assert!(!key_ok(bad));
        }
    }
}
