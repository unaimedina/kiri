//! Web requests of the interface: weather, city search and announcements.

use std::time::Duration;

use ureq::tls::{RootCerts, TlsConfig, TlsProvider};

/// An agent whose requests take at most `limit` each. It uses SChannel with the Windows root
/// store, so no TLS stack of its own is built into Kiri.
pub fn agent(limit: Duration) -> ureq::Agent {
    ureq::Agent::config_builder()
        .tls_config(
            TlsConfig::builder()
                .provider(TlsProvider::NativeTls)
                .root_certs(RootCerts::PlatformVerifier)
                .build(),
        )
        .timeout_global(Some(limit))
        .build()
        .new_agent()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn requests_use_the_tls_of_windows() {
        let agent = agent(Duration::from_secs(3));
        assert_eq!(
            agent.config().tls_config().provider(),
            TlsProvider::NativeTls
        );
        assert_eq!(
            agent.config().timeouts().global,
            Some(Duration::from_secs(3))
        );
    }

    /// Reaches the real services: run it by hand after updating `ureq`.
    #[test]
    #[ignore = "needs the network"]
    fn the_services_answer_over_https() {
        let agent = agent(Duration::from_secs(20));
        for url in [
            "https://api.open-meteo.com/v1/forecast?latitude=0&longitude=0&current=temperature_2m",
            "https://geocoding-api.open-meteo.com/v1/search?name=Bilbao&count=1",
        ] {
            let body = agent
                .get(url)
                .call()
                .and_then(|mut answer| answer.body_mut().read_to_string())
                .unwrap_or_else(|e| panic!("{url}: {e}"));
            assert!(body.starts_with('{'), "{url}: {body}");
        }
    }
}
