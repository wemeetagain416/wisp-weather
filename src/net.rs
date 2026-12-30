//! Asks the services, on a thread of its own.

use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::time::Duration;

use crate::forecast::Forecast;
use crate::http::{self, Server};
use crate::places::{self, Place};
use crate::services::Service;

const AGENT: &str = concat!("wisp-weather/", env!("CARGO_PKG_VERSION"), " (github.com/wemeetagain416/wisp-weather)");

#[cfg(not(feature = "rehearsal"))]
const CITIES: Server = Server { host: "geocoding-api.open-meteo.com", port: 443, secure: true };
#[cfg(feature = "rehearsal")]
const CITIES: Server = Service::Best.server();

/// How long typing has to rest before a city is looked up.
const REST: Duration = Duration::from_millis(300);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Asker {
    /// The launcher, with the number of its query.
    Launcher(u64),
    Setting,
}

/// What to fetch. The answer comes back with the ticket.
pub struct Order {
    pub ticket: u64,
    pub place: Place,
    pub service: Service,
    /// Empty for a service that needs none. Never printed or saved.
    pub key: String,
}

pub enum Job {
    Forecast(Order),
    Find(Asker, String),
}

/// Why there is no answer.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Failed {
    /// The status, if there was an answer at all.
    pub status: u32,
    /// The wait the service asked for.
    pub wait: Option<Duration>,
}

#[derive(Debug)]
pub enum Answer {
    Forecast(u64, Result<Forecast, Failed>),
    Found(Asker, String, Result<Vec<Place>, Failed>),
}

/// Starts the thread. It ends when the sender is dropped.
pub fn start(answer: impl Fn(Answer) + Send + 'static) -> std::io::Result<Sender<Job>> {
    let (send, jobs) = channel();
    let ask = |server: &Server, path: &str| match http::get(server, AGENT, path) {
        Ok(response) if response.status == 200 => Ok(response.body),
        Ok(response) => Err(Failed { status: response.status, wait: response.retry_after }),
        Err(_) => Err(Failed::default()),
    };
    std::thread::Builder::new().name("Wisp weather".into()).spawn(move || {
        work(&jobs, answer, |service, path| ask(&service.server(), path), |path| ask(&CITIES, path));
    })?;
    Ok(send)
}

fn work(
    jobs: &Receiver<Job>,
    answer: impl Fn(Answer),
    forecasts: impl Fn(Service, &str) -> Result<Vec<u8>, Failed>,
    cities: impl Fn(&str) -> Result<Vec<u8>, Failed>,
) {
    let find = |text: &str| {
        let ask = |text: &str| places::parse(&cities(&places::path(text))?).ok_or(Failed::default());
        let found = ask(text)?;
        match places::with_comma(text) {
            Some(text) if found.is_empty() => ask(&text),
            _ => Ok(found),
        }
    };
    let fetch = |order: &Order| {
        let ask = |service: Service| {
            let body = forecasts(service, &service.path(&order.place, &order.key))?;
            service.parse(&body, crate::unix_now()).ok_or(Failed::default())
        };
        match ask(order.service) {
            // That model doesn't cover the place, or Open-Meteo dropped it.
            Err(failed) if order.service.model().is_some() && matches!(failed.status, 0 | 400) => {
                ask(Service::Best).map(|forecast| Forecast { general: true, ..forecast })
            }
            answer => answer,
        }
    };
    // Only the newest of each kind matters.
    let (mut place, mut setting, mut launcher) = (None, None, None);
    loop {
        let next = if launcher.is_some() {
            match jobs.recv_timeout(REST) {
                Ok(job) => Some(job),
                Err(RecvTimeoutError::Timeout) => None,
                Err(RecvTimeoutError::Disconnected) => return,
            }
        } else if place.is_some() || setting.is_some() {
            jobs.try_recv().ok()
        } else {
            match jobs.recv() {
                Ok(job) => Some(job),
                Err(_) => return,
            }
        };
        let quiet = next.is_none();
        match next {
            Some(Job::Forecast(new)) => place = Some(new),
            Some(Job::Find(Asker::Setting, text)) => setting = Some(text),
            Some(Job::Find(asker, text)) => {
                launcher = Some((asker, text));
                continue;
            }
            None => {}
        }
        if let Some(order) = place.take() {
            answer(Answer::Forecast(order.ticket, fetch(&order)));
        }
        if let Some(text) = setting.take() {
            let found = find(&text);
            answer(Answer::Found(Asker::Setting, text, found));
        }
        if quiet && let Some((asker, text)) = launcher.take() {
            let found = find(&text);
            answer(Answer::Found(asker, text, found));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    #[test]
    fn looks_up_only_the_last_word_typed() {
        let (send, jobs) = channel();
        for (query, text) in [(1, "ot"), (2, "otta"), (3, "ottawa ontario")] {
            send.send(Job::Find(Asker::Launcher(query), text.into())).unwrap();
        }
        let place = places::tests::ottawa();
        send.send(Job::Forecast(Order { ticket: 8, place, service: Service::Canada, key: String::new() })).unwrap();
        send.send(Job::Find(Asker::Setting, "nowhere".into())).unwrap();
        let (asked, answers) = (Mutex::new(Vec::new()), Mutex::new(Vec::new()));
        let done = Mutex::new(Some(send));
        work(
            &jobs,
            |answer| {
                if matches!(answer, Answer::Found(Asker::Launcher(_), ..)) {
                    done.lock().unwrap().take();
                }
                answers.lock().unwrap().push(answer);
            },
            // Only the general mix has an answer.
            |service, path| match service {
                Service::Best => Ok(crate::forecast::tests::answer(3, &[], None).into()),
                _ => {
                    assert!(path.ends_with("models=gem_seamless"));
                    Err(Failed { status: 400, wait: None })
                }
            },
            |path| {
                asked.lock().unwrap().push(path.split('&').next().unwrap().to_owned());
                Ok(if path.contains("%2C") { places::tests::OTTAWA } else { "{}" }.into())
            },
        );
        let asked = asked.into_inner().unwrap();
        assert_eq!(
            asked,
            ["nowhere", "ottawa%20ontario", "ottawa%2C%20ontario"].map(|name| format!("/v1/search?name={name}"))
        );
        let answers = answers.into_inner().unwrap();
        assert!(matches!(&answers[0], Answer::Forecast(8, Ok(forecast)) if forecast.general));
        assert!(
            matches!(&answers[1], Answer::Found(Asker::Setting, text, Ok(found)) if text == "nowhere" && found.is_empty())
        );
        assert!(matches!(&answers[2], Answer::Found(Asker::Launcher(3), _, Ok(found)) if found.len() == 2));
        assert_eq!(answers.len(), 3);
    }
}
