//! This PC: its clock style, its browser and what the plugin remembers.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use windows::Win32::Globalization::{GetLocaleInfoEx, LOCALE_ITIME};
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
use windows::core::{HSTRING, PCWSTR, w};

use crate::forecast::Forecast;
use crate::places::Place;

/// Whether Windows writes 15:00 rather than 3 PM.
pub fn clock24() -> bool {
    let mut value = [0; 4];
    // SAFETY: the buffer is writable, and no name means the user's own locale.
    let length = unsafe { GetLocaleInfoEx(PCWSTR::null(), LOCALE_ITIME, Some(&mut value)) };
    length > 0 && value[0] == u16::from(b'1')
}

/// Opens one of this plugin's fixed addresses in the browser.
pub fn browse(address: &str) -> bool {
    debug_assert!(address.starts_with("https://"));
    // SAFETY: every string outlives the call.
    let result = unsafe {
        ShellExecuteW(None, w!("open"), &HSTRING::from(address), PCWSTR::null(), PCWSTR::null(), SW_SHOWNORMAL)
    };
    result.0 as isize > 32
}

/// What outlives a restart.
#[derive(Default, Serialize, Deserialize)]
pub struct Saved {
    #[serde(default)]
    pub place: Option<Place>,
    /// The City setting that `place` answers. A different one wins.
    #[serde(default)]
    pub typed: String,
    /// The service `forecast` is from, by its name.
    #[serde(default)]
    pub service: String,
    #[serde(default)]
    pub forecast: Option<Forecast>,
}

pub struct Store(Option<PathBuf>);

impl Store {
    pub fn new(folder: Option<PathBuf>) -> Self {
        Self(folder.map(|folder| folder.join("weather.json")))
    }

    pub fn load(&self) -> Saved {
        let text = self.0.as_ref().and_then(|path| std::fs::read(path).ok());
        text.and_then(|text| serde_json::from_slice(&text).ok()).unwrap_or_default()
    }

    /// Best effort: without it the city has to be chosen again.
    pub fn save(&self, saved: &Saved) {
        let Some((path, text)) = self.0.as_ref().zip(serde_json::to_vec(saved).ok()) else { return };
        let new = path.with_extension("new");
        if std::fs::write(&new, text).is_ok() {
            let _ = std::fs::rename(&new, path);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_what_the_first_version_saved() {
        let old = r#"{"place":{"id":6094817,"name":"Ottawa","admin1":"Ontario","country":"Canada","country_code":"CA","latitude":45.4,
            "longitude":-75.7},"typed":"","forecast":{"at":1798658171,"offset":-18000,"celsius":-3.4,"feels":-8.2,"code":3,"day":true,
            "hours":[{"at":1798657200,"celsius":-1.0,"code":3,"chance":20}],"days":[]}}"#;
        let saved: Saved = serde_json::from_str(old).unwrap();
        assert_eq!(saved.place.unwrap().name, "Ottawa");
        assert!(saved.forecast.unwrap().fresh(1_798_658_171 + 5 * 3_600));
    }
}
