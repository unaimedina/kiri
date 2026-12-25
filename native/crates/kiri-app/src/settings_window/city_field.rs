//! The weather city field: suggestions while typing, and what picking or clearing one saves.
use std::time::Duration;

use rune::Tx;

use super::{city, set};
use crate::i18n;
use crate::state::Shell;

/// The search waits for a pause in the typing.
const PAUSE: Duration = Duration::from_millis(300);

const LATITUDE: &str = "kiri-weather-lat";
const LONGITUDE: &str = "kiri-weather-lon";
const CITY: &str = "kiri-weather-city";

/// A search the field is waiting for; typing, picking, clearing or closing the window voids it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Ticket {
    session: u64,
    generation: u64,
}

impl Ticket {
    /// Voids the search before and starts a new wait.
    fn next(s: &mut Shell) -> Self {
        s.settings_win.city_generation += 1;
        Self::current(s)
    }

    fn current(s: &Shell) -> Self {
        Self {
            session: s.settings_win.session,
            generation: s.settings_win.city_generation,
        }
    }
}

/// The text of the field changed.
pub(super) fn on_city_input(s: &mut Shell, _: &mut Tx) {
    let ticket = Ticket::next(s);
    let query = s.settings_win.city.text.trim().to_string();
    if query.chars().count() < city::MIN_QUERY {
        show_results(s, Vec::new());
        return;
    }
    crate::overlay::after(PAUSE, move |s, _| {
        if Ticket::current(s) == ticket {
            search(query, ticket);
        }
    });
}

fn search(query: String, ticket: Ticket) {
    let language = i18n::locale();
    crate::app::spawn(
        "city-search",
        move || city::search(&query, language),
        move |s, result, _| found(s, ticket, result),
    );
}

fn found(s: &mut Shell, ticket: Ticket, result: Result<Vec<city::City>, String>) {
    if Ticket::current(s) != ticket {
        return;
    }
    let cities = result.unwrap_or_else(|e| {
        eprintln!("kiri: city search: {e}");
        Vec::new()
    });
    show_results(s, cities);
}

fn show_results(s: &mut Shell, cities: Vec<city::City>) {
    let w = &mut s.settings_win;
    w.city_dropdown = !cities.is_empty();
    w.city_results = cities;
}

/// Puts `name` in the field as the saved city, and ends the search.
fn settle(s: &mut Shell, name: &str) {
    Ticket::next(s);
    show_results(s, Vec::new());
    let w = &mut s.settings_win;
    w.city.replace_text(name.to_string());
    // Before the setting changes, so its event is not taken for a change from outside.
    w.city_stored = name.to_string();
}

/// Takes one of the suggestions. The name goes last: with it the place is complete.
pub(super) fn select_city(s: &mut Shell, city: city::City) {
    settle(s, &city.name);
    set(s, LATITUDE, Some(&city.latitude.to_string()));
    set(s, LONGITUDE, Some(&city.longitude.to_string()));
    set(s, CITY, Some(&city.name));
}

/// Forgets the city; the weather finds the place by the IP address again.
pub(super) fn clear_city(s: &mut Shell, _: &mut Tx) {
    settle(s, "");
    for key in [LATITUDE, LONGITUDE, CITY] {
        set(s, key, None);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::Settings;

    fn town(name: &str) -> city::City {
        city::City {
            name: name.into(),
            country: "Nowhere".into(),
            latitude: 0.00001,
            longitude: -3.5,
        }
    }

    fn typing(s: &mut Shell, text: &str) -> Ticket {
        s.settings_win.city.replace_text(text.to_string());
        on_city_input(s, &mut Tx::default());
        Ticket::current(s)
    }

    #[test]
    fn only_the_answer_to_the_last_text_shows() {
        let mut s = Shell::new(Settings::default(), None);
        let first = typing(&mut s, "Vill");
        let last = typing(&mut s, "Villa");
        found(&mut s, first, Ok(vec![town("Ville")]));
        assert!(!s.settings_win.city_dropdown);
        found(&mut s, last, Ok(vec![town("Villa")]));
        assert!(s.settings_win.city_dropdown);
        found(&mut s, last, Err("offline".into()));
        assert!(!s.settings_win.city_dropdown && s.settings_win.city_results.is_empty());

        let last = typing(&mut s, "Villa");
        s.settings_win.session += 1;
        found(&mut s, last, Ok(vec![town("Villa")]));
        assert!(!s.settings_win.city_dropdown, "another window");
    }

    #[test]
    fn a_short_text_closes_the_list_at_once() {
        let mut s = Shell::new(Settings::default(), None);
        let search = typing(&mut s, "Villa");
        found(&mut s, search, Ok(vec![town("Villa")]));
        typing(&mut s, "  V ");
        assert!(!s.settings_win.city_dropdown);
        found(&mut s, search, Ok(vec![town("Villa")]));
        assert!(!s.settings_win.city_dropdown);
    }

    #[test]
    fn picking_and_clearing_save_the_place() {
        let mut s = Shell::new(Settings::default(), None);
        let search = typing(&mut s, "vil");
        select_city(&mut s, town("Villa"));
        found(&mut s, search, Ok(vec![town("Ville")]));
        let w = &s.settings_win;
        assert!(!w.city_dropdown);
        assert_eq!(
            (w.city.text.as_str(), w.city_stored.as_str()),
            ("Villa", "Villa")
        );
        assert_eq!(s.settings.raw(LATITUDE), Some("0.00001"));
        assert_eq!(s.settings.raw(LONGITUDE), Some("-3.5"));
        assert_eq!(s.settings.raw(CITY), Some("Villa"));

        clear_city(&mut s, &mut Tx::default());
        assert!(s.settings_win.city.text.is_empty());
        for key in [LATITUDE, LONGITUDE, CITY] {
            assert_eq!(s.settings.raw(key), None);
        }
    }
}
