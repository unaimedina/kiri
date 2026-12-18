//! Weather city search: the Open-Meteo geocoding API (same request as useSettings.ts).
use serde::Deserialize;

/// One search result.
#[derive(Clone, Debug, PartialEq)]
pub struct City {
    pub name: String,
    pub country: String,
    pub latitude: f64,
    pub longitude: f64,
}

#[derive(Deserialize)]
struct Response {
    #[serde(default)]
    results: Vec<RawCity>,
}

#[derive(Deserialize)]
struct RawCity {
    name: String,
    #[serde(default)]
    country: Option<String>,
    latitude: f64,
    longitude: f64,
}

/// Minimum query length before searching.
pub const MIN_QUERY: usize = 2;

/// The geocoding URL for `query` in `language`.
pub fn search_url(query: &str, language: &str) -> String {
    format!(
        "https://geocoding-api.open-meteo.com/v1/search?name={}&count=5&language={}&format=json",
        encode(query),
        encode(language)
    )
}

/// `encodeURIComponent`.
fn encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        match b {
            b'A'..=b'Z'
            | b'a'..=b'z'
            | b'0'..=b'9'
            | b'-'
            | b'_'
            | b'.'
            | b'!'
            | b'~'
            | b'*'
            | b'\''
            | b'('
            | b')' => out.push(b as char),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

/// Parses the API's JSON (no `results` = no matches).
pub fn parse(body: &str) -> Result<Vec<City>, String> {
    let r: Response = serde_json::from_str(body).map_err(|e| e.to_string())?;
    Ok(r.results
        .into_iter()
        .map(|c| City {
            name: c.name,
            country: c.country.unwrap_or_default(),
            latitude: c.latitude,
            longitude: c.longitude,
        })
        .collect())
}

/// Blocking search (run it on a background thread).
pub fn search(query: &str, language: &str) -> Result<Vec<City>, String> {
    use ureq::tls::{RootCerts, TlsConfig, TlsProvider};
    // SChannel with the Windows root store (no bundled TLS stack or certificates).
    let agent = ureq::Agent::config_builder()
        .tls_config(
            TlsConfig::builder()
                .provider(TlsProvider::NativeTls)
                .root_certs(RootCerts::PlatformVerifier)
                .build(),
        )
        .timeout_global(Some(std::time::Duration::from_secs(10)))
        .build()
        .new_agent();
    let body = agent
        .get(&search_url(query, language))
        .call()
        .map_err(|e| e.to_string())?
        .body_mut()
        .read_to_string()
        .map_err(|e| e.to_string())?;
    parse(&body)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn url_is_encoded() {
        assert_eq!(
            search_url("São Paulo", "pt-BR"),
            "https://geocoding-api.open-meteo.com/v1/search?name=S%C3%A3o%20Paulo&count=5&language=pt-BR&format=json"
        );
    }

    #[test]
    fn parses_results() {
        let body = r#"{"results":[{"name":"Bilbao","country":"Spain","latitude":43.26,"longitude":-2.93,"id":1},{"name":"X","latitude":1.0,"longitude":2.0}],"generationtime_ms":0.5}"#;
        let cities = parse(body).unwrap();
        assert_eq!(cities.len(), 2);
        assert_eq!(cities[0].name, "Bilbao");
        assert_eq!(cities[0].country, "Spain");
        assert_eq!(cities[1].country, "");
        assert!(parse(r#"{"generationtime_ms":0.5}"#).unwrap().is_empty());
        assert!(parse("<html>").is_err());
    }
}
