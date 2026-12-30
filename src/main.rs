//! The weather in Wisp's dock and launcher.
//! The Wisp side follows the plugins from https://github.com/SumirSeth/wisp-plugins.

mod forecast;
mod http;
mod icons;
mod local;
mod net;
mod places;
mod services;
mod weather;

use std::io;
use std::path::PathBuf;
use std::sync::mpsc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use icons::{SKIES, Sent};
use local::Store;
use net::{Answer, Asker, Job};
use weather::{CREDIT, Choice, PAGE, REFRESH, Weather};
use wisp_plugin_api::{
    self as api, DockView, LauncherItems, Message, Route,
    lifecycle::{Plugin, PluginEvent},
};

const ID: &str = "weather@wemeetagain416";

/// How often the time on show and the next fetch are looked at.
const TICK: Duration = Duration::from_secs(20);

/// How long the first view waits for the settings, in milliseconds.
const SETTLE: u64 = 1_000;

type Failure = Box<dyn std::error::Error>;

#[allow(clippy::large_enum_variant)] // Requests come one at a time.
enum Event {
    Request(Message),
    Answer(Answer),
    Disconnected,
}

fn main() -> Result<(), Failure> {
    let mut args = std::env::args_os().skip(1);
    let usage = "Wisp starts this companion with --pipe <name> [--data <path>]";
    let (Some(flag), Some(name)) = (args.next(), args.next()) else {
        return Err(usage.into());
    };
    let data = match (args.next(), args.next(), args.next()) {
        (None, None, None) => None,
        (Some(key), Some(path), None) if key == "--data" => Some(PathBuf::from(path)),
        _ => return Err(usage.into()),
    };
    if flag != "--pipe" || !name.to_string_lossy().starts_with(r"\\.\pipe\wisp-plugin-") {
        return Err("Expected a local Wisp plugin pipe".into());
    }
    roomy(move || run(wisp_plugin_pipe::Pipe::open(&name)?, data))?;
    Ok(())
}

/// Runs `work` on a thread with a large stack. Wisp's messages are big and
/// live on the stack, several at a time.
fn roomy(work: impl FnOnce() -> Result<(), Failure> + Send + 'static) -> Result<(), String> {
    let work = move || work().map_err(|error| error.to_string());
    let thread = std::thread::Builder::new().stack_size(16 << 20).spawn(work).map_err(|error| error.to_string())?;
    thread.join().unwrap_or_else(|_| Err("the weather plugin stopped".into()))
}

fn read_message(mut input: impl io::Read) -> io::Result<Message> {
    let mut frame = [0; api::HEADER + api::MAX_FRAME];
    let (header, payload) = frame.split_first_chunk_mut::<{ api::HEADER }>().unwrap();
    input.read_exact(header)?;
    let len = api::payload_len(*header).map_err(io::Error::other)?;
    input.read_exact(&mut payload[..len])?;
    api::decode(&frame[..api::HEADER + len]).map_err(io::Error::other)
}

fn write_message(message: &Message, mut output: impl io::Write) -> io::Result<()> {
    let mut frame = [0; api::HEADER + api::MAX_FRAME];
    let len = api::encode(message, &mut frame).map_err(io::Error::other)?;
    output.write_all(&frame[..len])
}

pub fn unix_now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |elapsed| elapsed.as_secs())
}

/// Sends the icons in use if Wisp hasn't got them. False if it takes no more.
fn stock(weather: &Weather, sent: &mut Sent, connection: &Plugin, mut pipe: impl io::Write) -> Result<bool, Failure> {
    let shelf = weather.shelf();
    match sent.need(shelf) {
        None => return Ok(false),
        Some(false) => {}
        Some(true) => {
            for sky in 0..SKIES {
                write_message(&connection.register_icon(shelf.id(sky), shelf.image(sky)?)?, &mut pipe)?;
            }
        }
    }
    Ok(true)
}

fn run(mut pipe: wisp_plugin_pipe::Pipe, data: Option<PathBuf>) -> Result<(), Failure> {
    let started = Instant::now();
    let tick = || started.elapsed().as_millis().try_into().unwrap_or(u64::MAX);
    let mut connection = Plugin::connected(5_000);
    let init = read_message(&mut pipe)?;
    let PluginEvent::Initialize(id) = connection.received(tick(), 5_000, ID, init)? else {
        return Err("Unexpected Wisp plugin handshake".into());
    };
    write_message(&connection.reply(tick(), id, true)?, &mut pipe)?;

    let (send, events) = mpsc::channel();
    let jobs = net::start({
        let send = send.clone();
        move |answer| {
            let _ = send.send(Event::Answer(answer));
        }
    })?;
    let reader = pipe.reader()?;
    let input = std::thread::Builder::new().name("Wisp weather input".into()).spawn(move || {
        if let Ok(mut input) = reader.open() {
            while let Ok(request) = read_message(&mut input) {
                if send.send(Event::Request(request)).is_err() {
                    return;
                }
            }
        }
        let _ = send.send(Event::Disconnected);
    })?;

    let store = Store::new(data);
    let mut weather = Weather::new(store.load(), local::clock24());
    let outside = Outside { store, ask: move |job| drop(jobs.send(job)), browse };
    let result = serve(&mut pipe, &mut connection, &mut weather, &outside, &events, tick, unix_now);
    connection.close(tick());
    drop(events);
    pipe.stop();
    let _ = input.join();
    result
}

/// Off this thread: a browser can take seconds, and Wisp waits for a reply.
fn browse(address: String) {
    let _ = std::thread::Builder::new().spawn(move || local::browse(&address));
}

/// What the plugin does besides talking to Wisp. The tests stand in for it.
struct Outside<A: Fn(Job), B: Fn(String)> {
    store: Store,
    ask: A,
    browse: B,
}

fn serve(
    mut pipe: impl io::Write,
    connection: &mut Plugin,
    weather: &mut Weather,
    outside: &Outside<impl Fn(Job), impl Fn(String)>,
    events: &mpsc::Receiver<Event>,
    tick: impl Fn() -> u64,
    clock: impl Fn() -> u64,
) -> Result<(), Failure> {
    let mut shown: Option<Box<DockView>> = None;
    let mut sent = Sent::default();
    let mut look_known = false;
    let page = |weather: &Weather| weather.saved.place.as_ref().map(places::Place::page);
    loop {
        // Wisp tells the settings and the look of the dock right after the
        // start. Without waiting for them the wrong icons would flash up.
        let waiting = !(weather.settled && look_known) && tick() < SETTLE;
        if !waiting {
            weather.settled = true;
            for job in weather.jobs(clock()) {
                (outside.ask)(job);
            }
            if !stock(weather, &mut sent, connection, &mut pipe)? {
                // Wisp starts the plugin again, with room for this set.
                return Ok(());
            }
            // Wisp counts a plugin as ready after its first view.
            let view = Box::new(weather.view(clock())?);
            if shown.as_ref() != Some(&view) {
                write_message(&connection.view(Some((*view).clone()))?, &mut pipe)?;
                shown = Some(view);
            }
        }
        let results = |id: api::Number, items: LauncherItems| Message::V01(Route::Results { id, done: true, items });
        let request = match events.recv_timeout(if waiting { Duration::from_millis(50) } else { TICK }) {
            Ok(Event::Request(request)) => request,
            Ok(Event::Answer(answer)) => {
                let query = matches!(answer, Answer::Found(Asker::Launcher(_), ..));
                if let Some((id, items)) = weather.answered(answer, clock())?
                    && let Some(id) = api::Number::new(id)
                {
                    write_message(&results(id, items), &mut pipe)?;
                }
                if !query {
                    outside.store.save(&weather.saved);
                }
                continue;
            }
            Err(mpsc::RecvTimeoutError::Timeout) => continue,
            Ok(Event::Disconnected) | Err(mpsc::RecvTimeoutError::Disconnected) => return Ok(()),
        };
        let now = tick();
        match connection.received(now, now.saturating_add(2_000), ID, request)? {
            // These mean the same on any view, so a click on one that was
            // just replaced still counts.
            PluginEvent::Activate { id, action, .. } => {
                match action {
                    REFRESH => weather.refresh(clock()),
                    PAGE => page(weather).into_iter().for_each(&outside.browse),
                    CREDIT => (outside.browse)(weather.site().into()),
                    _ => {}
                }
                let known = matches!(action, REFRESH | PAGE | CREDIT);
                write_message(&connection.reply(tick(), id, known)?, &mut pipe)?;
            }
            PluginEvent::Query { id, text } => match weather.rows(text.as_str(), clock())? {
                Some(items) => write_message(&results(id, items), &mut pipe)?,
                None => (outside.ask)(Job::Find(Asker::Launcher(id.get()), text.as_str().to_owned())),
            },
            PluginEvent::OpenResult { id, action } => {
                let choice = weather.choice(action);
                let known = choice.is_some();
                match choice {
                    Some(Choice::Use(place)) => {
                        weather.choose(*place);
                        outside.store.save(&weather.saved);
                    }
                    Some(Choice::Page) => page(weather).into_iter().for_each(&outside.browse),
                    Some(Choice::Credit) => (outside.browse)(weather.site().into()),
                    Some(Choice::Nothing) | None => {}
                }
                write_message(&connection.reply(tick(), id, known)?, &mut pipe)?;
            }
            PluginEvent::Settings(settings) => {
                if weather.settings(&settings) {
                    outside.store.save(&weather.saved);
                }
            }
            PluginEvent::Environment(environment) => {
                weather.light = !environment.dark;
                look_known = true;
            }
            PluginEvent::Scroll { id, .. }
            | PluginEvent::TileActivate { id, .. }
            | PluginEvent::NotificationActivate { id, .. }
            | PluginEvent::ClockActivate { id, .. } => {
                write_message(&connection.reply(tick(), id, false)?, &mut pipe)?;
            }
            PluginEvent::Shortcut { id, .. } => {
                write_message(&connection.shortcut_reply(tick(), id)?, &mut pipe)?;
            }
            PluginEvent::Initialize(_) => return Err("Unexpected Wisp plugin handshake".into()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use forecast::tests::{NOW, answer};
    use places::tests::ottawa;
    use std::cell::RefCell;

    /// Runs the real loop and checks what it sends with Wisp's own rules.
    #[test]
    fn talks_to_wisp() {
        roomy(|| {
            talk();
            Ok(())
        })
        .unwrap();
    }

    fn talk() {
        let mut host = api::lifecycle::Host::starting(1, 60_000, true);
        let mut plugin = Plugin::connected(60_000);
        let hello = host.connected(0, api::PluginId::parse(ID).unwrap()).unwrap();
        let PluginEvent::Initialize(id) = plugin.received(0, 60_000, ID, hello).unwrap() else {
            panic!("no handshake");
        };
        let mut wire = Vec::new();
        write_message(&plugin.reply(0, id, true).unwrap(), &mut wire).unwrap();

        let number = |n| api::Number::new(n).unwrap();
        let ask = |id, words: &str| {
            Event::Request(Message::V01(Route::Query { id: number(id), text: api::QueryText::new(words).unwrap() }))
        };
        let open = |id, action| Event::Request(Message::V01(Route::OpenResult { id: number(id), action }));
        let click = |id, action| {
            let (section, revision) = (api::Section::FIRST, api::Number::MIN);
            Event::Request(Message::V01(Route::Activate { section, id: number(id), revision, action }))
        };
        let mut settings = api::Settings::default();
        settings.push("city", api::SettingValue::text("").unwrap()).unwrap();
        settings.push("dock", api::SettingValue::text("card").unwrap()).unwrap();
        let environment = api::Environment {
            dark: true,
            accent: [0; 3],
            edge: api::Edge::Bottom,
            dpi: std::num::NonZeroU16::new(96).unwrap(),
            language: api::Text::new("en").unwrap(),
            reduced_motion: false,
        };
        let forecast = forecast::open_meteo::parse(answer(3, &[3, 3, 73], Some(60)).as_bytes(), NOW).unwrap();
        let (send, events) = mpsc::channel();
        for event in [
            Event::Request(Message::V01(Route::Settings(settings))),
            Event::Request(Message::V01(Route::Environment(environment))),
            ask(1, "ottawa"),
            Event::Answer(Answer::Found(Asker::Launcher(1), "ottawa".into(), Ok(vec![ottawa()]))),
            open(1, 0),
            Event::Answer(Answer::Forecast(1, Ok(forecast))),
            ask(2, ""),
            click(2, PAGE),
            click(3, CREDIT),
            click(4, 99),
            Event::Disconnected,
        ] {
            send.send(event).unwrap();
        }
        let (asked, opened) = (RefCell::new(Vec::new()), RefCell::new(Vec::new()));
        let outside = Outside {
            store: Store::new(None),
            ask: |job| asked.borrow_mut().push(matches!(job, Job::Forecast(_))),
            browse: |address| opened.borrow_mut().push(address),
        };
        let mut weather = Weather::default();
        serve(&mut wire, &mut plugin, &mut weather, &outside, &events, || 0, || NOW).unwrap();
        assert_eq!(*asked.borrow(), [false, true]);
        assert!(opened.borrow()[0].contains("yr.no") && opened.borrow()[1].contains("open-meteo.com"));

        let mut wire = wire.as_slice();
        let (mut titles, mut accepted, mut rows, mut icons) = (Vec::new(), 0, Vec::new(), 0);
        while !wire.is_empty() {
            match read_message(&mut wire).unwrap() {
                Message::V01(Route::Activated { accepted: yes, .. }) => accepted += usize::from(yes),
                Message::V01(Route::Results { items, .. }) => rows.push(items.len()),
                Message::V01(Route::RegisterIcon { .. }) => icons += 1,
                message => {
                    if let api::lifecycle::HostEvent::View(_, Some(view)) = host.received(1, 0, message).unwrap() {
                        titles.push(view.card.unwrap().subtitle.unwrap().as_str().to_owned());
                    }
                }
            }
        }
        assert_eq!((accepted, rows, icons), (3, vec![1, 8], SKIES));
        assert_eq!(titles, ["Choose your city", "Loading\u{2026}", "Snow at 4 PM"]);
    }
}
