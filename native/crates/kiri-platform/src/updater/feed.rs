//! The release feed on GitHub.

use std::time::Duration;

use super::github::{self, GhRelease, Package, Release};
use super::CURRENT_VERSION;
use crate::types::UpdateCheckResult;

/// Limit of a whole feed request, and of each connect or read of a download. A stalled connect to
/// GitHub can take about 21 s and still work.
const STEP_TIMEOUT: Duration = Duration::from_secs(60);

/// An HTTP agent for GitHub. `total` bounds a whole request; the connect and
/// every read are bounded by [`STEP_TIMEOUT`] either way. SChannel with
/// the Windows root store, like the settings window's requests.
pub(super) fn agent(total: Option<Duration>) -> ureq::Agent {
    use ureq::tls::{RootCerts, TlsConfig, TlsProvider};
    let step = Some(STEP_TIMEOUT);
    ureq::Agent::config_builder()
        .tls_config(
            TlsConfig::builder()
                .provider(TlsProvider::NativeTls)
                .root_certs(RootCerts::PlatformVerifier)
                .build(),
        )
        .user_agent(format!("Kiri/{CURRENT_VERSION}"))
        .http_status_as_error(false)
        .timeout_global(total)
        .timeout_connect(step)
        .timeout_per_read(step)
        .build()
        .new_agent()
}

pub(super) type Response = ureq::http::Response<ureq::Body>;

/// GET `url`; non-2xx statuses become readable errors.
pub(super) fn get(agent: &ureq::Agent, url: &str, accept: &str) -> Result<Response, String> {
    let response = agent
        .get(url)
        .header("Accept", accept)
        .header("X-GitHub-Api-Version", "2022-11-28")
        .call()
        .map_err(|e| format!("cannot reach GitHub: {e}"))?;
    let status = response.status().as_u16();
    if (200..300).contains(&status) {
        return Ok(response);
    }
    let rate_limited = response
        .headers()
        .get("x-ratelimit-remaining")
        .and_then(|v| v.to_str().ok())
        == Some("0");
    Err(status_error(status, rate_limited))
}

fn status_error(status: u16, rate_limited: bool) -> String {
    if rate_limited || status == 429 {
        "GitHub rate limit reached; try again later".to_string()
    } else {
        format!("GitHub returned HTTP {status}")
    }
}

pub(super) fn get_text(url: &str, accept: &str) -> Result<String, String> {
    get(&agent(Some(STEP_TIMEOUT)), url, accept)?
        .body_mut()
        .read_to_string()
        .map_err(|e| format!("cannot read the response: {e}"))
}

/// The recent releases of the feed.
pub(super) fn fetch_releases() -> Result<Vec<GhRelease>, String> {
    let result = get_text(github::RELEASES_URL, "application/vnd.github+json").and_then(|text| {
        serde_json::from_str(&text).map_err(|e| format!("unexpected release feed: {e}"))
    });
    if let Err(error) = &result {
        crate::diagnostics::record("update_check", error);
    }
    result
}

/// The package updates use for the running exe.
fn update_package() -> Package {
    Package::for_install(crate::install::current_kind())
}

/// The newest installable release newer than the running version.
pub(super) fn fetch_release() -> Result<Option<Release>, String> {
    Ok(github::select_release(
        &fetch_releases()?,
        CURRENT_VERSION,
        update_package(),
    ))
}

fn check_result(release: &Release) -> UpdateCheckResult {
    UpdateCheckResult {
        available: true,
        version: Some(release.version.clone()),
        date: release.date.clone(),
        body: release.notes.clone(),
    }
}

/// Queries the update feed. Offline, rate-limited or malformed responses are
/// logged and returned as `Err`.
pub(super) fn fetch_update() -> Result<Option<UpdateCheckResult>, String> {
    Ok(fetch_release()?.as_ref().map(check_result))
}

#[cfg(test)]
mod tests {
    use super::status_error;

    #[test]
    fn describes_http_failures() {
        assert_eq!(
            status_error(403, true),
            "GitHub rate limit reached; try again later"
        );
        assert_eq!(
            status_error(429, false),
            "GitHub rate limit reached; try again later"
        );
        assert_eq!(status_error(403, false), "GitHub returned HTTP 403");
        assert_eq!(status_error(404, false), "GitHub returned HTTP 404");
    }
}
