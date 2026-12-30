# Weather for Wisp

The temperature in [Wisp](https://github.com/SumirSeth/wisp)'s dock, and when rain or snow is coming: "Snow at 5 PM".

- **In the dock**: the temperature now, and what's coming in the next 12 hours.
- **Hover it** for what it feels like, the next 24 hours and the days ahead.
- **Click it** for six days. Enter opens the full forecast on [Yr](https://www.yr.no).
- **In Wisp's launcher**, type `weather` and a city, such as `weather ottawa`, and press Enter to make it yours.

## Install

1. In Wisp, open **Settings > Plugins** and select **Open plugins folder**.
2. Copy the `weather@wemeetagain416` folder into it.
3. Turn on **Weather**, then click it in the dock and type your city.

To update, turn it off, quit Wisp, replace the folder, start Wisp, and turn it on again. Your city stays.

## Settings

| Setting | What it does |
| --- | --- |
| City | Another way to set the city. Add the country or province if there are several: `Ottawa, Ontario` |
| Temperature | What the city uses, Celsius or Fahrenheit |
| Dock | The temperature and what's coming, or only the temperature |
| Icons | Color, outline, solid or pixel art |
| Forecast from | The weather service: see below |
| API key | Your own free key, for a service that needs one |

## Weather services

| Forecast from | Where | Key |
| --- | --- | --- |
| Best mix | [Open-Meteo](https://open-meteo.com/) picks the best models for your city | None |
| Environment Canada, US NOAA or European ECMWF model | That service's own computer model, through Open-Meteo. Where it has no forecast, you get the best mix | None |
| [WeatherAPI.com](https://www.weatherapi.com/) | Three days ahead | [Free](https://www.weatherapi.com/signup.aspx) |
| [Pirate Weather](https://pirateweather.net/) | Seven days ahead | [Free](https://pirateweather.net/) |

To use a key, choose the service, then paste your key under **API key**. A new key can take a while to work. Wisp encrypts it for your Windows account, and the plugin only sends it to the service it is for.

Weather data by [Open-Meteo.com](https://open-meteo.com/) is under [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/) and free for [non-commercial use](https://open-meteo.com/en/terms). This plugin rounds the numbers and puts them in words. With your own key, that service's terms apply to you.

**The forecasts are for general information only.** They are estimates and can be wrong, so don't rely on them alone where safety is at stake. This plugin doesn't show official weather warnings: follow your weather service for those.

## Privacy

- The plugin asks for a new forecast every 30 minutes, and sends only your city's position and, if the service needs one, your key.
- City names are looked up at Open-Meteo, whichever service you choose.
- Like any website, these services see your internet address. The plugin never asks Windows where you are.
- Your city and the last forecast are kept in the plugin's own data folder.

## Build

On Windows with [Rust](https://rustup.rs): `cargo test`, then `cargo build --release`. Put `target\release\wisp-weather.exe`, `plugin.toml` and `icon.png` in a folder named `weather@wemeetagain416`. How it works is in [docs/design.md](docs/design.md).

## License

[MIT](LICENSE). Parts come from Wisp's own plugins by Sumir Seth. Not an official Wisp plugin.
