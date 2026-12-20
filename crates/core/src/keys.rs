//! [`Action`] のテキスト表現。CLI の引数とバックアップファイルで使う。
//!
//! 例: `left` `dpi-loop` `ctrl+shift+f13` `volume-up` `disabled` `raw:060101`

use crate::model::{Action, Click, DpiAction};
use std::fmt;
use std::str::FromStr;

/// クリック・DPI など、名前が固定の動作。GUI の選択肢にも使う。
pub const NAMED_ACTIONS: &[(&str, &str, Action)] = &[
    ("disabled", "無効", Action::Disabled),
    ("left", "左クリック", Action::Click(Click::Left)),
    ("right", "右クリック", Action::Click(Click::Right)),
    ("middle", "中クリック", Action::Click(Click::Middle)),
    ("back", "戻る", Action::Click(Click::Back)),
    ("forward", "進む", Action::Click(Click::Forward)),
    ("dpi-loop", "DPI 切替", Action::Dpi(DpiAction::Loop)),
    ("dpi-up", "DPI 上げる", Action::Dpi(DpiAction::Up)),
    ("dpi-down", "DPI 下げる", Action::Dpi(DpiAction::Down)),
    ("play-pause", "再生/一時停止", Action::Media(0xcd)),
    ("next-track", "次の曲", Action::Media(0xb5)),
    ("prev-track", "前の曲", Action::Media(0xb6)),
    ("stop", "停止", Action::Media(0xb7)),
    ("mute", "ミュート", Action::Media(0xe2)),
    ("volume-up", "音量を上げる", Action::Media(0xe9)),
    ("volume-down", "音量を下げる", Action::Media(0xea)),
];

/// HID のビット順。
const MODS: [&str; 8] = [
    "ctrl", "shift", "alt", "win", "rctrl", "rshift", "ralt", "rwin",
];

const KEYS: &[(&str, u8)] = &[
    ("enter", 0x28),
    ("esc", 0x29),
    ("backspace", 0x2a),
    ("tab", 0x2b),
    ("space", 0x2c),
    ("minus", 0x2d),
    ("equal", 0x2e),
    ("lbracket", 0x2f),
    ("rbracket", 0x30),
    ("backslash", 0x31),
    ("semicolon", 0x33),
    ("quote", 0x34),
    ("grave", 0x35),
    ("comma", 0x36),
    ("period", 0x37),
    ("slash", 0x38),
    ("capslock", 0x39),
    ("menu", 0x65),
    ("printscreen", 0x46),
    ("scrolllock", 0x47),
    ("pause", 0x48),
    ("insert", 0x49),
    ("home", 0x4a),
    ("pageup", 0x4b),
    ("delete", 0x4c),
    ("end", 0x4d),
    ("pagedown", 0x4e),
    ("arrowright", 0x4f),
    ("arrowleft", 0x50),
    ("arrowdown", 0x51),
    ("arrowup", 0x52),
];

fn key_name(key: u8) -> String {
    match key {
        0x04..=0x1d => ((b'a' + key - 0x04) as char).to_string(),
        0x1e..=0x26 => ((b'1' + key - 0x1e) as char).to_string(),
        0x27 => "0".into(),
        0x3a..=0x45 => format!("f{}", key - 0x3a + 1),
        0x68..=0x73 => format!("f{}", key - 0x68 + 13),
        _ => match KEYS.iter().find(|(_, k)| *k == key) {
            Some((name, _)) => (*name).into(),
            None => format!("0x{key:02x}"),
        },
    }
}

/// 修飾キーも含めた、HID usage の名前。
pub fn usage_name(usage: u8) -> String {
    match usage {
        0xe0..=0xe7 => MODS[usize::from(usage - 0xe0)].into(),
        _ => key_name(usage),
    }
}

fn parse_key(s: &str) -> Option<u8> {
    if let Some((_, k)) = KEYS.iter().find(|(n, _)| *n == s) {
        return Some(*k);
    }
    if let Some(hex) = s.strip_prefix("0x") {
        return u8::from_str_radix(hex, 16).ok().filter(|k| *k >= 0x04);
    }
    if let [c] = s.as_bytes() {
        return match c {
            b'a'..=b'z' => Some(c - b'a' + 0x04),
            b'1'..=b'9' => Some(c - b'1' + 0x1e),
            b'0' => Some(0x27),
            _ => None,
        };
    }
    match s.strip_prefix('f')?.parse::<u8>().ok()? {
        n @ 1..=12 => Some(0x3a + n - 1),
        n @ 13..=24 => Some(0x68 + n - 13),
        _ => None,
    }
}

impl fmt::Display for Action {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        if let Some((id, ..)) = NAMED_ACTIONS.iter().find(|(.., a)| a == self) {
            return f.write_str(id);
        }
        match *self {
            Action::Key { mods, key } => {
                let mut parts: Vec<String> = (0..8)
                    .filter(|i| mods & (1 << i) != 0)
                    .map(|i| MODS[i].to_owned())
                    .collect();
                if key != 0 {
                    parts.push(key_name(key));
                }
                f.write_str(&parts.join("+"))
            }
            Action::Media(usage) => write!(f, "media:0x{usage:04x}"),
            Action::Raw([a, b, c]) => write!(f, "raw:{a:02x}{b:02x}{c:02x}"),
            // NAMED_ACTIONS が全種類を網羅している (テストで確認)
            Action::Disabled | Action::Click(_) | Action::Dpi(_) => unreachable!(),
        }
    }
}

impl FromStr for Action {
    type Err = String;

    /// 矢印キーは `left` などのクリックと紛れないよう `arrowleft` と書く。
    fn from_str(input: &str) -> Result<Self, String> {
        let s = input.trim().to_ascii_lowercase();
        if let Some((.., action)) = NAMED_ACTIONS.iter().find(|(id, ..)| *id == s) {
            return Ok(*action);
        }
        let bad = || format!("不明な動作: {input}");
        if let Some(hex) = s.strip_prefix("media:0x") {
            return match u16::from_str_radix(hex, 16) {
                Ok(usage) if usage != 0 => Ok(Action::Media(usage)),
                _ => Err(bad()),
            };
        }
        if let Some(hex) = s.strip_prefix("raw:") {
            let v = u32::from_str_radix(hex, 16).map_err(|_| bad())?;
            if hex.len() != 6 {
                return Err(bad());
            }
            return Ok(Action::Raw([(v >> 16) as u8, (v >> 8) as u8, v as u8]));
        }
        let (mut mods, mut key) = (0u8, 0u8);
        for part in s.split('+') {
            if let Some(bit) = MODS.iter().position(|m| *m == part) {
                mods |= 1 << bit;
            } else if key == 0 {
                key = parse_key(part).ok_or_else(bad)?;
            } else {
                return Err(format!("通常キーは 1 つだけ指定できます: {input}"));
            }
        }
        Ok(Action::Key { mods, key })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_round_trip() {
        for (id, _, action) in NAMED_ACTIONS {
            assert_eq!(action.to_string(), *id);
            assert_eq!(id.parse::<Action>().unwrap(), *action);
        }
        for s in [
            "ctrl+shift+f13",
            "a",
            "0",
            "9",
            "f24",
            "win",
            "arrowleft",
            "raw:060102",
            "media:0x0192",
            "0x64",
        ] {
            assert_eq!(s.parse::<Action>().unwrap().to_string(), s);
        }
        for click in [
            Click::Left,
            Click::Right,
            Click::Middle,
            Click::Back,
            Click::Forward,
        ] {
            let _ = Action::Click(click).to_string();
        }
        for dpi in [DpiAction::Loop, DpiAction::Up, DpiAction::Down] {
            let _ = Action::Dpi(dpi).to_string();
        }
    }

    #[test]
    fn rejects_garbage() {
        for s in ["", "ctrl+", "a+b", "f25", "raw:0601", "media:0x0", "あ"] {
            assert!(s.parse::<Action>().is_err(), "{s}");
        }
    }
}
