//! "Ctrl+Alt+N" <-> Windows hotkey codes.
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{MOD_ALT, MOD_CONTROL, MOD_SHIFT};

/// (modifiers, virtual key)
pub fn parse(s: &str) -> Option<(u32, u32)> {
    let mut mods = 0;
    let mut vk = None;
    for part in s.split('+').map(str::trim) {
        match part {
            "Ctrl" => mods |= MOD_CONTROL,
            "Alt" => mods |= MOD_ALT,
            "Shift" => mods |= MOD_SHIFT,
            k if vk.is_none() => vk = Some(key_code(k)?),
            _ => return None,
        }
    }
    Some((mods, vk?))
}

/// Codes for the key names egui uses.
pub fn key_code(k: &str) -> Option<u32> {
    let b = k.as_bytes();
    if b.len() == 1 && (b[0].is_ascii_uppercase() || b[0].is_ascii_digit()) {
        return Some(b[0] as u32);
    }
    if let Some(n) = k.strip_prefix('F').and_then(|n| n.parse::<u32>().ok()) {
        return (1..=24).contains(&n).then_some(0x6F + n);
    }
    Some(match k {
        "Space" => 0x20,
        "PageUp" => 0x21,
        "PageDown" => 0x22,
        "End" => 0x23,
        "Home" => 0x24,
        "Left" => 0x25,
        "Up" => 0x26,
        "Right" => 0x27,
        "Down" => 0x28,
        "Insert" => 0x2D,
        "Tab" => 0x09,
        "Semicolon" => 0xBA,
        "Equals" => 0xBB,
        "Comma" => 0xBC,
        "Minus" => 0xBD,
        "Period" => 0xBE,
        "Slash" => 0xBF,
        "Backtick" => 0xC0,
        "OpenBracket" => 0xDB,
        "Backslash" => 0xDC,
        "CloseBracket" => 0xDD,
        "Quote" => 0xDE,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses() {
        assert_eq!(parse("Ctrl+Alt+N"), Some((MOD_CONTROL | MOD_ALT, 'N' as u32)));
        assert_eq!(parse("F5"), Some((0, 0x74)));
        assert_eq!(parse("Ctrl+Shift+PageUp"), Some((MOD_CONTROL | MOD_SHIFT, 0x21)));
        assert_eq!(parse("Ctrl+Alt"), None);
        assert_eq!(parse("A+B"), None);
        assert_eq!(parse(""), None);
    }

    #[test]
    fn defaults_are_valid_and_distinct() {
        let keys: Vec<_> = crate::model::ACTIONS.iter().map(|a| a.2).filter(|k| !k.is_empty()).collect();
        let set: std::collections::HashSet<_> = keys.iter().map(|k| parse(k).unwrap()).collect();
        assert_eq!(set.len(), keys.len());
    }
}
