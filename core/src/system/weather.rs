//! Thời tiết gọn nhẹ từ Open-Meteo (không cần API key) kèm tự định vị IP
//! (`ipwho.is`) hoặc tìm kiếm theo tên thành phố.

use crate::urlenc::with_query;
use serde::Deserialize;
use serde_json::Value;

pub const IP_GEO_URLS: [&str; 4] = [
    "https://get.geojs.io/v1/ip/geo.json",
    "https://ipwho.is/",
    "https://ipinfo.io/json",
    "https://ipapi.co/json/",
];
pub const IP_GEO_URL: &str = IP_GEO_URLS[0];

#[derive(Clone, Debug, Default, PartialEq)]
pub struct WeatherInfo {
    pub city: String,
    pub temp_c: f32,
    pub code: u16,
    pub high_c: Option<f32>,
    pub low_c: Option<f32>,
    pub fetched_at: i64,
}

/// Nhãn tình trạng thời tiết ngắn theo mã WMO.
pub fn condition_label(code: u16) -> &'static str {
    match code {
        0 => crate::t!("Clear", "Trời quang"),
        1..=3 => crate::t!("Partly cloudy", "Ít mây"),
        45 | 48 => crate::t!("Fog", "Sương mù"),
        51..=67 | 80..=82 => crate::t!("Rain", "Có mưa"),
        71..=77 | 85..=86 => crate::t!("Snow", "Có tuyết"),
        95..=99 => crate::t!("Storm", "Giông bão"),
        _ => crate::t!("Cloudy", "Nhiều mây"),
    }
}

pub fn geocode_url(city: &str) -> String {
    with_query(
        "https://geocoding-api.open-meteo.com/v1/search",
        &[("name", city.trim()), ("count", "1"), ("language", "en"), ("format", "json")],
    )
}

pub fn forecast_url(lat: f64, lon: f64) -> String {
    format!(
        "https://api.open-meteo.com/v1/forecast?latitude={lat:.4}&longitude={lon:.4}&current=temperature_2m,weather_code&daily=temperature_2m_max,temperature_2m_min&timezone=auto&forecast_days=1"
    )
}

fn json_f64(v: &Value) -> Option<f64> {
    if let Some(n) = v.as_f64() {
        return n.is_finite().then_some(n);
    }
    let s = v.as_str()?.trim();
    let n = s.parse::<f64>().ok()?;
    n.is_finite().then_some(n)
}

fn json_text(v: &Value, keys: &[&str]) -> Option<String> {
    for &k in keys {
        if let Some(s) = v.get(k).and_then(Value::as_str).map(str::trim) {
            if !s.is_empty() {
                return Some(s.to_string());
            }
        }
    }
    None
}

/// Phân tích JSON định vị IP từ nhiều nhà cung cấp (`get.geojs.io`, `ipwho.is`,
/// `ipinfo.io`, `ipapi.co`). Hỗ trợ cả tọa độ kiểu số lẫn chuỗi.
pub fn parse_ip_geo(json: &str) -> Option<(f64, f64, String)> {
    let v: Value = serde_json::from_str(json).ok()?;
    if v.get("success").and_then(Value::as_bool) == Some(false) {
        return None;
    }
    if v.get("error").and_then(Value::as_bool) == Some(true) {
        return None;
    }
    let pair = |a: &str, b: &str| {
        let lat = json_f64(v.get(a)?)?;
        let lon = json_f64(v.get(b)?)?;
        Some((lat, lon))
    };
    let (lat, lon) = pair("latitude", "longitude").or_else(|| pair("lat", "lon")).or_else(|| {
        let loc = v.get("loc").and_then(Value::as_str)?;
        let (a, b) = loc.split_once(',')?;
        let lat = a.trim().parse::<f64>().ok()?;
        let lon = b.trim().parse::<f64>().ok()?;
        (lat.is_finite() && lon.is_finite()).then_some((lat, lon))
    })?;
    let city = json_text(&v, &["city", "region", "region_name", "country_name", "country"]).unwrap_or_default();
    Some((lat, lon, city))
}

#[derive(Deserialize)]
struct GeocodeResp {
    #[serde(default)]
    results: Vec<GeocodeItem>,
}

#[derive(Deserialize)]
struct GeocodeItem {
    name: String,
    latitude: f64,
    longitude: f64,
}

pub fn parse_geocode(json: &str) -> Option<(f64, f64, String)> {
    let r: GeocodeResp = serde_json::from_str(json).ok()?;
    let first = r.results.into_iter().next()?;
    if !first.latitude.is_finite() || !first.longitude.is_finite() {
        return None;
    }
    Some((first.latitude, first.longitude, first.name))
}

#[derive(Deserialize)]
struct ForecastResp {
    current: Option<CurrentWeather>,
    #[serde(default)]
    daily: Option<DailyWeather>,
}

#[derive(Deserialize)]
struct CurrentWeather {
    temperature_2m: f32,
    #[serde(default)]
    weather_code: u16,
}

#[derive(Deserialize)]
struct DailyWeather {
    #[serde(default)]
    temperature_2m_max: Vec<f32>,
    #[serde(default)]
    temperature_2m_min: Vec<f32>,
}

pub fn parse_forecast(json: &str, city: String, now: i64) -> Option<WeatherInfo> {
    let r: ForecastResp = serde_json::from_str(json).ok()?;
    let cur = r.current?;
    if !cur.temperature_2m.is_finite() {
        return None;
    }
    let high_c = r.daily.as_ref().and_then(|d| d.temperature_2m_max.first().copied());
    let low_c = r.daily.as_ref().and_then(|d| d.temperature_2m_min.first().copied());
    Some(WeatherInfo {
        city,
        temp_c: cur.temperature_2m,
        code: cur.weather_code,
        high_c,
        low_c,
        fetched_at: now,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_ip_geo_geocode_and_forecast() {
        let ip = r#"{"success":true,"latitude":21.0285,"longitude":105.8542,"city":"Hanoi"}"#;
        assert_eq!(parse_ip_geo(ip), Some((21.0285, 105.8542, "Hanoi".into())));
        assert_eq!(parse_ip_geo(r#"{"success":false}"#), None);
        assert_eq!(parse_ip_geo(r#"{"error":true,"reason":"RateLimited"}"#), None);

        // get.geojs.io: string latitude/longitude
        let geojs = r#"{"latitude":"10.8231","longitude":"106.6297","city":"Ho Chi Minh City"}"#;
        assert_eq!(parse_ip_geo(geojs), Some((10.8231, 106.6297, "Ho Chi Minh City".into())));

        // ipinfo.io: "loc":"lat,lon"
        let ipinfo = r#"{"city":"Da Nang","region":"Da Nang","loc":"16.0544,108.2022"}"#;
        assert_eq!(parse_ip_geo(ipinfo), Some((16.0544, 108.2022, "Da Nang".into())));

        // ipapi.co: fallback to country_name when city missing
        let ipapi = r#"{"latitude":21.03,"longitude":105.85,"country_name":"Vietnam"}"#;
        assert_eq!(parse_ip_geo(ipapi), Some((21.03, 105.85, "Vietnam".into())));

        let geo = r#"{"results":[{"name":"Ho Chi Minh City","latitude":10.8231,"longitude":106.6297}]}"#;
        assert_eq!(parse_geocode(geo), Some((10.8231, 106.6297, "Ho Chi Minh City".into())));

        let fc =
            r#"{"current":{"temperature_2m":29.4,"weather_code":2},"daily":{"temperature_2m_max":[33.0],"temperature_2m_min":[24.5]}}"#;
        let w = parse_forecast(fc, "Hanoi".into(), 123).unwrap();
        assert_eq!(w.city, "Hanoi");
        assert!((w.temp_c - 29.4).abs() < 1e-4);
        assert_eq!(w.code, 2);
        assert_eq!(w.high_c, Some(33.0));
        assert_eq!(w.low_c, Some(24.5));
        assert_eq!(w.fetched_at, 123);
    }

    #[test]
    fn maps_wmo_condition_labels() {
        let _en = crate::i18n::scoped(crate::i18n::Lang::En);
        assert_eq!(condition_label(0), "Clear");
        assert_eq!(condition_label(2), "Partly cloudy");
        assert_eq!(condition_label(61), "Rain");
        assert_eq!(condition_label(95), "Storm");
    }
}
