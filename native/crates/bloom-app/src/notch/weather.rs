//! Weather for the notch status widget, ported from `src/hooks/useWeather.ts`.
//!
//! GPUI-free: [`fetch`] blocks (call it from a background task) and [`cached`] restores the last
//! reading from the persisted settings so the widget shows something before the first fetch.
//! Location order matches the hook: saved coordinates (`bloom-weather-lat`/`-lon`), then
//! ipapi.co, then ip-api.com, then Delhi. Temperatures come back from Open-Meteo already in the
//! configured unit, exactly like the hook requested them.
use std::time::{Duration, SystemTime};

use serde_json::Value;

use crate::i18n::t;
use crate::platform;
use crate::state::Settings;
use crate::ui::IconName;

/// The hook refreshed every 30 minutes (and on unit / coordinate changes).
pub const REFRESH: Duration = Duration::from_secs(30 * 60);
/// Per-request timeout. The hook used the browser default; keep the native one short.
pub const HTTP_TIMEOUT: Duration = Duration::from_secs(10);

pub const KEY_ENABLED: &str = "bloom-weather-enabled";
pub const KEY_UNIT: &str = "bloom-temp-unit";
pub const KEY_LAT: &str = "bloom-weather-lat";
pub const KEY_LON: &str = "bloom-weather-lon";
pub const KEY_CITY: &str = "bloom-weather-city";
pub const KEY_CACHED_TEMP: &str = "bloom-weather-cached-temp";
pub const KEY_CACHED_CONDITION: &str = "bloom-weather-cached-condition";

const DELHI_LAT: f64 = 28.6139;
const DELHI_LON: f64 = 77.209;
const UNKNOWN_KEY: &str = "weather.conditions.unknown";
const IPAPI_URL: &str = "https://ipapi.co/json/";
// ip-api.com's free tier is HTTP-only: the https:// endpoint answers 403 without a paid key.
const IP_API_URL: &str = "http://ip-api.com/json/?fields=status,lat,lon,city,country";

/// One weather reading. `temperature` is rounded and expressed in `unit`.
#[derive(Clone, Debug, PartialEq)]
pub struct WeatherData {
    pub temperature: f64,
    pub unit: TempUnit,
    /// WMO code; `None` for a reading restored from the settings cache.
    pub code: Option<i64>,
    /// i18n key under `weather.conditions.*`.
    pub condition_key: String,
    pub is_day: bool,
    /// City resolved for this reading (saved city or IP geolocation), if any.
    pub city: Option<String>,
    /// `None` for a reading restored from the settings cache.
    pub fetched_at: Option<SystemTime>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TempUnit {
    Celsius,
    Fahrenheit,
}

/// Every setting the fetch depends on; refetch when it changes.
#[derive(Clone, Debug, PartialEq)]
pub struct WeatherConfig {
    pub enabled: bool,
    pub unit: TempUnit,
    /// Saved `(lat, lon)` from Settings, when both are set and numeric.
    pub coords: Option<(f64, f64)>,
    /// Saved `bloom-weather-city`, used as the city for saved coordinates.
    pub saved_city: Option<String>,
}

impl WeatherConfig {
    pub fn from_settings(settings: &Settings) -> Self {
        let coord = |key| {
            settings
                .raw(key)
                .map(str::trim)
                .filter(|v| !v.is_empty())
                .and_then(|v| v.parse::<f64>().ok())
                .filter(|v| v.is_finite())
        };
        Self {
            enabled: settings.bool(KEY_ENABLED),
            unit: if settings.temp_fahrenheit() {
                TempUnit::Fahrenheit
            } else {
                TempUnit::Celsius
            },
            coords: coord(KEY_LAT).zip(coord(KEY_LON)),
            saved_city: non_empty(settings.raw(KEY_CITY)),
        }
    }
}

/// The last reading persisted by a previous fetch (`bloom-weather-cached-*`), if any.
/// Like the hook, the cached temperature is assumed to be in the current unit and the icon is
/// chosen as for daytime.
pub fn cached(settings: &Settings) -> Option<WeatherData> {
    let temperature = settings
        .raw(KEY_CACHED_TEMP)?
        .trim()
        .parse::<f64>()
        .ok()
        .filter(|v| v.is_finite())?;
    let condition_key = settings
        .raw(KEY_CACHED_CONDITION)
        .map(condition_key_from_cache)
        .unwrap_or_default();
    Some(WeatherData {
        temperature,
        unit: WeatherConfig::from_settings(settings).unit,
        code: None,
        condition_key,
        is_day: true,
        city: non_empty(settings.raw(KEY_CITY)),
        fetched_at: None,
    })
}

/// Resolves the location and fetches the current weather (blocking), then persists the
/// cached temperature/condition and the resolved city like the hook did.
pub fn fetch(cfg: &WeatherConfig) -> Result<WeatherData, String> {
    if !cfg.enabled {
        return Err("weather is disabled".into());
    }
    let agent = agent();
    let location = resolve_location(&agent, cfg);
    let mut data = fetch_for_coords(&agent, location.lat, location.lon, cfg.unit)?;
    data.city = location.city.clone();
    persist(&data);
    Ok(data)
}

/// Fetch for explicit coordinates (the Settings "weather-refresh" path): no geolocation and
/// no city update, but the reading is still cached.
pub fn fetch_at(lat: f64, lon: f64, unit: TempUnit) -> Result<WeatherData, String> {
    let data = fetch_for_coords(&agent(), lat, lon, unit)?;
    persist(&data);
    Ok(data)
}

/// Status widget text, e.g. `21°C` (`{temperature}°{ui.app.c|ui.app.f}` in App.tsx).
/// Converts when `fahrenheit` disagrees with the reading's unit.
pub fn format_temp(data: &WeatherData, fahrenheit: bool) -> String {
    let (value, unit_key) = match (data.unit, fahrenheit) {
        (TempUnit::Celsius, true) => (data.temperature * 9.0 / 5.0 + 32.0, "ui.app.f"),
        (TempUnit::Fahrenheit, false) => ((data.temperature - 32.0) * 5.0 / 9.0, "ui.app.c"),
        (_, true) => (data.temperature, "ui.app.f"),
        (_, false) => (data.temperature, "ui.app.c"),
    };
    format!("{}°{}", value.round() as i64, t(unit_key))
}

/// Localized condition label ("Partly Cloudy"), empty when unknown/absent.
pub fn condition_label(data: &WeatherData) -> String {
    if data.condition_key.is_empty() {
        String::new()
    } else {
        t(&data.condition_key)
    }
}

/// Tooltip for the widget: `{condition} — {city}` or just the condition (App.tsx).
/// `city` is the current `bloom-weather-city` setting.
pub fn tooltip(data: &WeatherData, city: &str) -> String {
    let label = condition_label(data);
    if city.is_empty() {
        label
    } else {
        format!("{label} — {city}")
    }
}

/// Lucide icon App.tsx shows for the reading.
pub fn icon(data: &WeatherData) -> IconName {
    icon_for(&data.condition_key, data.is_day)
}

// ---- internals ---------------------------------------------------------------------------

struct Location {
    lat: f64,
    lon: f64,
    city: Option<String>,
}

fn agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_global(Some(HTTP_TIMEOUT))
        .build()
        .into()
}

fn get_json(agent: &ureq::Agent, url: &str) -> Result<Value, String> {
    let mut response = agent.get(url).call().map_err(|e| e.to_string())?;
    let text = response
        .body_mut()
        .read_to_string()
        .map_err(|e| e.to_string())?;
    serde_json::from_str(&text).map_err(|e| e.to_string())
}

fn resolve_location(agent: &ureq::Agent, cfg: &WeatherConfig) -> Location {
    // 1. Saved coordinates.
    if let Some((lat, lon)) = cfg.coords {
        return Location {
            lat,
            lon,
            city: cfg.saved_city.clone(),
        };
    }
    // 2. ipapi.co, 3. ip-api.com.
    if let Some(location) = get_json(agent, IPAPI_URL)
        .ok()
        .and_then(|v| parse_ipapi(&v))
    {
        return location;
    }
    if let Some(location) = get_json(agent, IP_API_URL)
        .ok()
        .and_then(|v| parse_ip_api(&v))
    {
        return location;
    }
    // 4. Delhi.
    Location {
        lat: DELHI_LAT,
        lon: DELHI_LON,
        city: Some("Delhi".into()),
    }
}

/// JS truthiness for a coordinate: a non-zero number.
fn truthy_number(value: Option<&Value>) -> Option<f64> {
    value
        .and_then(Value::as_f64)
        .filter(|v| *v != 0.0 && v.is_finite())
}

fn json_city(value: &Value) -> Option<String> {
    non_empty(value.get("city").and_then(Value::as_str))
}

fn parse_ipapi(value: &Value) -> Option<Location> {
    let lat = truthy_number(value.get("latitude")).or_else(|| truthy_number(value.get("lat")))?;
    let lon = truthy_number(value.get("longitude")).or_else(|| truthy_number(value.get("lon")))?;
    Some(Location {
        lat,
        lon,
        city: json_city(value),
    })
}

fn parse_ip_api(value: &Value) -> Option<Location> {
    Some(Location {
        lat: truthy_number(value.get("lat"))?,
        lon: truthy_number(value.get("lon"))?,
        city: json_city(value),
    })
}

fn forecast_url(lat: f64, lon: f64, unit: TempUnit) -> String {
    let unit_param = match unit {
        TempUnit::Fahrenheit => "&temperature_unit=fahrenheit",
        TempUnit::Celsius => "",
    };
    format!(
        "https://api.open-meteo.com/v1/forecast?latitude={lat}&longitude={lon}\
         &current=temperature_2m,weather_code,is_day&timezone=auto{unit_param}"
    )
}

fn fetch_for_coords(
    agent: &ureq::Agent,
    lat: f64,
    lon: f64,
    unit: TempUnit,
) -> Result<WeatherData, String> {
    let json = get_json(agent, &forecast_url(lat, lon, unit))
        .map_err(|e| format!("Weather API request failed: {e}"))?;
    parse_forecast(&json, unit)
}

/// Parses an Open-Meteo `current` block. Unlike the hook (whose truthiness check rejected
/// exactly 0°), any numeric temperature is accepted.
fn parse_forecast(json: &Value, unit: TempUnit) -> Result<WeatherData, String> {
    let current = json
        .get("current")
        .ok_or("Invalid weather API response shape")?;
    let temperature = current
        .get("temperature_2m")
        .and_then(Value::as_f64)
        .filter(|v| v.is_finite())
        .ok_or("Invalid weather API response shape")?;
    let code = current.get("weather_code").and_then(Value::as_i64);
    Ok(WeatherData {
        temperature: temperature.round(),
        unit,
        code,
        condition_key: code
            .and_then(condition_key)
            .unwrap_or(UNKNOWN_KEY)
            .to_string(),
        is_day: current.get("is_day").and_then(Value::as_i64) == Some(1),
        city: None,
        fetched_at: Some(SystemTime::now()),
    })
}

/// WMO weather interpretation code → `weather.conditions.*` key.
fn condition_key(code: i64) -> Option<&'static str> {
    Some(match code {
        0 => "weather.conditions.clear",
        1 => "weather.conditions.mostlyClear",
        2 => "weather.conditions.partlyCloudy",
        3 => "weather.conditions.overcast",
        45 | 48 => "weather.conditions.fog",
        51 | 53 | 55 => "weather.conditions.drizzle",
        56 | 57 => "weather.conditions.freezingDrizzle",
        61 | 63 | 65 => "weather.conditions.rain",
        66 | 67 => "weather.conditions.freezingRain",
        71 | 73 | 75 | 77 => "weather.conditions.snow",
        80..=82 => "weather.conditions.showers",
        85 | 86 => "weather.conditions.snowShowers",
        95 | 96 | 99 => "weather.conditions.thunderstorm",
        _ => return None,
    })
}

/// Cached conditions from before i18n held English labels; map them back to keys.
fn condition_key_from_cache(value: &str) -> String {
    if value.is_empty() || value.starts_with("weather.conditions.") {
        return value.to_string();
    }
    let key = match value {
        "Clear" => "weather.conditions.clear",
        "Mostly Clear" => "weather.conditions.mostlyClear",
        "Partly Cloudy" => "weather.conditions.partlyCloudy",
        "Overcast" => "weather.conditions.overcast",
        "Foggy" => "weather.conditions.fog",
        "Drizzle" => "weather.conditions.drizzle",
        "Freezing Drizzle" => "weather.conditions.freezingDrizzle",
        "Rainy" => "weather.conditions.rain",
        "Freezing Rain" => "weather.conditions.freezingRain",
        "Snowy" => "weather.conditions.snow",
        "Rain Showers" => "weather.conditions.showers",
        "Snow Showers" => "weather.conditions.snowShowers",
        "Stormy" => "weather.conditions.thunderstorm",
        "Unknown" => UNKNOWN_KEY,
        other => other,
    };
    key.to_string()
}

fn icon_for(condition_key: &str, is_day: bool) -> IconName {
    match condition_key {
        "weather.conditions.clear" | "weather.conditions.mostlyClear" => {
            if is_day {
                IconName::Sun
            } else {
                IconName::Moon
            }
        }
        "weather.conditions.partlyCloudy" | "weather.conditions.overcast" => IconName::Cloud,
        "weather.conditions.fog" => IconName::CloudFog,
        "weather.conditions.drizzle" | "weather.conditions.freezingDrizzle" => {
            IconName::CloudDrizzle
        }
        "weather.conditions.rain"
        | "weather.conditions.showers"
        | "weather.conditions.freezingRain" => IconName::CloudRain,
        "weather.conditions.snow" | "weather.conditions.snowShowers" => IconName::CloudSnow,
        "weather.conditions.thunderstorm" => IconName::CloudLightning,
        _ => IconName::Thermometer,
    }
}

/// Persists the reading like `persistWeather` + the city update in the hook. Only writes keys
/// whose value changed, so a refresh doesn't emit no-op `SettingChanged` events.
fn persist(data: &WeatherData) {
    if !super::may_write_settings() {
        return;
    }
    let temp = format!("{}", data.temperature);
    let mut writes: Vec<(&str, &str)> = vec![(KEY_CACHED_TEMP, temp.as_str())];
    if !data.condition_key.is_empty() {
        writes.push((KEY_CACHED_CONDITION, data.condition_key.as_str()));
    }
    if let Some(city) = data.city.as_deref() {
        writes.push((KEY_CITY, city));
    }
    for (key, value) in writes {
        if platform::settings::get(key).as_deref() != Some(value) {
            let _ = Settings::set(key, Some(value));
        }
    }
}

fn non_empty(value: Option<&str>) -> Option<String> {
    value.filter(|v| !v.is_empty()).map(str::to_string)
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use serde_json::json;

    use super::*;

    fn settings(pairs: &[(&str, &str)]) -> Settings {
        Settings::from_map(
            pairs
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect::<BTreeMap<_, _>>(),
        )
    }

    fn reading(temperature: f64, unit: TempUnit, key: &str, is_day: bool) -> WeatherData {
        WeatherData {
            temperature,
            unit,
            code: None,
            condition_key: key.into(),
            is_day,
            city: None,
            fetched_at: None,
        }
    }

    #[test]
    fn forecast_url_matches_hook() {
        assert_eq!(
            forecast_url(28.6139, 77.209, TempUnit::Celsius),
            "https://api.open-meteo.com/v1/forecast?latitude=28.6139&longitude=77.209\
             &current=temperature_2m,weather_code,is_day&timezone=auto"
        );
        assert!(forecast_url(1.5, -2.0, TempUnit::Fahrenheit)
            .ends_with("latitude=1.5&longitude=-2&current=temperature_2m,weather_code,is_day&timezone=auto&temperature_unit=fahrenheit"));
    }

    #[test]
    fn parses_forecast() {
        let body = json!({"current": {"temperature_2m": 21.6, "weather_code": 2, "is_day": 1}});
        let data = parse_forecast(&body, TempUnit::Celsius).unwrap();
        assert_eq!(data.temperature, 22.0);
        assert_eq!(data.code, Some(2));
        assert_eq!(data.condition_key, "weather.conditions.partlyCloudy");
        assert!(data.is_day);
        assert!(data.fetched_at.is_some());

        let night = json!({"current": {"temperature_2m": 0, "weather_code": 1234, "is_day": 0}});
        let data = parse_forecast(&night, TempUnit::Fahrenheit).unwrap();
        assert_eq!(data.temperature, 0.0);
        assert_eq!(data.condition_key, UNKNOWN_KEY);
        assert!(!data.is_day);
        assert_eq!(data.unit, TempUnit::Fahrenheit);

        assert!(parse_forecast(&json!({}), TempUnit::Celsius).is_err());
        assert!(parse_forecast(&json!({"current": {}}), TempUnit::Celsius).is_err());
    }

    #[test]
    fn parses_geolocation() {
        let a =
            parse_ipapi(&json!({"latitude": 40.4, "longitude": -3.7, "city": "Madrid"})).unwrap();
        assert_eq!(
            (a.lat, a.lon, a.city.as_deref()),
            (40.4, -3.7, Some("Madrid"))
        );
        let b = parse_ipapi(&json!({"lat": 1.0, "lon": 2.0, "city": ""})).unwrap();
        assert_eq!((b.lat, b.lon, b.city), (1.0, 2.0, None));
        assert!(parse_ipapi(&json!({"error": true, "reason": "RateLimited"})).is_none());

        let c = parse_ip_api(&json!({"status": "success", "lat": 48.8, "lon": 2.3})).unwrap();
        assert_eq!((c.lat, c.lon, c.city), (48.8, 2.3, None));
        assert!(parse_ip_api(&json!({"status": "fail"})).is_none());
    }

    #[test]
    fn config_from_settings() {
        let cfg = WeatherConfig::from_settings(&settings(&[]));
        assert_eq!(
            cfg,
            WeatherConfig {
                enabled: true,
                unit: TempUnit::Celsius,
                coords: None,
                saved_city: None,
            }
        );
        let cfg = WeatherConfig::from_settings(&settings(&[
            (KEY_ENABLED, "false"),
            (KEY_UNIT, "fahrenheit"),
            (KEY_LAT, "40.4"),
            (KEY_LON, " -3.7 "),
            (KEY_CITY, "Madrid"),
        ]));
        assert!(!cfg.enabled);
        assert_eq!(cfg.unit, TempUnit::Fahrenheit);
        assert_eq!(cfg.coords, Some((40.4, -3.7)));
        assert_eq!(cfg.saved_city.as_deref(), Some("Madrid"));
        // Both coordinates are required.
        let cfg = WeatherConfig::from_settings(&settings(&[(KEY_LAT, "40.4"), (KEY_LON, "")]));
        assert_eq!(cfg.coords, None);
    }

    #[test]
    fn restores_cache_with_legacy_labels() {
        assert_eq!(cached(&settings(&[])), None);
        let data = cached(&settings(&[
            (KEY_CACHED_TEMP, "18"),
            (KEY_CACHED_CONDITION, "Rainy"),
            (KEY_CITY, "Bilbao"),
        ]))
        .unwrap();
        assert_eq!(data.temperature, 18.0);
        assert_eq!(data.condition_key, "weather.conditions.rain");
        assert_eq!(data.city.as_deref(), Some("Bilbao"));
        assert_eq!(icon(&data), IconName::CloudRain);
        assert_eq!(
            condition_key_from_cache("weather.conditions.fog"),
            "weather.conditions.fog"
        );
        assert_eq!(condition_key_from_cache("Whatever"), "Whatever");
    }

    #[test]
    fn formats_and_converts_temperature() {
        let c = reading(21.0, TempUnit::Celsius, "", true);
        assert_eq!(format_temp(&c, false), format!("21°{}", t("ui.app.c")));
        assert_eq!(format_temp(&c, true), format!("70°{}", t("ui.app.f")));
        let f = reading(72.0, TempUnit::Fahrenheit, "", true);
        assert_eq!(format_temp(&f, true), format!("72°{}", t("ui.app.f")));
        assert_eq!(format_temp(&f, false), format!("22°{}", t("ui.app.c")));
        assert_eq!(
            format_temp(&reading(-0.4, TempUnit::Celsius, "", true), false),
            format!("0°{}", t("ui.app.c"))
        );
    }

    #[test]
    fn maps_icons() {
        let cases = [
            (0, true, IconName::Sun),
            (1, false, IconName::Moon),
            (2, true, IconName::Cloud),
            (3, false, IconName::Cloud),
            (45, true, IconName::CloudFog),
            (57, true, IconName::CloudDrizzle),
            (63, true, IconName::CloudRain),
            (67, true, IconName::CloudRain),
            (81, true, IconName::CloudRain),
            (77, true, IconName::CloudSnow),
            (86, true, IconName::CloudSnow),
            (99, true, IconName::CloudLightning),
            (5, true, IconName::Thermometer),
        ];
        for (code, is_day, expected) in cases {
            let key = condition_key(code).unwrap_or(UNKNOWN_KEY);
            assert_eq!(
                icon(&reading(20.0, TempUnit::Celsius, key, is_day)),
                expected,
                "{code}"
            );
        }
    }
}
