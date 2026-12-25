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
    use Security::*;

    #[test]
    fn the_app_knows_each_protection_by_name() {
        // The numbers are those of Windows.
        for (algorithm, name) in [
            (1, "wep"),
            (2, "wep"),
            (3, "enterprise"),
            (4, "wpa"),
            (5, "other"),
            (6, "enterprise"),
            (7, "wpa2"),
            (8, "enterprise"),
            (9, "wpa3"),
            (10, "owe"),
            (11, "enterprise"),
            (0x8000_0000_u32 as i32, "other"),
        ] {
            let security = Security::new(DOT11_AUTH_ALGORITHM(algorithm), true);
            assert_eq!(security.label(), name, "{algorithm}");
        }
        assert_eq!(Security::new(DOT11_AUTH_ALGO_80211_OPEN, false), Open);
    }

    #[test]
    fn a_password_has_from_8_to_63_letters() {
        let key = "0123456789abcdefABCDEF9876543210".repeat(2);
        for (password, valid) in [
            ("tulipan", false),
            ("tulipan ", true),
            // Letters and not bytes: with these, 63 are 126.
            (&"ж".repeat(63), true),
            (&"ж".repeat(64), false),
            // Or it is the key itself, of 64 digits.
            (&key, true),
            (&key[1..], true),
            (&key.replace('0', "z"), false),
            ("", false),
        ] {
            assert_eq!(is_valid_password(password), valid, "{password}");
        }
    }

    #[test]
    fn a_plan_uses_what_there_is() {
        let saved = Some("Casa 5G");
        let typed = Some("girasoles");
        for security in [Wpa, Wpa2, Wpa3] {
            assert_eq!(plan(security, saved, None), Ok(Plan::UseSaved("Casa 5G")));
            assert_eq!(plan(security, saved, typed), Ok(Plan::Write(saved)));
            assert_eq!(plan(security, None, typed), Ok(Plan::Write(None)));
            assert_eq!(plan(security, None, None), Err("password-required".into()));
            for profile in [saved, None] {
                let problem = plan(security, profile, Some("corta"));
                assert_eq!(problem, Err("password-length".into()));
            }
        }
        // Kiri can't write a profile for these, but Windows may have one.
        for security in [Wep, Owe, Enterprise, Other] {
            assert_eq!(plan(security, saved, None), Ok(Plan::UseSaved("Casa 5G")));
            for password in [None, typed] {
                let problem = plan(security, None, password);
                assert_eq!(problem, Err("unsupported".into()));
            }
        }
        assert_eq!(plan(Open, None, None), Ok(Plan::Write(None)));
        assert_eq!(plan(Open, None, typed), Err("unsupported".into()));
    }

    #[test]
    fn the_reasons_of_the_security_are_together() {
        let blamed: Vec<u32> = [0, 0x3_FFFF, 0x4_0000, 0x4_8003, 0x4_FFFF, 0x5_0000]
            .into_iter()
            .filter(|reason| is_security_failure(*reason))
            .collect();
        assert_eq!(blamed, [0x4_0000, 0x4_8003, 0x4_FFFF]);
    }

    /// The text of the first element with this name.
    fn element<'a>(xml: &'a str, name: &str) -> Option<&'a str> {
        let (_, rest) = xml.split_once(&format!("<{name}>"))?;
        Some(rest.split_once(&format!("</{name}>"))?.0)
    }

    #[test]
    fn a_profile_can_have_any_text() {
        let xml = Profile {
            name: "\"Tom's\" > <b>",
            ssid: &Ssid::from("Bö&"),
            security: Wpa2,
            tkip: false,
            password: Some("1 < 2 && 'x'"),
        }
        .to_xml();
        assert_eq!(
            element(&xml, "name"),
            Some("&quot;Tom&apos;s&quot; &gt; &lt;b&gt;")
        );
        assert_eq!(
            element(&xml, "SSID"),
            Some("<hex>42C3B626</hex><name>Bö&amp;</name>")
        );
        assert_eq!(
            element(&xml, "keyMaterial"),
            Some("1 &lt; 2 &amp;&amp; &apos;x&apos;")
        );
    }

    #[test]
    fn a_profile_says_how_the_network_is_protected() {
        let key = "5e".repeat(32);
        for (security, tkip, password, expected) in [
            (Open, false, None, ["open", "none", ""]),
            (
                Wpa,
                true,
                Some("girasoles"),
                ["WPAPSK", "TKIP", "passPhrase"],
            ),
            (
                Wpa,
                false,
                Some("girasoles"),
                ["WPAPSK", "AES", "passPhrase"],
            ),
            (Wpa2, true, Some(&key), ["WPA2PSK", "TKIP", "networkKey"]),
            (
                Wpa2,
                false,
                Some("girasoles"),
                ["WPA2PSK", "AES", "passPhrase"],
            ),
            // It never uses the old cipher.
            (
                Wpa3,
                true,
                Some("girasoles"),
                ["WPA3SAE", "AES", "passPhrase"],
            ),
        ] {
            let xml = Profile {
                name: "Oficina",
                ssid: &Ssid::from("Oficina"),
                security,
                tkip,
                password,
            }
            .to_xml();
            let found = ["authentication", "encryption", "keyType"]
                .map(|name| element(&xml, name).unwrap_or_default());
            assert_eq!(found, expected, "{security:?}");
            assert_eq!(xml.contains("<transitionMode "), security == Wpa3);
            assert_eq!(xml.contains("<sharedKey>"), password.is_some());
        }
    }
}
