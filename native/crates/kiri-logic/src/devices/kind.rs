//! The kinds of device Kiri has a drawing for.

/// Declares the kinds once, so that the list, the ids and the drawings can't disagree.
macro_rules! kinds {
    ($($variant:ident = $id:literal,)+) => {
        /// A kind of device, named after its drawing.
        #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub enum DeviceArtKey {
            $($variant,)+
        }

        impl DeviceArtKey {
            pub const ALL: [Self; [$($id),+].len()] = [$(Self::$variant),+];

            /// The id. Those of audio devices are saved in the settings: never change them.
            pub fn as_str(self) -> &'static str {
                match self {
                    $(Self::$variant => $id,)+
                }
            }

            /// The drawing's file: shapes only, the colours come from the palette.
            pub(super) fn source(self) -> &'static str {
                match self {
                    $(Self::$variant => include_str!(concat!("art/", $id, ".svg")),)+
                }
            }
        }
    };
}

kinds! {
    StemBuds = "stem-buds",
    RoundBuds = "round-buds",
    Headphones = "headphones",
    Neckband = "neckband",
    Speaker = "speaker",
    HeadphonesWired = "headphones-wired",
    EarbudsUsbc = "earbuds-usbc",
    EarbudsJack = "earbuds-jack",
    Microphone = "microphone",
    Phone = "phone",
    Controller = "controller",
    Watch = "watch",
    Mouse = "mouse",
    Keyboard = "keyboard",
    Device = "device",
    FlashDrive = "flash-drive",
    Ssd = "ssd",
    Webcam = "webcam",
    SdCard = "sd-card",
}

impl DeviceArtKey {
    pub fn parse(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.as_str() == id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_are_unique_and_read_back() {
        for kind in DeviceArtKey::ALL {
            assert_eq!(DeviceArtKey::parse(kind.as_str()), Some(kind));
        }
        for unknown in ["", "hub", "Headphones", "headphones "] {
            assert_eq!(DeviceArtKey::parse(unknown), None, "{unknown:?}");
        }
    }
}
