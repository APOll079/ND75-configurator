//! Weather from Open-Meteo, fetched on a background thread.
use super::widgets::{DayForecast, WeatherData};
use serde_json::Value;
use std::time::Duration;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Unit {
    C,
    F,
}

#[derive(Clone, Debug)]
pub struct Place {
    pub query: String,
    pub lat: f64,
    pub lng: f64,
    pub label: String,
}

fn agent() -> ureq::Agent {
    ureq::AgentBuilder::new()
        .timeout(Duration::from_secs(10))
        .try_proxy_from_env(true)
        .build()
}

fn find_place(agent: &ureq::Agent, query: &str) -> Result<Place, String> {
    let v: Value = agent
        .get("https://geocoding-api.open-meteo.com/v1/search")
        .query("name", query)
        .query("count", "1")
        .query("language", "en")
        .query("format", "json")
        .call()
        .map_err(|_| "Couldn't reach the weather service.".to_owned())?
        .into_json()
        .map_err(|_| "The weather service sent something unexpected.".to_owned())?;
    let first = v["results"]
        .get(0)
        .ok_or_else(|| format!("Couldn't find a place called \u{201c}{query}\u{201d}."))?;
    let name = first["name"].as_str().unwrap_or(query);
    let label = match first["admin1"].as_str() {
        Some(a) if !a.is_empty() => format!("{name}, {a}"),
        _ => name.to_owned(),
    };
    Ok(Place {
        query: query.to_owned(),
        lat: first["latitude"].as_f64().ok_or("Bad location")?,
        lng: first["longitude"].as_f64().ok_or("Bad location")?,
        label,
    })
}

/// Look up the place (unless `known` already matches) and fetch conditions.
pub fn fetch(
    query: &str,
    unit: Unit,
    known: Option<Place>,
) -> Result<(WeatherData, Place), String> {
    let agent = agent();
    let place = match known {
        Some(p) if p.query == query => p,
        _ => find_place(&agent, query)?,
    };
    let v: Value = agent
        .get("https://api.open-meteo.com/v1/forecast")
        .query("latitude", &place.lat.to_string())
        .query("longitude", &place.lng.to_string())
        .query(
            "current",
            "temperature_2m,apparent_temperature,weather_code,is_day,wind_speed_10m",
        )
        .query(
            "daily",
            "weather_code,temperature_2m_max,temperature_2m_min,precipitation_probability_max",
        )
        .query(
            "temperature_unit",
            if unit == Unit::F {
                "fahrenheit"
            } else {
                "celsius"
            },
        )
        .query(
            "wind_speed_unit",
            if unit == Unit::F { "mph" } else { "kmh" },
        )
        .query("forecast_days", "5")
        .query("timezone", "auto")
        .call()
        .map_err(|_| "Couldn't reach the weather service.".to_owned())?
        .into_json()
        .map_err(|_| "The weather service sent something unexpected.".to_owned())?;
    let data = parse(&v, &place.label, unit)?;
    Ok((data, place))
}

/// Turn an Open-Meteo forecast reply into what the screens show.
fn parse(v: &Value, place: &str, unit: Unit) -> Result<WeatherData, String> {
    let cur = &v["current"];
    let temp = cur["temperature_2m"]
        .as_f64()
        .ok_or("The weather service sent something unexpected.")?;
    let daily = |k: &str, i: usize| v["daily"][k].get(i).and_then(Value::as_f64);
    let days = (1..5)
        .filter_map(|i| {
            let date = v["daily"]["time"].get(i)?.as_str()?;
            let date = chrono::NaiveDate::parse_from_str(date, "%Y-%m-%d").ok()?;
            Some(DayForecast {
                label: date.format("%a").to_string().to_uppercase(),
                code: daily("weather_code", i)? as u32,
                high: daily("temperature_2m_max", i)?.round() as i32,
                low: daily("temperature_2m_min", i)?.round() as i32,
                rain: daily("precipitation_probability_max", i).map(|p| p.round() as u32),
            })
        })
        .collect();
    Ok(WeatherData {
        temp: temp.round() as i32,
        feels_like: cur["apparent_temperature"].as_f64().unwrap_or(temp).round() as i32,
        high: daily("temperature_2m_max", 0).unwrap_or(temp).round() as i32,
        low: daily("temperature_2m_min", 0).unwrap_or(temp).round() as i32,
        code: cur["weather_code"].as_u64().unwrap_or(0) as u32,
        place: place.to_owned(),
        wind: cur["wind_speed_10m"].as_f64().map(|w| w.round() as u32),
        wind_unit: if unit == Unit::F { "MPH" } else { "KM/H" },
        rain: daily("precipitation_probability_max", 0).map(|p| p.round() as u32),
        days,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_wind_rain_and_days() {
        let v = serde_json::json!({
            "current": {"temperature_2m": 3.4, "apparent_temperature": 0.9,
                "weather_code": 61, "wind_speed_10m": 17.6},
            "daily": {
                "time": ["2026-12-18", "2026-12-19", "2026-12-20", "2026-12-21", "2026-12-22"],
                "weather_code": [61, 3, 0, 71, 95],
                "temperature_2m_max": [5.0, 4.0, 2.2, 1.0, 6.0],
                "temperature_2m_min": [1.0, 0.0, -3.0, -2.0, 2.0],
                "precipitation_probability_max": [80, 20, 0, 55, 90],
            }
        });
        let d = parse(&v, "Berlin", Unit::C).unwrap();
        assert_eq!((d.temp, d.high, d.low), (3, 5, 1));
        assert_eq!(d.wind, Some(18));
        assert_eq!(d.wind_unit, "KM/H");
        assert_eq!(d.rain, Some(80));
        assert_eq!(d.days.len(), 4);
        assert_eq!(d.days[0].label, "SAT");
        assert_eq!((d.days[1].high, d.days[1].low), (2, -3));
        assert_eq!(d.days[3].rain, Some(90));
    }

    #[test]
    fn missing_extras_are_fine() {
        let v = serde_json::json!({"current": {"temperature_2m": 10.0}, "daily": {}});
        let d = parse(&v, "X", Unit::F).unwrap();
        assert_eq!((d.wind, d.rain, d.days.len()), (None, None, 0));
        assert_eq!(d.wind_unit, "MPH");
        assert!(parse(&serde_json::json!({}), "X", Unit::C).is_err());
    }
}
