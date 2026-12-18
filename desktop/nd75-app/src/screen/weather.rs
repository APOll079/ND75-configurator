//! Weather from Open-Meteo, fetched on a background thread.
use super::widgets::WeatherData;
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
        .query("daily", "temperature_2m_max,temperature_2m_min")
        .query(
            "temperature_unit",
            if unit == Unit::F {
                "fahrenheit"
            } else {
                "celsius"
            },
        )
        .query("forecast_days", "1")
        .query("timezone", "auto")
        .call()
        .map_err(|_| "Couldn't reach the weather service.".to_owned())?
        .into_json()
        .map_err(|_| "The weather service sent something unexpected.".to_owned())?;
    let cur = &v["current"];
    let temp = cur["temperature_2m"]
        .as_f64()
        .ok_or("The weather service sent something unexpected.")?;
    let daily = |k: &str| v["daily"][k].get(0).and_then(Value::as_f64).unwrap_or(temp);
    let data = WeatherData {
        temp: temp.round() as i32,
        feels_like: cur["apparent_temperature"].as_f64().unwrap_or(temp).round() as i32,
        high: daily("temperature_2m_max").round() as i32,
        low: daily("temperature_2m_min").round() as i32,
        code: cur["weather_code"].as_u64().unwrap_or(0) as u32,
        place: place.label.clone(),
    };
    Ok((data, place))
}
