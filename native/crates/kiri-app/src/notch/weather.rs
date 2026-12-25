//! The weather widget's reading: where the place comes from, the request, when to ask again and
//! how a reading reads. Nothing here touches the UI; [`fetch`] blocks and belongs on a worker.
//!
//! Data by Open-Meteo.com (CC BY 4.0).
use std::time::{Duration, Instant};

use serde_json::Value;

use crate::state::Settings;
use crate::t;
use crate::ui::IconName;

const LAT_KEY: &str = "kiri-weather-lat";
const LON_KEY: &str = "kiri-weather-lon";
const CITY_KEY: &str = "kiri-weather-city";
const CACHED_TEMP_KEY: &str = "kiri-weather-cached-temp";
const CACHED_CONDITION_KEY: &str = "kiri-weather-cached-condition";

/// A reading is asked for again after this long.
const REFRESH: Duration = Duration::from_secs(30 * 60);
/// The first wait after a failure; it doubles up to [`REFRESH`]. Kiri starts with the session,
/// often before the network does.
const FIRST_RETRY: Duration = Duration::from_secs(60);
/// Picking a city writes its latitude, longitude and name one by one: wait for all three.
const SETTLE: Duration = Duration::from_millis(300);
const REQUEST_TIMEOUT: Duration = Duration::from_secs(10);

// ---- what to ask for ------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq)]
struct Place {
    latitude: f64,
    longitude: f64,
    city: Option<String>,
}

fn city_name(name: &str) -> Option<String> {
    let name = name.trim();
    (!name.is_empty()).then(|| name.to_owned())
}

/// The settings a reading depends on. Two equal ones want the same reading.
#[derive(Clone, Debug, PartialEq)]
pub struct WeatherConfig {
    pub enabled: bool,
    fahrenheit: bool,
    /// The city picked in Settings. Without one the place is detected, and the name in the
    /// settings is then a result, not a wish, so it isn't part of this.
    place: Option<Place>,
}

impl WeatherConfig {
    pub fn from_settings(settings: &Settings) -> Self {
        let coordinate = |key| settings.raw(key)?.trim().parse::<f64>().ok();
        let place = coordinate(LAT_KEY)
            .zip(coordinate(LON_KEY))
            .filter(|(lat, lon)| lat.is_finite() && lon.is_finite())
            .map(|(latitude, longitude)| Place {
                latitude,
                longitude,
                city: settings.raw(CITY_KEY).and_then(city_name),
            });
        Self {
            enabled: settings.weather_enabled(),
            fahrenheit: settings.temp_fahrenheit(),
            place,
        }
    }
}

/// When to ask, and whose answer counts.
#[derive(Clone, Debug, Default)]
pub struct Refresh {
    config: Option<WeatherConfig>,
    due: Option<Instant>,
    failures: u32,
}

impl Refresh {
    /// Takes in the settings, at startup or after any of them changed.
    pub fn configure(&mut self, config: WeatherConfig, now: Instant) {
        if self.config.as_ref() == Some(&config) {
            return;
        }
        let wait = if self.config.is_none() {
            Duration::ZERO
        } else {
            SETTLE
        };
        self.due = config.enabled.then(|| now + wait);
        self.failures = 0;
        self.config = Some(config);
    }

    /// The request to make now, if one is due.
    pub fn take_due(&mut self, now: Instant) -> Option<WeatherConfig> {
        if self.due.is_none_or(|due| now < due) {
            return None;
        }
        // `finished` sets the real time; this one stands if the worker never answers.
        self.due = Some(now + REFRESH);
        self.config.clone()
    }

    /// A request for `asked` ended. False when the settings moved on meanwhile: that answer is
    /// for something nobody wants any more, and a new request is already due.
    pub fn finished(&mut self, asked: &WeatherConfig, ok: bool, now: Instant) -> bool {
        if self.config.as_ref() != Some(asked) {
            return false;
        }
        let wait = if ok {
            self.failures = 0;
            REFRESH
        } else {
            let wait = FIRST_RETRY * 2u32.pow(self.failures.min(5));
            self.failures += 1;
            wait.min(REFRESH)
        };
        self.due = Some(now + wait);
        true
    }

    pub fn deadline(&self) -> Option<Instant> {
        self.due
    }
}

// ---- readings -------------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Condition {
    Clear,
    MostlyClear,
    PartlyCloudy,
    Overcast,
    Fog,
    Drizzle,
    FreezingDrizzle,
    Rain,
    FreezingRain,
    Showers,
    Snow,
    SnowShowers,
    Thunderstorm,
    Unknown,
}

impl Condition {
    const ALL: [Self; 14] = [
        Self::Clear,
        Self::MostlyClear,
        Self::PartlyCloudy,
        Self::Overcast,
        Self::Fog,
        Self::Drizzle,
        Self::FreezingDrizzle,
        Self::Rain,
        Self::FreezingRain,
        Self::Showers,
        Self::Snow,
        Self::SnowShowers,
        Self::Thunderstorm,
        Self::Unknown,
    ];

    /// From a WMO weather interpretation code.
    fn from_code(code: Option<i64>) -> Self {
        match code {
            Some(0) => Self::Clear,
            Some(1) => Self::MostlyClear,
            Some(2) => Self::PartlyCloudy,
            Some(3) => Self::Overcast,
            Some(45 | 48) => Self::Fog,
            Some(51 | 53 | 55) => Self::Drizzle,
            Some(56 | 57) => Self::FreezingDrizzle,
            Some(61 | 63 | 65) => Self::Rain,
            Some(66 | 67) => Self::FreezingRain,
            Some(80..=82) => Self::Showers,
            Some(71 | 73 | 75 | 77) => Self::Snow,
            Some(85 | 86) => Self::SnowShowers,
            Some(95 | 96 | 99) => Self::Thunderstorm,
            _ => Self::Unknown,
        }
    }

    /// The message with its name; the cache stores it too.
    fn key(self) -> &'static str {
        match self {
            Self::Clear => "weather.conditions.clear",
            Self::MostlyClear => "weather.conditions.mostlyClear",
            Self::PartlyCloudy => "weather.conditions.partlyCloudy",
            Self::Overcast => "weather.conditions.overcast",
            Self::Fog => "weather.conditions.fog",
            Self::Drizzle => "weather.conditions.drizzle",
            Self::FreezingDrizzle => "weather.conditions.freezingDrizzle",
            Self::Rain => "weather.conditions.rain",
            Self::FreezingRain => "weather.conditions.freezingRain",
            Self::Showers => "weather.conditions.showers",
            Self::Snow => "weather.conditions.snow",
            Self::SnowShowers => "weather.conditions.snowShowers",
            Self::Thunderstorm => "weather.conditions.thunderstorm",
            Self::Unknown => "weather.conditions.unknown",
        }
    }

    fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|c| c.key() == key)
    }

    fn icon(self, day: bool) -> IconName {
        match self {
            Self::Clear | Self::MostlyClear if day => IconName::Sun,
            Self::Clear | Self::MostlyClear => IconName::Moon,
            Self::PartlyCloudy | Self::Overcast => IconName::Cloud,
            Self::Fog => IconName::CloudFog,
            Self::Drizzle | Self::FreezingDrizzle => IconName::CloudDrizzle,
            Self::Rain | Self::FreezingRain | Self::Showers => IconName::CloudRain,
            Self::Snow | Self::SnowShowers => IconName::CloudSnow,
            Self::Thunderstorm => IconName::CloudLightning,
            Self::Unknown => IconName::Thermometer,
        }
    }
}

/// One reading, as the widget shows it.
#[derive(Clone, Debug, PartialEq)]
pub struct WeatherData {
    /// Whole degrees, in the unit it was asked for.
    degrees: i32,
    fahrenheit: bool,
    /// `None`: a cached reading whose condition isn't known.
    condition: Option<Condition>,
    day: bool,
    city: Option<String>,
    /// The city comes from the network's location, not from the settings.
    detected: bool,
}

/// The last reading stored, for the moments before the first request ends.
pub fn cached(settings: &Settings) -> Option<WeatherData> {
    let degrees = settings.raw(CACHED_TEMP_KEY)?.trim().parse::<f64>().ok()?;
    degrees.is_finite().then(|| WeatherData {
        degrees: degrees.round() as i32,
        fahrenheit: settings.temp_fahrenheit(),
        condition: settings
            .raw(CACHED_CONDITION_KEY)
            .and_then(Condition::from_key),
        day: true,
        city: settings.raw(CITY_KEY).and_then(city_name),
        detected: false,
    })
}

/// The settings that remember `reading`, as far as they differ: every write is an event for all
/// windows. A picked city is the user's and never written.
fn cache_writes(reading: &WeatherData, settings: &Settings) -> Vec<(&'static str, String)> {
    let condition = reading.condition.unwrap_or(Condition::Unknown);
    let mut writes = vec![
        (CACHED_TEMP_KEY, reading.degrees.to_string()),
        (CACHED_CONDITION_KEY, condition.key().to_owned()),
    ];
    if let Some(city) = reading.city.clone().filter(|_| reading.detected) {
        writes.push((CITY_KEY, city));
    }
    writes.retain(|(key, value)| settings.raw(key) != Some(value));
    writes
}

/// Remembers an accepted reading for the next launch.
pub fn store(reading: &WeatherData, settings: &Settings) {
    if !super::may_write_settings() {
        return;
    }
    for (key, value) in cache_writes(reading, settings) {
        if let Err(e) = Settings::set(key, Some(&value)) {
            eprintln!("kiri: weather: saving {key} failed: {e}");
        }
    }
}

// ---- how it reads ---------------------------------------------------------------------------

pub fn icon(reading: &WeatherData) -> IconName {
    reading
        .condition
        .unwrap_or(Condition::Unknown)
        .icon(reading.day)
}

/// `21°C`, converted when the unit was changed after the reading.
pub fn format_temp(reading: &WeatherData, fahrenheit: bool) -> String {
    let degrees = f64::from(reading.degrees);
    let shown = match (reading.fahrenheit, fahrenheit) {
        (false, true) => degrees * 9. / 5. + 32.,
        (true, false) => (degrees - 32.) * 5. / 9.,
        _ => degrees,
    }
    .round() as i32;
    let unit = if fahrenheit {
        t!("ui.app.f")
    } else {
        t!("ui.app.c")
    };
    format!("{shown}°{unit}")
}

/// The condition and the city, or the one that is known.
pub fn tooltip(reading: &WeatherData) -> Option<String> {
    let condition = reading.condition.map(|c| crate::i18n::t(c.key()));
    match (condition, reading.city.clone()) {
        (Some(condition), Some(city)) => Some(t!(
            "notch.status.weatherTooltip",
            condition = condition,
            city = city
        )),
        (condition, city) => condition.or(city),
    }
}

// ---- network --------------------------------------------------------------------------------

/// Asks for the weather of `config`'s place, or of wherever the network is. Blocks. When the
/// place can't be found that is an error: no reading is better than another city's.
pub fn fetch(config: &WeatherConfig) -> Result<WeatherData, String> {
    if !config.enabled {
        return Err("switched off".into());
    }
    let agent = ureq::Agent::config_builder()
        .timeout_global(Some(REQUEST_TIMEOUT))
        .build()
        .new_agent();
    let get = |url: &str| -> Result<Value, String> {
        let body = agent
            .get(url)
            .call()
            .and_then(|mut answer| answer.body_mut().read_to_string())
            .map_err(|e| e.to_string())?;
        serde_json::from_str(&body).map_err(|e| e.to_string())
    };
    let place = match &config.place {
        Some(place) => place.clone(),
        None => locate(get)?,
    };
    let forecast = get(&forecast_url(&place, config.fahrenheit))?;
    let mut reading = parse_forecast(&forecast, config.fahrenheit)?;
    reading.city = place.city;
    reading.detected = config.place.is_none();
    Ok(reading)
}

/// The place of this network, from the first locator that knows it.
fn locate(get: impl Fn(&str) -> Result<Value, String>) -> Result<Place, String> {
    /// A locator: its address and the names of its latitude and longitude. An error answer
    /// lacks both, so it needs no check of its own.
    const LOCATORS: [(&str, &str, &str); 2] = [
        ("https://ipapi.co/json/", "latitude", "longitude"),
        // Its free tier refuses HTTPS.
        (
            "http://ip-api.com/json/?fields=status,lat,lon,city",
            "lat",
            "lon",
        ),
    ];
    let mut problems = Vec::new();
    for (url, latitude, longitude) in LOCATORS {
        match get(url) {
            Ok(answer) => match parse_place(&answer, latitude, longitude) {
                Some(place) => return Ok(place),
                None => problems.push(format!("{url} gave no place")),
            },
            Err(e) => problems.push(format!("{url}: {e}")),
        }
    }
    Err(format!("no location ({})", problems.join("; ")))
}

fn parse_place(answer: &Value, latitude: &str, longitude: &str) -> Option<Place> {
    Some(Place {
        latitude: answer.get(latitude)?.as_f64()?,
        longitude: answer.get(longitude)?.as_f64()?,
        city: answer
            .get("city")
            .and_then(Value::as_str)
            .and_then(city_name),
    })
}

fn forecast_url(place: &Place, fahrenheit: bool) -> String {
    let unit = if fahrenheit {
        "&temperature_unit=fahrenheit"
    } else {
        ""
    };
    format!(
        "https://api.open-meteo.com/v1/forecast?latitude={}&longitude={}\
         &current=temperature_2m,weather_code,is_day&timezone=auto{unit}",
        place.latitude, place.longitude
    )
}

fn parse_forecast(answer: &Value, fahrenheit: bool) -> Result<WeatherData, String> {
    let current = answer.get("current").ok_or("the forecast has no reading")?;
    let degrees = current
        .get("temperature_2m")
        .and_then(Value::as_f64)
        .ok_or("the forecast has no temperature")?;
    let code = current.get("weather_code").and_then(Value::as_i64);
    Ok(WeatherData {
        degrees: degrees.round() as i32,
        fahrenheit,
        condition: Some(Condition::from_code(code)),
        // Without the flag, day is the better guess.
        day: current.get("is_day").and_then(Value::as_i64) != Some(0),
        city: None,
        detected: false,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn settings(pairs: &[(&str, &str)]) -> Settings {
        Settings::from_map(
            pairs
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect(),
        )
    }

    fn config(pairs: &[(&str, &str)]) -> WeatherConfig {
        WeatherConfig::from_settings(&settings(pairs))
    }

    fn reading(degrees: i32, fahrenheit: bool) -> WeatherData {
        WeatherData {
            degrees,
            fahrenheit,
            condition: Some(Condition::Rain),
            day: true,
            city: Some("Vigo".into()),
            detected: true,
        }
    }

    #[test]
    fn the_place_needs_both_coordinates() {
        assert!(config(&[]).enabled && config(&[]).place.is_none());
        assert!(!config(&[("kiri-weather-enabled", "false")]).enabled);
        assert!(config(&[(LAT_KEY, "42.2")]).place.is_none());
        assert!(config(&[(LAT_KEY, "42.2"), (LON_KEY, "west")])
            .place
            .is_none());
        assert!(config(&[(LAT_KEY, "NaN"), (LON_KEY, "1")]).place.is_none());
        let place = config(&[(LAT_KEY, " 42.2 "), (LON_KEY, "-8.7"), (CITY_KEY, "Vigo")]).place;
        assert_eq!(
            place,
            Some(Place {
                latitude: 42.2,
                longitude: -8.7,
                city: Some("Vigo".into())
            })
        );
        // The equator and Greenwich are places too.
        assert!(config(&[(LAT_KEY, "0"), (LON_KEY, "0")]).place.is_some());
    }

    #[test]
    fn a_detected_city_does_not_change_what_is_wanted() {
        assert_eq!(config(&[]), config(&[(CITY_KEY, "Vigo")]));
        let picked = |city| config(&[(LAT_KEY, "42.2"), (LON_KEY, "-8.7"), (CITY_KEY, city)]);
        assert_ne!(picked("Vigo"), picked("Pontevedra"));
    }

    #[test]
    fn a_picked_city_is_asked_for_once_it_is_whole() {
        let now = Instant::now();
        let mut refresh = Refresh::default();
        refresh.configure(config(&[]), now);
        assert_eq!(refresh.take_due(now), Some(config(&[])));
        assert_eq!(refresh.take_due(now), None);
        let step = Duration::from_millis(10);
        refresh.configure(config(&[(LAT_KEY, "42.2")]), now);
        let half = config(&[(LAT_KEY, "42.2"), (LON_KEY, "-8.7")]);
        refresh.configure(half, now + step);
        let whole = config(&[(LAT_KEY, "42.2"), (LON_KEY, "-8.7"), (CITY_KEY, "Vigo")]);
        refresh.configure(whole.clone(), now + 2 * step);
        assert_eq!(refresh.take_due(now + SETTLE), None);
        assert_eq!(refresh.take_due(now + 2 * step + SETTLE), Some(whole));
    }

    #[test]
    fn an_answer_for_the_old_settings_is_dropped() {
        let now = Instant::now();
        let mut refresh = Refresh::default();
        let old = config(&[]);
        refresh.configure(old.clone(), now);
        refresh.take_due(now);
        let new = config(&[("kiri-temp-unit", "fahrenheit")]);
        refresh.configure(new.clone(), now);
        assert!(!refresh.finished(&old, true, now));
        assert_eq!(refresh.take_due(now + SETTLE), Some(new.clone()));
        assert!(refresh.finished(&new, true, now));
        assert_eq!(refresh.deadline(), Some(now + REFRESH));
    }

    #[test]
    fn failures_are_retried_ever_more_slowly() {
        let now = Instant::now();
        let mut refresh = Refresh::default();
        let wanted = config(&[]);
        refresh.configure(wanted.clone(), now);
        let mut minutes = Vec::new();
        for _ in 0..7 {
            assert!(refresh.finished(&wanted, false, now));
            minutes.push((refresh.deadline().unwrap() - now).as_secs() / 60);
        }
        assert_eq!(minutes, [1, 2, 4, 8, 16, 30, 30]);
        refresh.finished(&wanted, true, now);
        refresh.finished(&wanted, false, now);
        assert_eq!(refresh.deadline(), Some(now + FIRST_RETRY));
    }

    #[test]
    fn a_disabled_widget_asks_for_nothing() {
        let now = Instant::now();
        let mut refresh = Refresh::default();
        refresh.configure(config(&[("kiri-weather-enabled", "false")]), now);
        assert_eq!(refresh.deadline(), None);
        assert_eq!(refresh.take_due(now + REFRESH), None);
        assert!(fetch(&config(&[("kiri-weather-enabled", "false")])).is_err());
    }

    #[test]
    fn the_forecast_is_asked_for_in_the_unit() {
        let place = Place {
            latitude: 42.24,
            longitude: -8.72,
            city: None,
        };
        let celsius = "https://api.open-meteo.com/v1/forecast?latitude=42.24&longitude=-8.72\
                       &current=temperature_2m,weather_code,is_day&timezone=auto";
        assert_eq!(forecast_url(&place, false), celsius);
        assert_eq!(
            forecast_url(&place, true),
            format!("{celsius}&temperature_unit=fahrenheit")
        );
    }

    #[test]
    fn forecasts_are_read() {
        let read = |current: Value| parse_forecast(&json!({ "current": current }), false);
        let night = read(json!({"temperature_2m": 17.6, "weather_code": 1, "is_day": 0})).unwrap();
        assert_eq!(night.degrees, 18);
        assert_eq!(night.condition, Some(Condition::MostlyClear));
        assert_eq!(icon(&night), IconName::Moon);
        let freezing = read(json!({"temperature_2m": 0, "weather_code": 42})).unwrap();
        assert_eq!(freezing.degrees, 0);
        assert_eq!(freezing.condition, Some(Condition::Unknown));
        assert!(freezing.day);
        assert!(read(json!({"weather_code": 1})).is_err());
        assert!(read(json!({"temperature_2m": null})).is_err());
        assert!(parse_forecast(&json!({"error": true}), false).is_err());
    }

    #[test]
    fn the_second_locator_covers_for_the_first() {
        let place = locate(|url| {
            Ok(if url.starts_with("https://ipapi.co") {
                json!({"error": true, "reason": "RateLimited"})
            } else {
                json!({"status": "success", "lat": 42.2, "lon": -8.7, "city": " "})
            })
        });
        assert_eq!(
            place,
            Ok(Place {
                latitude: 42.2,
                longitude: -8.7,
                city: None
            })
        );
        let first = locate(|url| {
            assert!(url.starts_with("https://ipapi.co"), "one answer is enough");
            Ok(json!({"latitude": 1.5, "longitude": 2, "city": "Vigo"}))
        });
        assert_eq!(first.unwrap().city.as_deref(), Some("Vigo"));
    }

    #[test]
    fn an_unknown_place_is_an_error_not_a_guess() {
        assert!(locate(|_| Err("offline".into())).is_err());
        assert!(locate(|_| Ok(json!({"status": "fail"}))).is_err());
    }

    #[test]
    fn the_cache_fills_in_until_the_first_answer() {
        assert_eq!(cached(&settings(&[])), None);
        assert_eq!(cached(&settings(&[(CACHED_TEMP_KEY, "warm")])), None);
        assert_eq!(cached(&settings(&[(CACHED_TEMP_KEY, "inf")])), None);
        let known = cached(&settings(&[
            (CACHED_TEMP_KEY, "21"),
            (CACHED_CONDITION_KEY, "weather.conditions.fog"),
            (CITY_KEY, "Vigo"),
        ]))
        .unwrap();
        assert_eq!((known.degrees, icon(&known)), (21, IconName::CloudFog));
        assert_eq!(known.city.as_deref(), Some("Vigo"));
        let vague = cached(&settings(&[
            (CACHED_TEMP_KEY, "21"),
            (CACHED_CONDITION_KEY, "Foggy"),
        ]))
        .unwrap();
        assert_eq!(
            (vague.condition, icon(&vague)),
            (None, IconName::Thermometer)
        );
    }

    #[test]
    fn only_news_is_stored_and_never_a_picked_city() {
        let detected = reading(12, false);
        let writes = cache_writes(&detected, &settings(&[(CACHED_TEMP_KEY, "12")]));
        assert_eq!(
            writes,
            [
                (CACHED_CONDITION_KEY, "weather.conditions.rain".to_owned()),
                (CITY_KEY, "Vigo".to_owned())
            ]
        );
        let picked = WeatherData {
            detected: false,
            ..detected
        };
        assert!(cache_writes(&picked, &settings(&[]))
            .iter()
            .all(|(key, _)| *key != CITY_KEY));
    }

    #[test]
    fn temperatures_follow_the_unit() {
        crate::i18n::apply_language_setting(Some("en"));
        assert_eq!(format_temp(&reading(21, false), false), "21°C");
        assert_eq!(format_temp(&reading(21, false), true), "70°F");
        assert_eq!(format_temp(&reading(72, true), true), "72°F");
        assert_eq!(format_temp(&reading(72, true), false), "22°C");
        let chilly = parse_forecast(&json!({"current": {"temperature_2m": -0.4}}), false).unwrap();
        assert_eq!(format_temp(&chilly, false), "0°C");
    }

    #[test]
    fn the_tooltip_joins_what_is_known() {
        crate::i18n::apply_language_setting(Some("en"));
        let full = reading(12, false);
        assert_eq!(tooltip(&full).as_deref(), Some("Rainy — Vigo"));
        let vague = WeatherData {
            condition: None,
            ..full.clone()
        };
        assert_eq!(tooltip(&vague).as_deref(), Some("Vigo"));
        let nowhere = WeatherData { city: None, ..full };
        assert_eq!(tooltip(&nowhere).as_deref(), Some("Rainy"));
        let nothing = WeatherData {
            condition: None,
            ..nowhere
        };
        assert_eq!(tooltip(&nothing), None);
    }

    #[test]
    fn every_code_has_its_icon() {
        use IconName::*;
        for (codes, day_icon) in [
            (&[0, 1][..], Sun),
            (&[2, 3], Cloud),
            (&[45, 48], CloudFog),
            (&[51, 53, 55, 56, 57], CloudDrizzle),
            (&[61, 63, 65, 66, 67, 80, 81, 82], CloudRain),
            (&[71, 73, 75, 77, 85, 86], CloudSnow),
            (&[95, 96, 99], CloudLightning),
            (&[5, -1, 100], Thermometer),
        ] {
            for code in codes {
                assert_eq!(
                    Condition::from_code(Some(*code)).icon(true),
                    day_icon,
                    "{code}"
                );
            }
        }
        assert_eq!(Condition::from_code(Some(0)).icon(false), Moon);
        assert_eq!(Condition::from_code(Some(3)).icon(false), Cloud);
        assert_eq!(Condition::from_code(None), Condition::Unknown);
    }

    #[test]
    fn condition_keys_are_messages_and_read_back() {
        crate::i18n::apply_language_setting(Some("en"));
        for condition in Condition::ALL {
            assert_eq!(Condition::from_key(condition.key()), Some(condition));
            assert_ne!(crate::i18n::t(condition.key()), condition.key());
        }
    }
}
