//! A text to translate: its key in `src/i18n/locales/*.json` and its `{{name}}` arguments. The
//! logic returns these, and the app renders them in the current language.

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

    /// The text, with `lookup` giving the template of a key. An unknown key shows as itself.
    pub fn render(&self, lookup: &dyn Fn(&str) -> Option<String>) -> String {
        let template = lookup(self.key).unwrap_or_else(|| self.key.to_owned());
        let mut text = String::with_capacity(template.len());
        let mut rest = template.as_str();
        // In one pass, so that braces inside a value stay as they are.
        while let Some((before, after)) = rest.split_once("{{") {
            text.push_str(before);
            let value = after
                .split_once("}}")
                .and_then(|(name, end)| Some((self.value(name.trim(), lookup)?, end)));
            match value {
                Some((value, end)) => {
                    text.push_str(&value);
                    rest = end;
                }
                None => {
                    text.push_str("{{");
                    rest = after;
                }
            }
        }
        text.push_str(rest);
        text
    }

    fn value(&self, name: &str, lookup: &dyn Fn(&str) -> Option<String>) -> Option<String> {
        let (_, value) = self.args.iter().find(|(arg, _)| *arg == name)?;
        Some(match value {
            Arg::Text(text) => text.clone(),
            Arg::Number(number) => js::num(*number),
            Arg::Message(message) => message.render(lookup),
        })
    }

    /// See [`english`].
    #[cfg(test)]
    pub(crate) fn english(&self) -> String {
        english(self)
    }
}

/// The message with the texts of the real catalog. Tests that compare it notice a key that is
/// missing there: it comes out as the key.
#[cfg(test)]
pub(crate) fn english(message: &Message) -> String {
    use serde_json::Value;
    use std::sync::LazyLock;
    static CATALOG: LazyLock<Value> = LazyLock::new(|| {
        serde_json::from_str(include_str!("../../../../src/i18n/locales/en.json"))
            .expect("en.json is valid")
    });
    message.render(&|key| {
        let text = key
            .split('.')
            .try_fold(&*CATALOG, |level, part| level.get(part))?;
        text.as_str().map(str::to_owned)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nested_messages_use_the_same_language() {
        let inner = Message::new("time").num("minutes", 25.0);
        let outer = Message::new("left")
            .arg("time", Arg::Message(Box::new(inner)))
            .num("percent", 7.5);
        let text = outer.render(&|key| {
            let template = match key {
                "left" => "Quedan {{time}} ({{ percent }} %)",
                "time" => "{{minutes}} min",
                _ => return None,
            };
            Some(template.to_owned())
        });
        assert_eq!(text, "Quedan 25 min (7.5 %)");
        assert_eq!(outer.render(&|_| None), "left");
    }

    #[test]
    fn braces_that_are_no_argument_stay() {
        let message = Message::new("k").text("a", "{{b}}").text("b", "x");
        let render = |template: &str| message.render(&|_| Some(template.to_owned()));
        assert_eq!(render("{{a}} {{b}} {{c}} {{"), "{{b}} x {{c}} {{");
    }

    #[test]
    fn english_comes_from_the_catalog() {
        let row = Message::new("ui.dock.trayMenuValue1").num("value1", 2.0);
        assert_eq!(row.english(), "Tray menu 2");
        assert_eq!(Message::new("ui.dock").english(), "ui.dock");
        assert_eq!(Message::new("no.such.key").english(), "no.such.key");
    }
}
