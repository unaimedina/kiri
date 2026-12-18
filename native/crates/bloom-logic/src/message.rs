//! A localizable message: an i18next key from `src/i18n/locales/*.json` and
//! its `{{name}}` arguments. Logic returns these instead of English text so
//! the UI can render them through its catalog; [`Message::english`] renders
//! the English source text for the keys this crate produces (and for tests).

use crate::js;

#[derive(Debug, Clone, PartialEq)]
pub enum Arg {
    Text(String),
    Number(f64),
    /// A nested message rendered first, such as a formatted duration.
    Message(Box<Message>),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Message {
    pub key: &'static str,
    pub args: Vec<(&'static str, Arg)>,
}

impl Message {
    pub fn new(key: &'static str) -> Self {
        Self {
            key,
            args: Vec::new(),
        }
    }

    pub fn arg(mut self, name: &'static str, value: Arg) -> Self {
        self.args.push((name, value));
        self
    }

    pub fn num(self, name: &'static str, value: f64) -> Self {
        self.arg(name, Arg::Number(value))
    }

    pub fn text(self, name: &'static str, value: impl Into<String>) -> Self {
        self.arg(name, Arg::Text(value.into()))
    }

    /// Renders through `lookup` (key to template), falling back to the
    /// built-in English template, then to the key itself.
    pub fn render(&self, lookup: &dyn Fn(&str) -> Option<String>) -> String {
        let template = lookup(self.key)
            .or_else(|| english_template(self.key).map(str::to_owned))
            .unwrap_or_else(|| self.key.to_owned());
        let mut out = template;
        for (name, value) in &self.args {
            let rendered = match value {
                Arg::Text(text) => text.clone(),
                Arg::Number(n) => js::num(*n),
                Arg::Message(message) => message.render(lookup),
            };
            out = out.replace(&format!("{{{{{name}}}}}"), &rendered);
        }
        out
    }

    pub fn english(&self) -> String {
        self.render(&|_| None)
    }
}

/// English source text for every key this crate emits (from `en.json`).
pub fn english_template(key: &str) -> Option<&'static str> {
    Some(match key {
        "ui.batteryTooltip.restMin" => "{{rest}} min",
        "ui.batteryTooltip.hoursHr" => "{{hours}} hr",
        "ui.batteryTooltip.hoursHrRestMin" => "{{hours}} hr {{rest}} min",
        "ui.batteryTooltip.fullyChargedPercent" => "Fully charged ({{percent}}%)",
        "ui.batteryTooltip.value1PercentRemaining" => "{{value1}} ({{percent}}%) remaining",
        "ui.batteryTooltip.percentRemaining" => "{{percent}}% remaining",
        "ui.batteryTooltip.aboutValue1UntilFull" => "About {{value1}} until full",
        "ui.batteryTooltip.powerModeValue1" => "Power mode: {{value1}}",
        "ui.batteryTooltip.energySaverIsOn" => "Energy saver is on",
        "ui.batteryTooltip.batteryHealthValue1OfOriginalCapacity" => {
            "Battery health: {{value1}}% of original capacity"
        }
        "battery.pluggedCharging" => "{{percent}}% available (plugged in, charging)",
        "battery.pluggedNotCharging" => "{{percent}}% available (plugged in, not charging)",
        "ui.connectedDevices.needsCharging" => "Needs charging",
        "ui.connectedDevices.thisPc" => "This PC",
        "ui.connectedDevices.audio" => "Audio",
        "ui.connectedDevices.phoneWatch" => "Phone & watch",
        "ui.connectedDevices.accessories" => "Accessories",
        "ui.connectedDevices.drivesCameras" => "Drives & cameras",
        "ui.connectedDevices.other" => "Other",
        "ui.deviceLooks.headphones" => "Headphones",
        "ui.deviceLooks.earbuds" => "Earbuds",
        "ui.deviceLooks.stemBuds" => "Stem buds",
        "ui.deviceLooks.neckband" => "Neckband",
        "ui.deviceLooks.speaker" => "Speaker",
        "ui.deviceLooks.earbudsUsbC" => "Earbuds (USB-C)",
        "ui.deviceLooks.earbuds35Mm" => "Earbuds (3.5 mm)",
        "ui.deviceLooks.microphone" => "Microphone",
        "ui.dockExtras.desktop" => "Desktop",
        "ui.dockExtras.downloads" => "Downloads",
        "ui.dockExtras.documents" => "Documents",
        "ui.dockExtras.pictures" => "Pictures",
        "ui.dockExtras.music" => "Music",
        "ui.dockExtras.videos" => "Videos",
        "startMenu.lock" => "Lock",
        "startMenu.sleep" => "Sleep",
        "startMenu.signOut" => "Sign out",
        "startMenu.restart" => "Restart",
        "startMenu.shutdown" => "Shut down",
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_nested_arguments_and_catalog_overrides() {
        let inner = Message::new("ui.batteryTooltip.restMin").num("rest", 25.0);
        let outer = Message::new("ui.batteryTooltip.aboutValue1UntilFull")
            .arg("value1", Arg::Message(Box::new(inner)));
        assert_eq!(outer.english(), "About 25 min until full");
        let es = outer.render(&|key| {
            (key == "ui.batteryTooltip.aboutValue1UntilFull")
                .then(|| "Unos {{value1}} hasta completar".to_owned())
        });
        assert_eq!(es, "Unos 25 min hasta completar");
    }
}
