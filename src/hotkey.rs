//! Parsing and formatting of global hotkey specs such as `"Ctrl+Alt+P"`.

pub const MOD_ALT: u32 = 0x0001;
pub const MOD_CONTROL: u32 = 0x0002;
pub const MOD_SHIFT: u32 = 0x0004;
pub const MOD_WIN: u32 = 0x0008;

/// A validated global hotkey: Win32 modifier flags, a virtual-key code and a
/// canonical display label (e.g. `Ctrl+Alt+P`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hotkey {
    pub modifiers: u32,
    pub vk: u32,
    pub label: String,
}

impl Hotkey {
    /// The out-of-the-box trigger: `Ctrl+Alt+P` (P for Power).
    pub fn default_power_menu() -> Hotkey {
        Hotkey::parse(DEFAULT_SPEC).expect("default hotkey spec must be valid")
    }

    pub fn parse(spec: &str) -> Result<Hotkey, String> {
        let mut modifiers = 0u32;
        let mut key: Option<(u32, String)> = None;

        for raw in spec.split('+') {
            let tok = raw.trim();
            if tok.is_empty() {
                return Err(format!("empty token in hotkey {spec:?}"));
            }
            let low = tok.to_ascii_lowercase();
            let modifier = match low.as_str() {
                "ctrl" | "control" => Some(MOD_CONTROL),
                "alt" | "option" | "opt" => Some(MOD_ALT),
                "shift" => Some(MOD_SHIFT),
                "win" | "windows" | "super" | "cmd" | "meta" => Some(MOD_WIN),
                _ => None,
            };
            if let Some(bit) = modifier {
                modifiers |= bit;
                continue;
            }
            if key.is_some() {
                return Err(format!("more than one key in hotkey {spec:?}"));
            }
            key = Some(parse_key(tok)?);
        }

        let (vk, key_label) =
            key.ok_or_else(|| format!("hotkey {spec:?} has no key (try Ctrl+Alt+P)"))?;
        if modifiers == 0 {
            return Err(format!(
                "hotkey {spec:?} needs at least one modifier (Ctrl, Alt, Shift or Win)"
            ));
        }

        let mut parts: Vec<&str> = Vec::new();
        if modifiers & MOD_CONTROL != 0 {
            parts.push("Ctrl");
        }
        if modifiers & MOD_ALT != 0 {
            parts.push("Alt");
        }
        if modifiers & MOD_SHIFT != 0 {
            parts.push("Shift");
        }
        if modifiers & MOD_WIN != 0 {
            parts.push("Win");
        }

        Ok(Hotkey {
            modifiers,
            vk,
            label: format!("{}+{}", parts.join("+"), key_label),
        })
    }
}

pub const DEFAULT_SPEC: &str = "Ctrl+Alt+P";

fn parse_key(tok: &str) -> Result<(u32, String), String> {
    let mut chars = tok.chars();
    if let (Some(c), None) = (chars.next(), chars.next()) {
        if c.is_ascii_alphanumeric() {
            let upper = c.to_ascii_uppercase();
            return Ok((upper as u32, upper.to_string()));
        }
    }

    let low = tok.to_ascii_lowercase();
    if let Some(rest) = low.strip_prefix('f') {
        if let Ok(n) = rest.parse::<u32>() {
            if (1..=24).contains(&n) {
                return Ok((0x70 + n - 1, format!("F{n}")));
            }
        }
    }

    let (vk, label) = match low.as_str() {
        "space" => (0x20, "Space"),
        "tab" => (0x09, "Tab"),
        "enter" | "return" => (0x0D, "Enter"),
        "esc" | "escape" => (0x1B, "Esc"),
        "backspace" => (0x08, "Backspace"),
        "insert" | "ins" => (0x2D, "Insert"),
        "delete" | "del" => (0x2E, "Delete"),
        "home" => (0x24, "Home"),
        "end" => (0x23, "End"),
        "pageup" | "pgup" => (0x21, "PageUp"),
        "pagedown" | "pgdn" => (0x22, "PageDown"),
        "pause" => (0x13, "Pause"),
        "printscreen" | "prtsc" => (0x2C, "PrintScreen"),
        "left" => (0x25, "Left"),
        "up" => (0x26, "Up"),
        "right" => (0x27, "Right"),
        "down" => (0x28, "Down"),
        _ => return Err(format!("unknown key {tok:?}")),
    };
    Ok((vk, label.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_is_ctrl_alt_p() {
        let hk = Hotkey::default_power_menu();
        assert_eq!(hk.modifiers, MOD_CONTROL | MOD_ALT);
        assert_eq!(hk.vk, 'P' as u32);
        assert_eq!(hk.label, "Ctrl+Alt+P");
    }

    #[test]
    fn order_and_case_do_not_matter() {
        let a = Hotkey::parse("alt + ctrl + q").unwrap();
        let b = Hotkey::parse("CTRL+ALT+Q").unwrap();
        assert_eq!(a, b);
        assert_eq!(a.label, "Ctrl+Alt+Q");
    }

    #[test]
    fn canonical_modifier_order() {
        let hk = Hotkey::parse("shift+win+alt+ctrl+f5").unwrap();
        assert_eq!(hk.label, "Ctrl+Alt+Shift+Win+F5");
        assert_eq!(hk.vk, 0x74);
        assert_eq!(
            hk.modifiers,
            MOD_CONTROL | MOD_ALT | MOD_SHIFT | MOD_WIN
        );
    }

    #[test]
    fn named_keys_and_digits() {
        assert_eq!(Hotkey::parse("Ctrl+Shift+Space").unwrap().vk, 0x20);
        assert_eq!(Hotkey::parse("Win+alt+7").unwrap().vk, '7' as u32);
        let f12 = Hotkey::parse("Ctrl+F12").unwrap();
        assert_eq!(f12.vk, 0x7B);
        assert_eq!(f12.label, "Ctrl+F12");
    }

    #[test]
    fn rejects_bad_specs() {
        assert!(Hotkey::parse("").is_err());
        assert!(Hotkey::parse("P").is_err(), "needs a modifier");
        assert!(Hotkey::parse("Ctrl+Alt").is_err(), "needs a key");
        assert!(Hotkey::parse("Ctrl+Alt+P+Q").is_err(), "one key only");
        assert!(Hotkey::parse("Ctrl+Alt+Foo").is_err());
        assert!(Hotkey::parse("Ctrl+F25").is_err());
        assert!(Hotkey::parse("Ctrl++P").is_err());
    }
}
