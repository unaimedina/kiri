//! How a network is protected, and the profile Windows needs to join it.

use windows::Win32::NetworkManagement::WiFi::{
    DOT11_AUTH_ALGORITHM, DOT11_AUTH_ALGO_80211_OPEN, DOT11_AUTH_ALGO_80211_SHARED_KEY,
    DOT11_AUTH_ALGO_OWE, DOT11_AUTH_ALGO_RSNA, DOT11_AUTH_ALGO_RSNA_PSK, DOT11_AUTH_ALGO_WPA,
    DOT11_AUTH_ALGO_WPA3_ENT, DOT11_AUTH_ALGO_WPA3_ENT_192, DOT11_AUTH_ALGO_WPA3_SAE,
    DOT11_AUTH_ALGO_WPA_PSK,
};

use super::wlan::Ssid;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Security {
    Open,
    Wep,
    Wpa,
    Wpa2,
    Wpa3,
    /// Encrypted without a password.
    Owe,
    Enterprise,
    Other,
}

impl Security {
    pub(super) fn new(algorithm: DOT11_AUTH_ALGORITHM, secured: bool) -> Self {
        match algorithm {
            DOT11_AUTH_ALGO_80211_OPEN if !secured => Self::Open,
            DOT11_AUTH_ALGO_80211_OPEN | DOT11_AUTH_ALGO_80211_SHARED_KEY => Self::Wep,
            DOT11_AUTH_ALGO_WPA_PSK => Self::Wpa,
            DOT11_AUTH_ALGO_RSNA_PSK => Self::Wpa2,
            DOT11_AUTH_ALGO_WPA3_SAE => Self::Wpa3,
            DOT11_AUTH_ALGO_OWE => Self::Owe,
            DOT11_AUTH_ALGO_WPA
            | DOT11_AUTH_ALGO_RSNA
            | DOT11_AUTH_ALGO_WPA3_ENT_192
            | DOT11_AUTH_ALGO_WPA3_ENT => Self::Enterprise,
            _ => Self::Other,
        }
    }

    /// The name the app knows it by.
    pub(super) fn label(self) -> &'static str {
        match self {
            Self::Open => "open",
            Self::Wep => "wep",
            Self::Wpa => "wpa",
            Self::Wpa2 => "wpa2",
            Self::Wpa3 => "wpa3",
            Self::Owe => "owe",
            Self::Enterprise => "enterprise",
            Self::Other => "other",
        }
    }

    /// A password is all it takes to join.
    fn is_personal(self) -> bool {
        matches!(self, Self::Wpa | Self::Wpa2 | Self::Wpa3)
    }
}

/// A key already derived from the password, in hexadecimal.
fn is_raw_key(password: &str) -> bool {
    password.len() == 64 && password.bytes().all(|byte| byte.is_ascii_hexdigit())
}

fn is_valid_password(password: &str) -> bool {
    (8..=63).contains(&password.chars().count()) || is_raw_key(password)
}

#[derive(Debug, PartialEq)]
pub(super) enum Plan<'a> {
    UseSaved(&'a str),
    /// Write a profile over the saved one, or one with the name of the network.
    Write(Option<&'a str>),
}

/// How to join a network, or the code of what is missing.
pub(super) fn plan<'a>(
    security: Security,
    saved: Option<&'a str>,
    password: Option<&str>,
) -> Result<Plan<'a>, String> {
    let problem = match (password, saved) {
        (None, Some(name)) => return Ok(Plan::UseSaved(name)),
        (None, None) if security == Security::Open => return Ok(Plan::Write(None)),
        (None, None) if security.is_personal() => "password-required",
        (Some(password), _) if security.is_personal() => {
            if is_valid_password(password) {
                return Ok(Plan::Write(saved));
            }
            "password-length"
        }
        _ => "unsupported",
    };
    Err(problem.into())
}

/// Whether Windows blames the security handshake: with a password just typed, that means a wrong
/// one.
pub(super) fn is_security_failure(reason: u32) -> bool {
    (0x4_0000..0x5_0000).contains(&reason)
}

pub(super) struct Profile<'a> {
    pub name: &'a str,
    pub ssid: &'a Ssid,
    pub security: Security,
    /// The old cipher, which only the older networks use.
    pub tkip: bool,
    pub password: Option<&'a str>,
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

impl Profile<'_> {
    /// The order of the elements is part of the schema.
    pub(super) fn to_xml(&self) -> String {
        let authentication = match self.security {
            Security::Wpa => "WPAPSK",
            Security::Wpa2 => "WPA2PSK",
            Security::Wpa3 => "WPA3SAE",
            _ => "open",
        };
        let encryption = match self.security {
            Security::Wpa | Security::Wpa2 if self.tkip => "TKIP",
            security if security.is_personal() => "AES",
            _ => "none",
        };
        // Many networks offer both WPA3 and WPA2.
        let transition = if self.security == Security::Wpa3 {
            "<transitionMode xmlns=\"http://www.microsoft.com/networking/WLAN/profile/v4\">\
             true</transitionMode>"
        } else {
            ""
        };
        let key = self.password.map_or_else(String::new, |password| {
            let kind = if is_raw_key(password) {
                "networkKey"
            } else {
                "passPhrase"
            };
            format!(
                "<sharedKey><keyType>{kind}</keyType><protected>false</protected>\
                 <keyMaterial>{}</keyMaterial></sharedKey>",
                escape(password)
            )
        });
        format!(
            "<?xml version=\"1.0\"?>\
             <WLANProfile xmlns=\"http://www.microsoft.com/networking/WLAN/profile/v1\">\
             <name>{name}</name>\
             <SSIDConfig><SSID><hex>{hex}</hex><name>{ssid}</name></SSID></SSIDConfig>\
             <connectionType>ESS</connectionType>\
             <connectionMode>auto</connectionMode>\
             <MSM><security>\
             <authEncryption>\
             <authentication>{authentication}</authentication>\
             <encryption>{encryption}</encryption>\
             <useOneX>false</useOneX>{transition}\
             </authEncryption>{key}\
             </security></MSM>\
             </WLANProfile>",
            name = escape(self.name),
            hex = self.ssid.hex(),
            ssid = escape(&self.ssid.name()),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn algorithms_have_the_names_the_app_knows() {
        let label =
            |algorithm, secured| Security::new(DOT11_AUTH_ALGORITHM(algorithm), secured).label();
        assert_eq!(label(1, false), "open");
        assert_eq!(label(1, true), "wep");
        assert_eq!(label(4, true), "wpa");
        assert_eq!(label(7, true), "wpa2");
        assert_eq!(label(9, true), "wpa3");
        assert_eq!(label(10, true), "owe");
        assert_eq!([3, 6, 8, 11].map(|id| label(id, true)), ["enterprise"; 4]);
        assert_eq!(label(99, true), "other");
    }

    #[test]
    fn passwords_have_eight_characters_or_are_a_key() {
        assert!(!is_valid_password("short"));
        assert!(is_valid_password("eight ch"));
        assert!(is_valid_password(&"a".repeat(63)));
        assert!(is_valid_password(&"ñ".repeat(63)));
        assert!(!is_valid_password(&"g".repeat(64)));
        assert!(is_valid_password(&"ab".repeat(32)));
    }

    #[test]
    fn the_plan_depends_on_the_password_and_the_saved_profile() {
        use Security::{Enterprise, Open, Wpa2};
        let good = Some("password1");
        assert_eq!(plan(Enterprise, Some("x"), None), Ok(Plan::UseSaved("x")));
        assert_eq!(plan(Open, None, None), Ok(Plan::Write(None)));
        assert_eq!(plan(Wpa2, None, good), Ok(Plan::Write(None)));
        assert_eq!(plan(Wpa2, Some("x"), good), Ok(Plan::Write(Some("x"))));
        for (security, password, code) in [
            (Wpa2, None, "password-required"),
            (Enterprise, None, "unsupported"),
            (Enterprise, good, "unsupported"),
            (Open, good, "unsupported"),
            (Wpa2, Some("short"), "password-length"),
        ] {
            assert_eq!(plan(security, None, password), Err(code.into()));
        }
    }

    #[test]
    fn security_reasons_are_a_range() {
        assert!([0x4_0000, 0x4_0005, 0x4_8014, 0x4_FFFF]
            .into_iter()
            .all(is_security_failure));
        assert!(![0, 0x3_0000, 0x5_0000].into_iter().any(is_security_failure));
    }

    fn xml(
        name: &str,
        ssid: &str,
        security: Security,
        tkip: bool,
        password: Option<&str>,
    ) -> String {
        Profile {
            name,
            ssid: &Ssid::from(ssid),
            security,
            tkip,
            password,
        }
        .to_xml()
    }

    #[test]
    fn profiles_escape_what_the_user_types() {
        let xml = xml(
            "Café & <Home>",
            "Café",
            Security::Wpa2,
            false,
            Some("p&ss<word>"),
        );
        for part in [
            "<name>Café &amp; &lt;Home&gt;</name>",
            "<hex>436166C3A9</hex>",
            "<authentication>WPA2PSK</authentication><encryption>AES</encryption>",
            "<keyType>passPhrase</keyType>",
            "<keyMaterial>p&amp;ss&lt;word&gt;</keyMaterial>",
        ] {
            assert!(xml.contains(part), "{part} in {xml}");
        }
        assert!(!xml.contains("transitionMode"));
    }

    #[test]
    fn profiles_follow_the_security_of_the_network() {
        let guest = xml("Guest", "Guest", Security::Open, false, None);
        assert!(guest.contains("<authentication>open</authentication><encryption>none<"));
        assert!(!guest.contains("sharedKey"));
        let home = xml("Home", "Home", Security::Wpa3, true, Some("password1"));
        assert!(home.contains("<authentication>WPA3SAE</authentication><encryption>AES<"));
        assert!(home.contains("transitionMode"));
        let old = xml("Old", "Old", Security::Wpa2, true, Some(&"ab".repeat(32)));
        assert!(old.contains("<encryption>TKIP<") && old.contains("networkKey"));
    }
}
