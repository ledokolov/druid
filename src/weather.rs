//! Город и погода для новой вкладки — через Open-Meteo (бесплатно, без ключа и регистрации).
//! Город пользователь выбирает сам; местоположение по IP не определяем.

use std::time::{Duration, Instant};

use serde::Serialize;
use serde_json::Value;

use crate::settings::Region;

/// Погода сейчас.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Weather {
    pub temperature: f64,
    pub feels_like: f64,
    pub description: &'static str,
    /// Имя значка: clear, partly, cloudy, fog, drizzle, rain, snow, storm.
    pub icon: &'static str,
    pub is_day: bool,
    pub wind: f64,
}

fn encode(s: &str) -> String {
    s.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => (b as char).to_string(),
            _ => format!("%{b:02X}"),
        })
        .collect()
}

fn get_json(url: &str) -> Result<Value, String> {
    let body = crate::net::agent()
        .get(url)
        .config()
        .timeout_global(Some(Duration::from_secs(10)))
        .build()
        .call()
        .and_then(|mut r| r.body_mut().read_to_string())
        .map_err(|e| format!("сервис погоды недоступен ({e})"))?;
    serde_json::from_str(&body).map_err(|_| "сервис погоды ответил непонятно".to_string())
}

/// Поиск города по названию.
pub fn search_city(query: &str) -> Result<Vec<Region>, String> {
    let query = query.trim();
    if query.chars().count() < 2 {
        return Ok(Vec::new());
    }
    let url = format!("https://geocoding-api.open-meteo.com/v1/search?count=8&language=ru&format=json&name={}", encode(query));
    Ok(parse_cities(&get_json(&url)?))
}

fn parse_cities(json: &Value) -> Vec<Region> {
    json["results"]
        .as_array()
        .map(|items| {
            items
                .iter()
                .filter_map(|c| {
                    Some(Region {
                        name: c["name"].as_str()?.to_string(),
                        admin: c["admin1"].as_str().unwrap_or("").to_string(),
                        country: c["country"].as_str().unwrap_or("").to_string(),
                        latitude: c["latitude"].as_f64()?,
                        longitude: c["longitude"].as_f64()?,
                    })
                })
                .collect()
        })
        .unwrap_or_default()
}

pub fn fetch(region: &Region) -> Result<Weather, String> {
    let url = format!(
        "https://api.open-meteo.com/v1/forecast?latitude={:.4}&longitude={:.4}\
         &current=temperature_2m,apparent_temperature,weather_code,is_day,wind_speed_10m&wind_speed_unit=ms&timezone=auto",
        region.latitude, region.longitude
    );
    parse_weather(&get_json(&url)?).ok_or_else(|| "нет данных о погоде".to_string())
}

fn parse_weather(json: &Value) -> Option<Weather> {
    let c = &json["current"];
    let code = c["weather_code"].as_u64()? as u32;
    let (description, icon) = describe(code);
    Some(Weather {
        temperature: c["temperature_2m"].as_f64()?,
        feels_like: c["apparent_temperature"].as_f64().unwrap_or(f64::NAN),
        description,
        icon,
        is_day: c["is_day"].as_u64().unwrap_or(1) == 1,
        wind: c["wind_speed_10m"].as_f64().unwrap_or(0.0),
    })
}

/// Коды погоды WMO → описание и значок.
pub fn describe(code: u32) -> (&'static str, &'static str) {
    match code {
        0 => ("Ясно", "clear"),
        1 => ("Преимущественно ясно", "clear"),
        2 => ("Переменная облачность", "partly"),
        3 => ("Пасмурно", "cloudy"),
        45 | 48 => ("Туман", "fog"),
        51 | 53 | 55 | 56 | 57 => ("Морось", "drizzle"),
        61 | 63 | 80 | 81 => ("Дождь", "rain"),
        65 | 82 => ("Ливень", "rain"),
        66 | 67 => ("Ледяной дождь", "rain"),
        71 | 73 | 77 | 85 => ("Снег", "snow"),
        75 | 86 => ("Снегопад", "snow"),
        95 => ("Гроза", "storm"),
        96 | 99 => ("Гроза с градом", "storm"),
        _ => ("Погода", "cloudy"),
    }
}

/// Погода кешируется на 20 минут, чтобы не спрашивать сервис при каждой новой вкладке.
#[derive(Default)]
pub struct Cache {
    entry: Option<(Region, Instant, Weather)>,
}

impl Cache {
    const TTL: Duration = Duration::from_secs(20 * 60);

    pub fn get(&self, region: &Region) -> Option<Weather> {
        let (r, at, w) = self.entry.as_ref()?;
        (r == region && at.elapsed() < Self::TTL).then(|| w.clone())
    }

    pub fn put(&mut self, region: Region, weather: Weather) {
        self.entry = Some((region, Instant::now(), weather));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_open_meteo() {
        let cities = parse_cities(&serde_json::json!({"results": [
            {"name": "Казань", "admin1": "Татарстан", "country": "Россия", "latitude": 55.79, "longitude": 49.12},
            {"name": "Без координат"}
        ]}));
        assert_eq!(cities.len(), 1);
        assert_eq!(cities[0].admin, "Татарстан");
        assert!(parse_cities(&serde_json::json!({})).is_empty());

        let w = parse_weather(&serde_json::json!({"current": {"temperature_2m": -3.4, "apparent_temperature": -8.0, "weather_code": 73, "is_day": 0, "wind_speed_10m": 4.2}})).unwrap();
        assert_eq!((w.description, w.icon, w.is_day), ("Снег", "snow", false));
        assert!(parse_weather(&serde_json::json!({"current": {}})).is_none());
    }

    #[test]
    fn cache_expires_by_region() {
        let kazan = Region { name: "Казань".into(), admin: String::new(), country: String::new(), latitude: 55.79, longitude: 49.12 };
        let mut c = Cache::default();
        let w = Weather { temperature: 1.0, feels_like: 0.0, description: "Ясно", icon: "clear", is_day: true, wind: 1.0 };
        c.put(kazan.clone(), w.clone());
        assert_eq!(c.get(&kazan), Some(w));
        assert_eq!(c.get(&Region { name: "Омск".into(), ..kazan }), None);
    }

    /// Живой запрос: `cargo test weather_live -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn weather_live() {
        let cities = search_city("Казань").unwrap();
        println!("{cities:?}");
        println!("{:?}", fetch(&cities[0]).unwrap());
    }
}
