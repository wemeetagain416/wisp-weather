# How it works

- `main.rs` talks to Wisp over its pipe and carries out what `weather.rs` decides.
- `weather.rs` holds the state and turns it into the dock card, the popup and the launcher rows. It has no Windows and no network code, so the tests cover it whole.
- `forecast.rs` finds the words: what falls, from when, until when. It also reads Open-Meteo's answer.
- `services.rs` has the services: their addresses, credits and answers. Every condition becomes a WMO code.
- `icons.rs` has the icon sets.
- `places.rs` is the city search. `net.rs` asks both services on a thread of its own. `http.rs` is a small GET through WinHTTP.
- `local.rs` saves `weather.json` and opens the browser.

## Decisions

- **Coming rain or snow** is the first hour within 12 with a wet weather code and a chance of 40% or more, or any hour with 70% or more. Rain ends at the first two dry hours in a row.
- **Old numbers** are not shown as new. After 6 hours without an update (one hour for WeatherAPI.com, by its terms) the card says "No connection".
- **Failures** wait 1, 2, 5, 15, then 30 minutes, or as long as the service asks.
- **City**: the setting counts when it changes, and a city picked in the launcher replaces it. So the newest choice wins, also after a restart.
- **Requests**: the launcher waits for a pause in typing before it looks up a city.
- **Icons** come from `assets/draw.py`. Wisp takes 32 icons from a plugin and never the same number twice, so only the set in use is sent. When a fourth set no longer fits, the plugin ends and Wisp starts it again.
- **Keys** are never saved or printed. A service that refuses one is asked again after 30 minutes, or at once with another key.
- **Services left out**: OpenWeather's free plan asks for its logo next to the data. Visual Crossing doesn't let an app send people to get their own key. MET Norway doesn't want apps to ask it directly.

`cargo build --features rehearsal` makes a version that asks `127.0.0.1:8416` instead of the services, for trying things out.
