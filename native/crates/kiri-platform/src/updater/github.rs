//! Pure parts of the update feed: GitHub release selection, version
//! comparison, asset names and `.sha256` parsing. No network, no files.
//!
//! A release carries two packages: the portable zip (`kiri.exe` + `LICENSE`)
//! and the MSI installer, each with a `.sha256`. Which one an update uses
//! depends on how the running Kiri was installed ([`Package::for_install`]).

use std::cmp::Ordering;

use serde::Deserialize;

/// Recent releases of the repository, newest first. Unauthenticated requests
/// get 60 per hour per IP, plenty for one check a day plus manual checks.
pub const RELEASES_URL: &str = "https://api.github.com/repos/unaimedina/kiri/releases?per_page=10";
/// Release tags look like `kiri-v0.3.1`.
const TAG_PREFIX: &str = "kiri-v";
/// Release pages, `<RELEASE_PAGE_PREFIX><tag>`.
const RELEASE_PAGE_PREFIX: &str = "https://github.com/unaimedina/kiri/releases/tag/";

/// One entry of the GitHub releases API (only the fields Kiri reads).
#[derive(Clone, Debug, Deserialize)]
pub struct GhRelease {
    pub tag_name: String,
    #[serde(default)]
    pub draft: bool,
    #[serde(default)]
    pub prerelease: bool,
    #[serde(default)]
    pub published_at: Option<String>,
    #[serde(default)]
    pub body: Option<String>,
    #[serde(default)]
    pub assets: Vec<GhAsset>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct GhAsset {
    pub name: String,
    pub browser_download_url: String,
    #[serde(default)]
    pub size: u64,
}

/// The release asset an update installs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Package {
    /// `kiri-<version>-windows-x64.zip`: the exe is swapped in place.
    Zip,
    /// `kiri-<version>-x64.msi`: run through `msiexec`.
    Msi,
}

impl Package {
    /// The package that updates a Kiri installed as `kind`: the MSI for an MSI
    /// install (so Windows' record of it stays right), the zip otherwise.
    pub fn for_install(kind: crate::install::InstallKind) -> Self {
        match kind {
            crate::install::InstallKind::Msi => Self::Msi,
            crate::install::InstallKind::Portable => Self::Zip,
        }
    }
}

/// A release newer than the running version, with what is needed to install it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Release {
    pub version: String,
    pub date: Option<String>,
    /// Notes of every release newer than the running version up to this one (see
    /// [`notes_between`]).
    pub notes: Option<String>,
    pub package: Package,
    pub asset_name: String,
    pub asset_url: String,
    /// Size reported by GitHub (0 when unknown).
    pub asset_size: u64,
    pub sha256_url: String,
}

/// A SemVer version (`MAJOR.MINOR.PATCH[-PRE][+BUILD]`); build metadata is ignored.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Version {
    major: u64,
    minor: u64,
    patch: u64,
    pre: Vec<PreIdent>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum PreIdent {
    Numeric(u64),
    Alpha(String),
}

impl Version {
    pub fn parse(value: &str) -> Option<Self> {
        let value = value.trim();
        let value = value.split_once('+').map_or(value, |(core, _)| core);
        let (core, pre) = match value.split_once('-') {
            Some((core, pre)) => (core, Some(pre)),
            None => (value, None),
        };
        let mut parts = core.split('.');
        let major = parse_number(parts.next()?)?;
        let minor = parse_number(parts.next()?)?;
        let patch = parse_number(parts.next()?)?;
        if parts.next().is_some() {
            return None;
        }
        let pre = match pre {
            None => Vec::new(),
            Some(pre) => pre
                .split('.')
                .map(|ident| {
                    if ident.is_empty()
                        || !ident.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
                    {
                        None
                    } else if ident.chars().all(|c| c.is_ascii_digit()) {
                        ident.parse().ok().map(PreIdent::Numeric)
                    } else {
                        Some(PreIdent::Alpha(ident.to_string()))
                    }
                })
                .collect::<Option<Vec<_>>>()?,
        };
        Some(Self {
            major,
            minor,
            patch,
            pre,
        })
    }

    /// Below 1.0.0 or carrying a pre-release suffix.
    pub fn is_prerelease_channel(&self) -> bool {
        self.major == 0 || !self.pre.is_empty()
    }
}

fn parse_number(part: &str) -> Option<u64> {
    if part.is_empty() || !part.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    part.parse().ok()
}

impl Ord for Version {
    fn cmp(&self, other: &Self) -> Ordering {
        (self.major, self.minor, self.patch)
            .cmp(&(other.major, other.minor, other.patch))
            .then_with(|| match (self.pre.is_empty(), other.pre.is_empty()) {
                (true, true) => Ordering::Equal,
                // A pre-release sorts before its release.
                (true, false) => Ordering::Greater,
                (false, true) => Ordering::Less,
                (false, false) => {
                    for (a, b) in self.pre.iter().zip(&other.pre) {
                        let order = match (a, b) {
                            (PreIdent::Numeric(a), PreIdent::Numeric(b)) => a.cmp(b),
                            (PreIdent::Numeric(_), PreIdent::Alpha(_)) => Ordering::Less,
                            (PreIdent::Alpha(_), PreIdent::Numeric(_)) => Ordering::Greater,
                            (PreIdent::Alpha(a), PreIdent::Alpha(b)) => a.cmp(b),
                        };
                        if order != Ordering::Equal {
                            return order;
                        }
                    }
                    self.pre.len().cmp(&other.pre.len())
                }
            })
    }
}

impl PartialOrd for Version {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

/// The version in a `kiri-v<x.y.z>` tag.
pub fn tag_version(tag: &str) -> Option<&str> {
    tag.strip_prefix(TAG_PREFIX)
}

/// The release's `package` and checksum asset names for `version`.
pub fn asset_names(version: &str, package: Package) -> (String, String) {
    let asset = match package {
        Package::Zip => format!("kiri-{version}-windows-x64.zip"),
        Package::Msi => format!("kiri-{version}-x64.msi"),
    };
    let sha = format!("{asset}.sha256");
    (asset, sha)
}

/// Prerelease policy: while the running version is below 1.0.0 (every Kiri
/// release so far is published as a GitHub prerelease) or is itself a
/// pre-release, prereleases are offered. From a stable 1.x on, only releases
/// not marked as prerelease are, so marking a release as prerelease pulls it.
pub fn include_prereleases(current: &Version) -> bool {
    current.is_prerelease_channel()
}

/// The GitHub page of the release of `version`.
pub fn release_page_url(version: &str) -> String {
    format!("{RELEASE_PAGE_PREFIX}{TAG_PREFIX}{version}")
}

/// The notes of every published release after `from` up to and including `to`, newest first.
/// One release gives its body as is; several are each put under a `## Kiri <x.y.z>` heading.
/// Drafts, foreign tags, empty bodies and (per [`include_prereleases`] of `from`) prereleases
/// are skipped; a release whose assets are incomplete still counts, its changes ship in the
/// newer build. `None` when there is nothing to show.
pub fn notes_between(releases: &[GhRelease], from: &str, to: &str) -> Option<String> {
    let from = Version::parse(from)?;
    let to = Version::parse(to)?;
    let allow_pre = include_prereleases(&from);
    let mut picked: Vec<(Version, &str, &str)> = releases
        .iter()
        .filter(|r| !r.draft && (allow_pre || !r.prerelease))
        .filter_map(|r| {
            let version_str = tag_version(&r.tag_name)?;
            let version = Version::parse(version_str)?;
            let body = r.body.as_deref().map(str::trim).filter(|b| !b.is_empty())?;
            (version > from && version <= to).then_some((version, version_str, body))
        })
        .collect();
    picked.sort_by(|a, b| b.0.cmp(&a.0));
    picked.dedup_by(|a, b| a.0 == b.0);
    match picked.as_slice() {
        [] => None,
        [(_, _, body)] => Some(format!("{body}\n")),
        many => Some(
            many.iter()
                .map(|(_, version, body)| format!("## Kiri {version}\n\n{body}\n"))
                .collect::<Vec<_>>()
                .join("\n"),
        ),
    }
}

/// The notes of the published release of `version` alone.
pub fn notes_of(releases: &[GhRelease], version: &str) -> Option<String> {
    releases
        .iter()
        .filter(|r| !r.draft && tag_version(&r.tag_name) == Some(version))
        .find_map(|r| r.body.as_deref().map(str::trim).filter(|b| !b.is_empty()))
        .map(|body| format!("{body}\n"))
}

/// The newest release newer than `current` that can be installed as
/// `package`, if any. Drafts, foreign tags, unparsable versions, releases
/// without both the package and its checksum and (per
/// [`include_prereleases`]) prereleases are skipped. Its notes cover every
/// release between `current` and it ([`notes_between`]).
pub fn select_release(releases: &[GhRelease], current: &str, package: Package) -> Option<Release> {
    let current_str = current;
    let current = Version::parse(current)?;
    let allow_pre = include_prereleases(&current);
    let mut release = releases
        .iter()
        .filter(|r| !r.draft && (allow_pre || !r.prerelease))
        .filter_map(|r| {
            let version_str = tag_version(&r.tag_name)?;
            let version = Version::parse(version_str)?;
            let (asset_name, sha_name) = asset_names(version_str, package);
            let asset = r.assets.iter().find(|a| a.name == asset_name)?;
            let sha = r.assets.iter().find(|a| a.name == sha_name)?;
            Some((
                version,
                Release {
                    version: version_str.to_string(),
                    date: r.published_at.clone().filter(|d| !d.is_empty()),
                    notes: r.body.clone().filter(|b| !b.trim().is_empty()),
                    package,
                    asset_name,
                    asset_url: asset.browser_download_url.clone(),
                    asset_size: asset.size,
                    sha256_url: sha.browser_download_url.clone(),
                },
            ))
        })
        .filter(|(version, _)| *version > current)
        .max_by(|(a, _), (b, _)| a.cmp(b))
        .map(|(_, release)| release)?;
    release.notes = notes_between(releases, current_str, &release.version).or(release.notes);
    Some(release)
}

/// Parses a `sha256sum` line (`<hex>  <name>` or `<hex> *<name>`) and
/// returns the lowercase digest. When the line names a file it must be
/// `expected_name`.
pub fn parse_sha256_file(text: &str, expected_name: &str) -> Option<String> {
    let line = text
        .trim_start_matches('\u{feff}')
        .lines()
        .map(str::trim)
        .find(|l| !l.is_empty())?;
    let mut parts = line.splitn(2, char::is_whitespace);
    let digest = parts.next()?;
    if digest.len() != 64 || !digest.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    if let Some(name) = parts.next() {
        let name = name.trim().trim_start_matches('*');
        if !name.is_empty() && name != expected_name {
            return None;
        }
    }
    Some(digest.to_ascii_lowercase())
}

/// Lowercase hex of `bytes`.
pub fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write;
    bytes
        .iter()
        .fold(String::with_capacity(bytes.len() * 2), |mut s, b| {
            let _ = write!(s, "{b:02x}");
            s
        })
}

/// True for the `kiri.exe` entry of a release zip (at the root or in a folder).
pub fn is_exe_entry(entry_name: &str) -> bool {
    let name = entry_name.rsplit(['/', '\\']).next().unwrap_or(entry_name);
    name.eq_ignore_ascii_case("kiri.exe")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Trimmed from a real `GET /repos/{owner}/{repo}/releases` response.
    const FIXTURE: &str = r####"[
      {
        "tag_name": "kiri-v0.3.0",
        "name": "Kiri 0.3.0",
        "draft": true,
        "prerelease": true,
        "published_at": null,
        "body": "draft",
        "assets": []
      },
      {
        "url": "https://api.github.com/repos/unaimedina/kiri/releases/3",
        "tag_name": "kiri-v0.2.1",
        "name": "Kiri 0.2.1",
        "draft": false,
        "prerelease": true,
        "created_at": "2026-12-10T09:58:01Z",
        "published_at": "2026-12-10T10:00:00Z",
        "body": "### Fixes\n\n- dock: keep pinned apps\n",
        "assets": [
          {
            "name": "kiri-0.2.1-windows-x64.zip",
            "size": 9123456,
            "content_type": "application/zip",
            "browser_download_url": "https://github.com/unaimedina/kiri/releases/download/kiri-v0.2.1/kiri-0.2.1-windows-x64.zip"
          },
          {
            "name": "kiri-0.2.1-windows-x64.zip.sha256",
            "size": 93,
            "browser_download_url": "https://github.com/unaimedina/kiri/releases/download/kiri-v0.2.1/kiri-0.2.1-windows-x64.zip.sha256"
          },
          {
            "name": "kiri-0.2.1-x64.msi",
            "size": 7340032,
            "content_type": "application/x-msi",
            "browser_download_url": "https://github.com/unaimedina/kiri/releases/download/kiri-v0.2.1/kiri-0.2.1-x64.msi"
          },
          {
            "name": "kiri-0.2.1-x64.msi.sha256",
            "size": 85,
            "browser_download_url": "https://github.com/unaimedina/kiri/releases/download/kiri-v0.2.1/kiri-0.2.1-x64.msi.sha256"
          }
        ]
      },
      {
        "tag_name": "kiri-v0.10.0",
        "draft": false,
        "prerelease": true,
        "published_at": "2026-12-11T10:00:00Z",
        "body": "",
        "assets": [
          {
            "name": "kiri-0.10.0-windows-x64.zip",
            "size": 1,
            "browser_download_url": "https://example.invalid/0.10.0.zip"
          },
          {
            "name": "kiri-0.10.0-x64.msi",
            "size": 1,
            "browser_download_url": "https://example.invalid/0.10.0.msi"
          }
        ]
      },
      {
        "tag_name": "v3.9.0",
        "draft": false,
        "prerelease": false,
        "published_at": "2026-01-01T00:00:00Z",
        "body": "old app",
        "assets": [
          {
            "name": "kiri-3.9.0-windows-x64.zip",
            "browser_download_url": "https://example.invalid/3.9.0.zip"
          },
          {
            "name": "kiri-3.9.0-windows-x64.zip.sha256",
            "browser_download_url": "https://example.invalid/3.9.0.zip.sha256"
          }
        ]
      },
      {
        "tag_name": "kiri-v0.2.0",
        "draft": false,
        "prerelease": true,
        "published_at": "2026-12-01T10:00:00Z",
        "body": null,
        "assets": [
          {
            "name": "kiri-0.2.0-windows-x64.zip",
            "size": 9000000,
            "browser_download_url": "https://example.invalid/0.2.0.zip"
          },
          {
            "name": "kiri-0.2.0-windows-x64.zip.sha256",
            "browser_download_url": "https://example.invalid/0.2.0.zip.sha256"
          }
        ]
      }
    ]"####;

    fn releases() -> Vec<GhRelease> {
        serde_json::from_str(FIXTURE).expect("fixture parses")
    }

    /// The first real Kiri releases (bodies as published, assets trimmed), plus a draft.
    const REAL_FIXTURE: &str = r####"[
      {
        "tag_name": "kiri-v0.4.0",
        "draft": true,
        "prerelease": true,
        "published_at": null,
        "body": "### Features\n\n- **native:** unreleased draft\n",
        "assets": []
      },
      {
        "html_url": "https://github.com/unaimedina/kiri/releases/tag/kiri-v0.3.0",
        "tag_name": "kiri-v0.3.0",
        "name": "Kiri 0.3.0",
        "draft": false,
        "prerelease": true,
        "published_at": "2026-12-18T20:59:59Z",
        "body": "### Features\n\n- **native:** add a dock icon size setting and draw icons pixel-sharp\n\n### Fixes\n\n- **native:** extract large app icons instead of 32 px ones\n- **native:** open tray apps even when their tray icon can't be identified\n",
        "assets": [
          {
            "name": "kiri-0.3.0-windows-x64.zip",
            "size": 9500000,
            "browser_download_url": "https://github.com/unaimedina/kiri/releases/download/kiri-v0.3.0/kiri-0.3.0-windows-x64.zip"
          },
          {
            "name": "kiri-0.3.0-windows-x64.zip.sha256",
            "size": 93,
            "browser_download_url": "https://github.com/unaimedina/kiri/releases/download/kiri-v0.3.0/kiri-0.3.0-windows-x64.zip.sha256"
          }
        ]
      },
      {
        "tag_name": "kiri-v0.2.0",
        "name": "Kiri 0.2.0",
        "draft": false,
        "prerelease": true,
        "published_at": "2026-12-18T19:38:51Z",
        "body": "### Features\n\n- **native:** install updates from GitHub releases\n",
        "assets": [
          {
            "name": "kiri-0.2.0-windows-x64.zip",
            "size": 9400000,
            "browser_download_url": "https://github.com/unaimedina/kiri/releases/download/kiri-v0.2.0/kiri-0.2.0-windows-x64.zip"
          },
          {
            "name": "kiri-0.2.0-windows-x64.zip.sha256",
            "size": 93,
            "browser_download_url": "https://github.com/unaimedina/kiri/releases/download/kiri-v0.2.0/kiri-0.2.0-windows-x64.zip.sha256"
          }
        ]
      },
      {
        "tag_name": "kiri-v0.1.0",
        "name": "Kiri 0.1.0",
        "draft": false,
        "prerelease": true,
        "published_at": "2026-12-18T19:11:33Z",
        "body": "First Kiri version. The shell runs on the native GPUI app in `native/`.\n",
        "assets": []
      }
    ]"####;

    fn real_releases() -> Vec<GhRelease> {
        serde_json::from_str(REAL_FIXTURE).expect("real fixture parses")
    }

    const NOTES_030: &str = "### Features\n\n- **native:** add a dock icon size setting and draw icons pixel-sharp\n\n### Fixes\n\n- **native:** extract large app icons instead of 32 px ones\n- **native:** open tray apps even when their tray icon can't be identified\n";

    #[test]
    fn one_version_behind_gets_that_release_notes() {
        let release = select_release(&real_releases(), "0.2.0", Package::Zip).expect("an update");
        assert_eq!(release.version, "0.3.0");
        assert_eq!(release.notes.as_deref(), Some(NOTES_030));
    }

    #[test]
    fn skipped_versions_get_every_note_newest_first() {
        let release = select_release(&real_releases(), "0.1.0", Package::Zip).expect("an update");
        assert_eq!(release.version, "0.3.0");
        let expected = format!(
            "## Kiri 0.3.0\n\n{NOTES_030}\n## Kiri 0.2.0\n\n### Features\n\n- **native:** install updates from GitHub releases\n"
        );
        assert_eq!(release.notes.as_deref(), Some(expected.as_str()));
    }

    #[test]
    fn notes_between_bounds_and_filters() {
        let list = real_releases();
        // The draft 0.4.0 never shows; the range is (from, to].
        assert_eq!(
            notes_between(&list, "0.2.0", "0.4.0").as_deref(),
            Some(NOTES_030)
        );
        assert!(notes_between(&list, "0.3.0", "0.3.0").is_none());
        assert!(notes_between(&list, "0.3.0", "0.2.0").is_none());
        assert!(notes_between(&list, "bad", "0.3.0").is_none());
        assert!(notes_between(&[], "0.1.0", "0.3.0").is_none());
        // From 0.0.9 the first release's paragraph is included too.
        let all = notes_between(&list, "0.0.9", "0.3.0").expect("notes");
        assert!(all.starts_with("## Kiri 0.3.0\n"));
        assert!(all.ends_with("## Kiri 0.1.0\n\nFirst Kiri version. The shell runs on the native GPUI app in `native/`.\n"));
        // A stable version skips releases marked as prerelease.
        assert!(notes_between(&list, "1.0.0", "2.0.0").is_none());
        // Empty bodies are skipped (the fixture's 0.2.0 has none).
        assert!(notes_between(&releases(), "0.1.0", "0.2.0").is_none());
    }

    #[test]
    fn notes_of_one_release() {
        let list = real_releases();
        assert_eq!(notes_of(&list, "0.3.0").as_deref(), Some(NOTES_030));
        assert!(notes_of(&list, "0.4.0").is_none(), "drafts are skipped");
        assert!(notes_of(&list, "9.9.9").is_none());
    }

    #[test]
    fn builds_release_page_urls() {
        assert_eq!(
            release_page_url("0.3.0"),
            "https://github.com/unaimedina/kiri/releases/tag/kiri-v0.3.0"
        );
    }

    fn v(s: &str) -> Version {
        Version::parse(s).unwrap_or_else(|| panic!("{s} parses"))
    }

    #[test]
    fn compares_versions_numerically() {
        assert!(v("0.10.0") > v("0.9.9"));
        assert!(v("1.0.0") > v("0.99.99"));
        assert!(v("0.2.1") > v("0.2.0"));
        assert_eq!(v("1.2.3+build.5"), v("1.2.3"));
    }

    #[test]
    fn orders_prereleases_per_semver() {
        let ordered = [
            "1.0.0-alpha",
            "1.0.0-alpha.1",
            "1.0.0-alpha.beta",
            "1.0.0-beta",
            "1.0.0-beta.2",
            "1.0.0-beta.11",
            "1.0.0-rc.1",
            "1.0.0",
        ];
        for pair in ordered.windows(2) {
            assert!(v(pair[0]) < v(pair[1]), "{} < {}", pair[0], pair[1]);
        }
    }

    #[test]
    fn rejects_malformed_versions() {
        for bad in [
            "",
            "1",
            "1.2",
            "1.2.3.4",
            "v1.2.3",
            "1.x.3",
            "1.2.3-",
            "1.2.3-a..b",
        ] {
            assert!(Version::parse(bad).is_none(), "{bad:?}");
        }
    }

    #[test]
    fn picks_the_newest_complete_release() {
        let release = select_release(&releases(), "0.1.0", Package::Zip).expect("an update");
        // 0.3.0 is a draft, 0.10.0 lacks its checksum and v3.9.0 is a foreign tag.
        assert_eq!(release.version, "0.2.1");
        assert_eq!(release.date.as_deref(), Some("2026-12-10T10:00:00Z"));
        assert_eq!(
            release.notes.as_deref(),
            Some("### Fixes\n\n- dock: keep pinned apps\n")
        );
        assert_eq!(release.package, Package::Zip);
        assert_eq!(release.asset_name, "kiri-0.2.1-windows-x64.zip");
        assert_eq!(release.asset_size, 9_123_456);
        assert!(release
            .asset_url
            .ends_with("/kiri-v0.2.1/kiri-0.2.1-windows-x64.zip"));
        assert!(release.sha256_url.ends_with(".zip.sha256"));
    }

    #[test]
    fn msi_installs_pick_the_msi() {
        let release = select_release(&releases(), "0.1.0", Package::Msi).expect("an update");
        // 0.10.0 has an MSI but no checksum for it.
        assert_eq!(release.version, "0.2.1");
        assert_eq!(release.package, Package::Msi);
        assert_eq!(release.asset_name, "kiri-0.2.1-x64.msi");
        assert_eq!(release.asset_size, 7_340_032);
        assert_eq!(
            release.asset_url,
            "https://github.com/unaimedina/kiri/releases/download/kiri-v0.2.1/kiri-0.2.1-x64.msi"
        );
        assert!(release.sha256_url.ends_with("/kiri-0.2.1-x64.msi.sha256"));
        assert_eq!(
            release.notes.as_deref(),
            Some("### Fixes\n\n- dock: keep pinned apps\n")
        );
    }

    #[test]
    fn msi_installs_skip_releases_without_an_msi() {
        // The first releases shipped only the zip.
        assert!(select_release(&real_releases(), "0.1.0", Package::Msi).is_none());
        assert_eq!(
            select_release(&real_releases(), "0.1.0", Package::Zip).map(|r| r.version),
            Some("0.3.0".to_string())
        );
        // Without 0.2.1's MSI, nothing newer than 0.1.0 has one (0.2.0 is zip only).
        let mut list = releases();
        list[1].assets.retain(|a| !a.name.contains(".msi"));
        assert!(select_release(&list, "0.1.0", Package::Msi).is_none());
        assert_eq!(
            select_release(&list, "0.1.0", Package::Zip).map(|r| r.version),
            Some("0.2.1".to_string())
        );
    }

    #[test]
    fn the_install_kind_picks_the_package() {
        use crate::install::InstallKind;
        assert_eq!(Package::for_install(InstallKind::Msi), Package::Msi);
        assert_eq!(Package::for_install(InstallKind::Portable), Package::Zip);
    }

    #[test]
    fn offers_nothing_when_up_to_date_or_ahead() {
        assert!(select_release(&releases(), "0.2.1", Package::Zip).is_none());
        assert!(select_release(&releases(), "0.5.0", Package::Zip).is_none());
        assert!(select_release(&[], "0.1.0", Package::Zip).is_none());
    }

    #[test]
    fn stable_versions_ignore_prereleases() {
        let mut list = releases();
        for r in &mut list {
            if let Some(rest) = r.tag_name.strip_prefix("kiri-v0.") {
                r.tag_name = format!("kiri-v1.{rest}");
                for a in &mut r.assets {
                    a.name = a.name.replacen("kiri-0.", "kiri-1.", 1);
                }
            }
        }
        // Every 1.x entry is still marked prerelease: a stable 1.0.0 skips them.
        assert!(select_release(&list, "1.0.0", Package::Zip).is_none());
        // A pre-release build follows prereleases.
        assert_eq!(
            select_release(&list, "1.0.0-rc.1", Package::Zip).map(|r| r.version),
            Some("1.2.1".to_string())
        );
        list[1].prerelease = false;
        assert_eq!(
            select_release(&list, "1.0.0", Package::Zip).map(|r| r.version),
            Some("1.2.1".to_string())
        );
    }

    #[test]
    fn prerelease_policy() {
        assert!(include_prereleases(&v("0.1.0")));
        assert!(include_prereleases(&v("1.0.0-rc.1")));
        assert!(!include_prereleases(&v("1.0.0")));
    }

    #[test]
    fn builds_asset_names() {
        assert_eq!(
            asset_names("0.2.1", Package::Zip),
            (
                "kiri-0.2.1-windows-x64.zip".to_string(),
                "kiri-0.2.1-windows-x64.zip.sha256".to_string()
            )
        );
        assert_eq!(
            asset_names("0.2.1", Package::Msi),
            (
                "kiri-0.2.1-x64.msi".to_string(),
                "kiri-0.2.1-x64.msi.sha256".to_string()
            )
        );
        assert_eq!(tag_version("kiri-v0.2.1"), Some("0.2.1"));
        assert_eq!(tag_version("v3.9.0"), None);
    }

    #[test]
    fn parses_sha256sum_output() {
        let digest = "9F86D081884C7D659A2FEAA0C55AD015A3BF4F1B2B0B822CD15D6C15B0F00A08";
        let name = "kiri-0.2.1-windows-x64.zip";
        let lower = digest.to_ascii_lowercase();
        assert_eq!(
            parse_sha256_file(&format!("{digest}  {name}\n"), name),
            Some(lower.clone())
        );
        assert_eq!(
            parse_sha256_file(&format!("{digest} *{name}\r\n"), name),
            Some(lower.clone())
        );
        assert_eq!(parse_sha256_file(digest, name), Some(lower.clone()));
        assert_eq!(
            parse_sha256_file(&format!("\u{feff}\n{digest}  {name}"), name),
            Some(lower)
        );
        assert_eq!(
            parse_sha256_file(&format!("{digest}  other.zip"), name),
            None
        );
        assert_eq!(parse_sha256_file("abc123  file", name), None);
        assert_eq!(parse_sha256_file("", name), None);
        assert_eq!(parse_sha256_file(&"z".repeat(64), name), None);
    }

    #[test]
    fn hexes_bytes() {
        assert_eq!(hex(&[0x00, 0x0f, 0xab, 0xff]), "000fabff");
    }

    #[test]
    fn finds_the_exe_entry() {
        assert!(is_exe_entry("kiri.exe"));
        assert!(is_exe_entry("./kiri.exe"));
        assert!(is_exe_entry("kiri-0.2.1/KIRI.EXE"));
        assert!(!is_exe_entry("LICENSE"));
        assert!(!is_exe_entry("kiri.exe.sha256"));
        assert!(!is_exe_entry("notkiri.exe"));
    }
}
