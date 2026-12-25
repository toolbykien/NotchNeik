//! Dịch vụ Thời tiết nền (Open-Meteo + `ipwho.is` khi không chỉ định thành phố).
//! Chỉ chạy khi bật cả Thời tiết và trang Dashboard; cập nhật mỗi 30 phút.

use crate::events::{AppEvent, EventSink};
use crate::services::http::{self, Client};
use notchneik_core::weather;
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::thread::JoinHandle;
use std::time::Duration;

const REFRESH_EVERY: Duration = Duration::from_secs(30 * 60);
const RETRY_BASE_S: u64 = 15;
const RETRY_MAX_S: u64 = 300;
const USER_AGENT: &str = concat!("NotchNeik/", env!("CARGO_PKG_VERSION"), " (Windows; Weather)");
const TIMEOUT: Duration = Duration::from_secs(8);

enum Msg {
    SetCity(String),
    Refresh,
    Shutdown,
}

pub struct WeatherService {
    tx: Sender<Msg>,
    thread: Option<JoinHandle<()>>,
}

impl WeatherService {
    pub fn start(sink: EventSink, initial_city: String) -> std::io::Result<Self> {
        let (tx, rx) = mpsc::channel();
        let thread = std::thread::Builder::new()
            .name("notchneik-weather".into())
            .spawn(move || worker_main(sink, rx, initial_city))?;
        Ok(Self { tx, thread: Some(thread) })
    }

    pub fn set_city(&self, city: &str) {
        let _ = self.tx.send(Msg::SetCity(city.trim().to_string()));
    }

    pub fn refresh(&self) {
        let _ = self.tx.send(Msg::Refresh);
    }
}

impl Drop for WeatherService {
    fn drop(&mut self) {
        let _ = self.tx.send(Msg::Shutdown);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

fn worker_main(sink: EventSink, rx: mpsc::Receiver<Msg>, mut city: String) {
    crate::services::background_thread();
    let _com = http::MtaGuard::new();
    let mut cached_coords: Option<(f64, f64, String)> = None;
    let mut fetch_now = true;
    let mut fail_streak: u32 = 0;

    loop {
        if fetch_now {
            let mut ok = false;
            if let Ok(client) = Client::new(USER_AGENT) {
                let coords = if let Some(c) = cached_coords.clone() {
                    Some(c)
                } else if !city.trim().is_empty() {
                    let url = weather::geocode_url(&city);
                    match client.get(&url, TIMEOUT) {
                        Ok(r) if r.status == 200 => {
                            let parsed = weather::parse_geocode(&r.body);
                            if parsed.is_none() {
                                crate::pwarn!("weather: geocode returned no match for '{city}'");
                            }
                            parsed
                        }
                        Ok(r) => {
                            crate::pwarn!("weather: geocode HTTP {}", r.status);
                            None
                        }
                        Err(e) => {
                            crate::pwarn!("weather: geocode failed ({e})");
                            None
                        }
                    }
                } else {
                    resolve_ip_geo(&client)
                };

                if let Some((lat, lon, resolved)) = coords {
                    cached_coords = Some((lat, lon, resolved.clone()));
                    let url = weather::forecast_url(lat, lon);
                    match client.get(&url, TIMEOUT) {
                        Ok(resp) if resp.status == 200 => {
                            let label = if !resolved.is_empty() { resolved } else { city.clone() };
                            if let Some(info) = weather::parse_forecast(&resp.body, label, crate::clock::unix_now()) {
                                sink.send(AppEvent::Weather(info));
                                ok = true;
                            } else {
                                crate::pwarn!("weather: invalid forecast payload");
                            }
                        }
                        Ok(resp) => crate::pwarn!("weather: forecast HTTP {}", resp.status),
                        Err(e) => crate::pwarn!("weather: forecast failed ({e})"),
                    }
                }
            }
            if ok {
                fail_streak = 0;
            } else {
                fail_streak = fail_streak.saturating_add(1);
            }
            fetch_now = false;
        }

        let wait = if fail_streak == 0 {
            REFRESH_EVERY
        } else {
            let secs = (RETRY_BASE_S << fail_streak.saturating_sub(1).min(4)).min(RETRY_MAX_S);
            Duration::from_secs(secs)
        };

        match rx.recv_timeout(wait) {
            Ok(Msg::Shutdown) | Err(RecvTimeoutError::Disconnected) => break,
            Ok(Msg::Refresh) => {
                cached_coords = None;
                fail_streak = 0;
                fetch_now = true;
            }
            Ok(Msg::SetCity(new_city)) => {
                if new_city != city {
                    city = new_city;
                    cached_coords = None;
                    fail_streak = 0;
                    fetch_now = true;
                }
            }
            Err(RecvTimeoutError::Timeout) => {
                fetch_now = true;
            }
        }
    }
}

fn resolve_ip_geo(client: &Client) -> Option<(f64, f64, String)> {
    for url in weather::IP_GEO_URLS {
        match client.get(url, TIMEOUT) {
            Ok(r) if r.status == 200 => {
                if let Some((lat, lon, city)) = weather::parse_ip_geo(&r.body) {
                    crate::pinfo!("weather: IP location resolved via {url}");
                    return Some((lat, lon, city));
                }
                crate::pwarn!("weather: IP geo invalid payload from {url}");
            }
            Ok(r) => crate::pwarn!("weather: IP geo HTTP {} from {url}", r.status),
            Err(e) => crate::pwarn!("weather: IP geo failed from {url} ({e})"),
        }
    }
    None
}
