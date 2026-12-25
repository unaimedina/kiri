//! The user's Windows accent colour, as `#rrggbb`.

use windows::core::BOOL;
use windows::Win32::Graphics::Dwm::DwmGetColorizationColor;
use windows::Win32::System::Registry::HKEY_CURRENT_USER;

use crate::reg;

type Rgb = [u8; 3];

/// The accent colour from Explorer's palette, else DWM's accent, else the blended window
/// colour DWM paints with. Cheap enough for a window procedure.
pub fn system_accent_color() -> Result<String, String> {
    explorer_palette()
        .or_else(dwm_accent)
        .or_else(dwm_colorization)
        .map(hex)
        .ok_or_else(|| "Failed to query colorization color".to_owned())
}

fn explorer_palette() -> Option<Rgb> {
    const KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\Accent";
    from_palette(&reg::binary::<32>(HKEY_CURRENT_USER, KEY, "AccentPalette")?)
}

fn dwm_accent() -> Option<Rgb> {
    const KEY: &str = r"Software\Microsoft\Windows\DWM";
    reg::dword(HKEY_CURRENT_USER, KEY, "AccentColor").map(from_abgr)
}

fn dwm_colorization() -> Option<Rgb> {
    let (mut color, mut opaque) = (0, BOOL(0));
    // SAFETY: both out parameters are valid for the call.
    unsafe { DwmGetColorizationColor(&mut color, &mut opaque) }.ok()?;
    Some(from_argb(color))
}

/// The palette holds eight RGBx shades; the fourth is the accent itself.
fn from_palette(palette: &[u8]) -> Option<Rgb> {
    palette.get(12..15)?.try_into().ok()
}

fn from_abgr(color: u32) -> Rgb {
    let [r, g, b, _] = color.to_le_bytes();
    [r, g, b]
}

fn from_argb(color: u32) -> Rgb {
    let [_, r, g, b] = color.to_be_bytes();
    [r, g, b]
}

fn hex([r, g, b]: Rgb) -> String {
    format!("#{r:02x}{g:02x}{b:02x}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_palette_needs_its_fourth_shade() {
        let mut palette = [0xee; 32];
        palette[12..15].copy_from_slice(&[0x00, 0x78, 0xd4]);
        assert_eq!(from_palette(&palette).map(hex).unwrap(), "#0078d4");
        assert!(from_palette(&palette[..15]).is_some());
        assert_eq!(from_palette(&palette[..14]), None);
    }

    #[test]
    fn each_dword_has_its_own_channel_order() {
        assert_eq!(hex(from_abgr(0xffd4_7800)), "#0078d4");
        assert_eq!(hex(from_argb(0xc400_78d4)), "#0078d4");
    }

    #[test]
    fn small_channels_keep_their_leading_zero() {
        assert_eq!(hex([1, 2, 3]), "#010203");
    }
}
