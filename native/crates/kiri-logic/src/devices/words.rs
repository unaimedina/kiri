//! A device name as words, to recognize products by whole words and model numbers.

/// A run of letters and digits, split like `Buds2` or `215BT`: letters, number, the rest.
#[derive(Debug)]
struct Word {
    letters: String,
    number: Option<u32>,
    tail: String,
    /// Written right after the word before it with a hyphen, as in `WI-C100`.
    hyphenated: bool,
}

impl Word {
    fn new(text: &str, hyphenated: bool) -> Self {
        let text = text.to_lowercase();
        let (letters, rest) = split_where(&text, |c| c.is_ascii_digit());
        let (digits, tail) = split_where(rest, |c| !c.is_ascii_digit());
        Self {
            letters: letters.to_owned(),
            number: digits.parse().ok(),
            tail: tail.to_owned(),
            hyphenated,
        }
    }
}

fn split_where(text: &str, stop: impl Fn(char) -> bool) -> (&str, &str) {
    text.split_at(text.find(stop).unwrap_or(text.len()))
}

/// The words of a name. Searches take lower case text and ignore a model number glued to a
/// word, so `buds` finds `Buds2`.
pub(super) struct Words(Vec<Word>);

impl Words {
    pub fn of(name: &str) -> Self {
        let mut words = Vec::new();
        let mut rest = name;
        while let Some(start) = rest.find(char::is_alphanumeric) {
            let separator = &rest[..start];
            let (word, after) = split_where(&rest[start..], |c| !c.is_alphanumeric());
            words.push(Word::new(word, separator == "-" && !words.is_empty()));
            rest = after;
        }
        Self(words)
    }

    pub fn has(&self, word: &str) -> bool {
        self.0.iter().any(|w| w.letters == word)
    }

    pub fn has_any(&self, words: &[&str]) -> bool {
        words.iter().any(|word| self.has(word))
    }

    /// The words one after another, or glued into one: `sound bar` finds `Soundbar` too.
    pub fn has_phrase(&self, phrase: &str) -> bool {
        let parts: Vec<&str> = phrase.split(' ').collect();
        self.has(&parts.concat())
            || self
                .0
                .windows(parts.len())
                .any(|run| run.iter().zip(&parts).all(|(w, part)| w.letters == *part))
    }

    /// The model number of a family and what is glued behind it: `Tune 215BT` and `Tune215 BT`
    /// give 215 and `bt`.
    pub fn model(&self, family: &str) -> Option<(u32, &str)> {
        let mut words = self.0.iter().skip_while(|w| w.letters != family);
        let mut word = words.next()?;
        if word.number.is_none() {
            word = words.next().filter(|w| w.letters.is_empty())?;
        }
        let tail = match word.tail.as_str() {
            "" => words.next().map_or("", |w| w.letters.as_str()),
            tail => tail,
        };
        Some((word.number?, tail))
    }

    /// A model code such as `WI-C100`: the prefix, a hyphen, then letters and a number.
    pub fn has_code(&self, prefix: &str) -> bool {
        self.0.windows(2).any(|pair| {
            pair[0].letters == prefix
                && pair[0].number.is_none()
                && pair[1].hyphenated
                && pair[1].number.is_some()
        })
    }

    /// A word that ends in `suffix` after a number, such as `225TWS`.
    pub fn has_tail(&self, suffix: &str) -> bool {
        self.0.iter().any(|w| w.tail == suffix)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_word_is_whole_and_loses_its_number() {
        let words = Words::of("Marta’s Pixel_Buds3a PRO");
        for word in ["marta", "s", "pixel", "buds", "pro"] {
            assert!(words.has(word), "{word}");
        }
        for word in ["mart", "bud", "buds3a", "PRO", "3", ""] {
            assert!(!words.has(word), "{word}");
        }
        assert!(words.has_any(&["max", "pixel"]) && !words.has_any(&["max", "pix"]));
        assert!(!Words::of("- ()").has(""));
    }

    #[test]
    fn a_phrase_can_be_glued() {
        for (name, found) in [
            ("My party box", true),
            ("PartyBox310", true),
            ("PARTY-BOX", true),
            ("Party in a box", false),
            ("Box party", false),
            ("Party", false),
        ] {
            assert_eq!(Words::of(name).has_phrase("party box"), found, "{name}");
        }
    }

    #[test]
    fn a_model_is_the_number_of_its_family() {
        for (name, model) in [
            ("JBL Vibe 200TWS", Some((200, "tws"))),
            ("Vibe200 TWS", Some((200, "tws"))),
            ("Vibe-31", Some((31, ""))),
            ("Vibe 100 Beam", Some((100, "beam"))),
            // Another word is in between.
            ("Vibe Beam 2", None),
            ("Vibe", None),
            ("200", None),
        ] {
            assert_eq!(Words::of(name).model("vibe"), model, "{name}");
        }
    }

    #[test]
    fn a_code_has_a_hyphen_and_a_number() {
        for (name, found) in [
            ("MW-D85", true),
            ("Acme mw-900", true),
            ("MW 900", false),
            ("MW-Pro 900", false),
            ("MW2-D85", false),
            ("XMW-D85", false),
        ] {
            assert_eq!(Words::of(name).has_code("mw"), found, "{name}");
        }
    }

    #[test]
    fn a_tail_comes_after_a_number() {
        assert!(Words::of("Endurance 131NC").has_tail("nc"));
        for name in ["Endurance NC", "Endurance 131 NC", "131NCX"] {
            assert!(!Words::of(name).has_tail("nc"), "{name}");
        }
    }
}
