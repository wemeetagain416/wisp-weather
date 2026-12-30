//! Cities, as the service's city search knows them.

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Place {
    pub id: u64,
    pub name: String,
    #[serde(default)]
    pub admin1: Option<String>,
    #[serde(default)]
    pub country: Option<String>,
    #[serde(default)]
    pub country_code: Option<String>,
    pub latitude: f64,
    pub longitude: f64,
}

impl Place {
    /// "Ottawa, Ontario".
    pub fn short(&self) -> String {
        self.join([self.admin1.as_ref().or(self.country.as_ref()), None])
    }

    /// "Ottawa, Ontario, Canada".
    pub fn full(&self) -> String {
        self.join([self.admin1.as_ref(), self.country.as_ref()])
    }

    fn join(&self, parts: [Option<&String>; 2]) -> String {
        let mut whole = self.name.clone();
        for part in parts.into_iter().flatten().filter(|part| **part != self.name && !part.is_empty()) {
            whole.push_str(", ");
            whole.push_str(part);
        }
        whole
    }

    /// Whether people there read Fahrenheit.
    pub fn fahrenheit(&self) -> bool {
        const THERE: [&str; 11] = ["US", "PR", "GU", "VI", "AS", "MP", "BS", "KY", "LR", "PW", "FM"];
        self.country_code.as_deref().is_some_and(|code| THERE.contains(&code))
    }

    /// Its page on Yr, which knows cities by the same numbers.
    pub fn page(&self) -> String {
        format!("https://www.yr.no/en/forecast/daily-table/2-{}", self.id)
    }
}

pub fn path(text: &str) -> String {
    format!("/v1/search?name={}&count=6&language=en&format=json", encode(text))
}

/// "ottawa ontario" as "ottawa, ontario", the way the service wants it. For
/// when the words as they are found nothing.
pub fn with_comma(text: &str) -> Option<String> {
    let (city, area) = text.trim().rsplit_once(char::is_whitespace)?;
    (!text.contains(',')).then(|| format!("{}, {area}", city.trim_end()))
}

pub fn parse(body: &[u8]) -> Option<Vec<Place>> {
    /// Without a match, the service leaves the list out.
    #[derive(Deserialize)]
    struct Answer {
        #[serde(default)]
        results: Vec<serde_json::Value>,
        #[serde(default)]
        error: bool,
    }
    let answer: Answer = serde_json::from_slice(body).ok()?;
    // One odd entry doesn't spoil the others.
    let places = answer.results.into_iter().filter_map(|place| serde_json::from_value::<Place>(place).ok());
    (!answer.error)
        .then(|| places.filter(|place| place.latitude.abs() <= 90.0 && place.longitude.abs() <= 180.0).collect())
}

fn encode(text: &str) -> String {
    let mut out = String::new();
    for byte in text.trim().bytes() {
        if byte.is_ascii_alphanumeric() || b"-._~".contains(&byte) {
            out.push(byte.into());
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

#[cfg(test)]
pub mod tests {
    use super::*;

    pub const OTTAWA: &str = r#"{"results":[
        {"id":6094817,"name":"Ottawa","latitude":45.41117,"longitude":-75.69812,"elevation":71.0,"feature_code":"PPLC",
         "country_code":"CA","admin1_id":6093943,"timezone":"America/Toronto","population":1017449,"country_id":6251999,
         "country":"Canada","admin1":"Ontario"},
        {"id":4276873,"name":"Ottawa","latitude":38.61,"longitude":-95.26,"country_code":"US","country":"United States","admin1":"Kansas"},
        {"name":"No number"}],"generationtime_ms":0.5}"#;

    pub fn ottawa() -> Place {
        parse(OTTAWA.as_bytes()).unwrap().remove(0)
    }

    #[test]
    fn reads_places() {
        let places = parse(OTTAWA.as_bytes()).unwrap();
        assert_eq!(places.len(), 2);
        assert_eq!((places[0].short(), places[0].full()), ("Ottawa, Ontario".into(), "Ottawa, Ontario, Canada".into()));
        assert_eq!((places[0].fahrenheit(), places[1].fahrenheit()), (false, true));
        assert!(places[0].page().ends_with("/2-6094817"));
        assert_eq!(parse(br#"{"generationtime_ms":0.4}"#), Some(vec![]));
        assert_eq!(parse(br#"{"error":true,"reason":"x"}"#), None);
        assert_eq!(parse(b"nonsense"), None);
        let city =
            Place { admin1: Some("Berlin".into()), name: "Berlin".into(), country: Some("Germany".into()), ..ottawa() };
        assert_eq!((city.short(), city.full()), ("Berlin".into(), "Berlin, Germany".into()));
    }

    #[test]
    fn asks_for_places() {
        assert_eq!(
            path(" Qu\u{e9}bec, QC&x "),
            "/v1/search?name=Qu%C3%A9bec%2C%20QC%26x&count=6&language=en&format=json"
        );
        assert_eq!(with_comma("new york usa").as_deref(), Some("new york, usa"));
        assert_eq!((with_comma("ottawa"), with_comma("ottawa, on")), (None, None));
    }
}
