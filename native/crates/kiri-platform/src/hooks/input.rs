//! Keys that Kiri types itself.

use windows::Win32::UI::Input::KeyboardAndMouse::{
    SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYBD_EVENT_FLAGS,
    KEYEVENTF_EXTENDEDKEY, KEYEVENTF_KEYUP, VIRTUAL_KEY,
};

use crate::win_key::InjectedKey;

fn event(key: InjectedKey) -> INPUT {
    let mut flags = KEYBD_EVENT_FLAGS::default();
    if key.extended {
        flags |= KEYEVENTF_EXTENDEDKEY;
    }
    if key.up {
        flags |= KEYEVENTF_KEYUP;
    }
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: VIRTUAL_KEY(key.vk),
                wScan: key.scan,
                dwFlags: flags,
                ..Default::default()
            },
        },
    }
}

/// Sends input in one call, so that nothing gets in between. Whether it arrived can't be known:
/// Windows drops input meant for an elevated window without telling.
pub(crate) fn send(inputs: &[INPUT]) {
    // SAFETY: the size is the one of the elements of the slice.
    unsafe { SendInput(inputs, size_of::<INPUT>() as i32) };
}

pub(super) fn send_keys(keys: &[InjectedKey]) {
    let inputs: Vec<INPUT> = keys.iter().copied().map(event).collect();
    send(&inputs);
}

/// Presses and releases a key.
pub(crate) fn tap(vk: u16) {
    let key = |up| InjectedKey {
        vk,
        scan: 0,
        extended: false,
        up,
    };
    send_keys(&[key(false), key(true)]);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_keep_their_scan_code_and_flags() {
        let sent = event(InjectedKey {
            vk: 0x5B,
            scan: 0x15B,
            extended: true,
            up: true,
        });
        // SAFETY: `event` fills the keyboard member.
        let key = unsafe { sent.Anonymous.ki };
        assert_eq!(sent.r#type, INPUT_KEYBOARD);
        assert_eq!((key.wVk.0, key.wScan), (0x5B, 0x15B));
        assert_eq!(key.dwFlags, KEYEVENTF_EXTENDEDKEY | KEYEVENTF_KEYUP);
    }
}
