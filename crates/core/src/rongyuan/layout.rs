//! 機種ごとのキーの並び。画面に図を描くために使う。

use crate::keyboard::{KeyCap, KeyTrigger};

/// 隙間を表す位置。
const GAP: u8 = 0xff;

/// 1 行分: 上端の位置と、左から順に (キー位置, 幅, 刻印)。長さの単位は 1u。
pub type Row = (f32, &'static [(u8, f32, &'static str)]);

pub const R85_HE: &[Row] = &[
    (
        0.0,
        &[
            (0, 1.0, "Esc"),
            (GAP, 0.35, ""),
            (6, 1.0, "F1"),
            (12, 1.0, "F2"),
            (18, 1.0, "F3"),
            (24, 1.0, "F4"),
            (GAP, 0.35, ""),
            (30, 1.0, "F5"),
            (36, 1.0, "F6"),
            (42, 1.0, "F7"),
            (48, 1.0, "F8"),
            (GAP, 0.35, ""),
            (54, 1.0, "F9"),
            (60, 1.0, "F10"),
            (66, 1.0, "F11"),
            (72, 1.0, "F12"),
        ],
    ),
    (
        1.2,
        &[
            (1, 1.0, "`"),
            (7, 1.0, "1"),
            (13, 1.0, "2"),
            (19, 1.0, "3"),
            (25, 1.0, "4"),
            (31, 1.0, "5"),
            (37, 1.0, "6"),
            (43, 1.0, "7"),
            (49, 1.0, "8"),
            (55, 1.0, "9"),
            (61, 1.0, "0"),
            (67, 1.0, "-"),
            (73, 1.0, "="),
            (79, 2.0, "Backspace"),
            (GAP, 0.1, ""),
            (85, 1.0, "Del"),
        ],
    ),
    (
        2.2,
        &[
            (2, 1.5, "Tab"),
            (8, 1.0, "Q"),
            (14, 1.0, "W"),
            (20, 1.0, "E"),
            (26, 1.0, "R"),
            (32, 1.0, "T"),
            (38, 1.0, "Y"),
            (44, 1.0, "U"),
            (50, 1.0, "I"),
            (56, 1.0, "O"),
            (62, 1.0, "P"),
            (68, 1.0, "["),
            (74, 1.0, "]"),
            // 日本語フォントでは半角の \ が ¥ の形になる
            (80, 1.5, "＼"),
            (GAP, 0.1, ""),
            (86, 1.0, "PgUp"),
        ],
    ),
    (
        3.2,
        &[
            (3, 1.75, "Caps"),
            (9, 1.0, "A"),
            (15, 1.0, "S"),
            (21, 1.0, "D"),
            (27, 1.0, "F"),
            (33, 1.0, "G"),
            (39, 1.0, "H"),
            (45, 1.0, "J"),
            (51, 1.0, "K"),
            (57, 1.0, "L"),
            (63, 1.0, ";"),
            (69, 1.0, "'"),
            (81, 2.25, "Enter"),
            (GAP, 0.1, ""),
            (87, 1.0, "PgDn"),
        ],
    ),
    (
        4.2,
        &[
            (4, 2.25, "Shift"),
            (16, 1.0, "Z"),
            (22, 1.0, "X"),
            (28, 1.0, "C"),
            (34, 1.0, "V"),
            (40, 1.0, "B"),
            (46, 1.0, "N"),
            (52, 1.0, "M"),
            (58, 1.0, ","),
            (64, 1.0, "."),
            (70, 1.0, "/"),
            (76, 1.75, "右Shift"),
            (GAP, 0.1, ""),
            (82, 1.0, "↑"),
        ],
    ),
    (
        5.2,
        &[
            (5, 1.175, "Ctrl"),
            (11, 1.175, "Win"),
            (17, 1.175, "Alt"),
            (41, 6.925, "Space"),
            (65, 1.175, "Fn"),
            (71, 1.175, "右Ctrl"),
            (GAP, 0.3, ""),
            (77, 1.0, "←"),
            (83, 1.0, "↓"),
            (89, 1.0, "→"),
        ],
    ),
];

pub const FUN60: &[Row] = &[
    (
        0.0,
        &[
            (1, 1.0, "Esc"),
            (7, 1.0, "1"),
            (13, 1.0, "2"),
            (19, 1.0, "3"),
            (25, 1.0, "4"),
            (31, 1.0, "5"),
            (37, 1.0, "6"),
            (43, 1.0, "7"),
            (49, 1.0, "8"),
            (55, 1.0, "9"),
            (61, 1.0, "0"),
            (67, 1.0, "-"),
            (73, 1.0, "="),
            (79, 2.0, "Backspace"),
        ],
    ),
    (
        1.0,
        &[
            (2, 1.5, "Tab"),
            (8, 1.0, "Q"),
            (14, 1.0, "W"),
            (20, 1.0, "E"),
            (26, 1.0, "R"),
            (32, 1.0, "T"),
            (38, 1.0, "Y"),
            (44, 1.0, "U"),
            (50, 1.0, "I"),
            (56, 1.0, "O"),
            (62, 1.0, "P"),
            (68, 1.0, "["),
            (74, 1.0, "]"),
            (80, 1.5, "＼"),
        ],
    ),
    (
        2.0,
        &[
            (3, 1.75, "Caps"),
            (9, 1.0, "A"),
            (15, 1.0, "S"),
            (21, 1.0, "D"),
            (27, 1.0, "F"),
            (33, 1.0, "G"),
            (39, 1.0, "H"),
            (45, 1.0, "J"),
            (51, 1.0, "K"),
            (57, 1.0, "L"),
            (63, 1.0, ";"),
            (69, 1.0, "'"),
            (81, 2.25, "Enter"),
        ],
    ),
    (
        3.0,
        &[
            (4, 2.25, "Shift"),
            (16, 1.0, "Z"),
            (22, 1.0, "X"),
            (28, 1.0, "C"),
            (34, 1.0, "V"),
            (40, 1.0, "B"),
            (46, 1.0, "N"),
            (52, 1.0, "M"),
            (58, 1.0, ","),
            (64, 1.0, "."),
            (70, 1.0, "/"),
            (76, 2.75, "右Shift"),
        ],
    ),
    (
        4.0,
        &[
            (5, 1.25, "Ctrl"),
            (17, 1.25, "Win"),
            (23, 1.25, "Alt"),
            (41, 6.25, "Space"),
            (65, 1.25, "右Alt"),
            (71, 1.25, "Fn"),
            (77, 1.25, "Menu"),
            (83, 1.25, "右Ctrl"),
        ],
    ),
];

pub fn key_caps(rows: &[Row]) -> Vec<KeyCap> {
    let mut caps = Vec::new();
    for &(y, keys) in rows {
        let mut x = 0.0;
        for &(position, width, label) in keys {
            if position != GAP {
                caps.push(KeyCap {
                    position,
                    label: label.into(),
                    x,
                    y,
                    width,
                });
            }
            x += width;
        }
    }
    caps
}

/// フルサイズの英語配列: (キーの名前, 左, 行, 幅, 刻印)。
#[rustfmt::skip]
const STANDARD: &[(&str, f32, u8, f32, &str)] = &[
    ("esc", 0.0, 0, 1.0, "Esc"),
    ("f1", 2.0, 0, 1.0, "F1"), ("f2", 3.0, 0, 1.0, "F2"), ("f3", 4.0, 0, 1.0, "F3"), ("f4", 5.0, 0, 1.0, "F4"),
    ("f5", 6.5, 0, 1.0, "F5"), ("f6", 7.5, 0, 1.0, "F6"), ("f7", 8.5, 0, 1.0, "F7"), ("f8", 9.5, 0, 1.0, "F8"),
    ("f9", 11.0, 0, 1.0, "F9"), ("f10", 12.0, 0, 1.0, "F10"), ("f11", 13.0, 0, 1.0, "F11"), ("f12", 14.0, 0, 1.0, "F12"),
    ("printscreen", 15.25, 0, 1.0, "PrtSc"), ("scrolllock", 16.25, 0, 1.0, "ScrLk"), ("pause", 17.25, 0, 1.0, "Pause"),

    ("grave", 0.0, 1, 1.0, "`"),
    ("1", 1.0, 1, 1.0, "1"), ("2", 2.0, 1, 1.0, "2"), ("3", 3.0, 1, 1.0, "3"), ("4", 4.0, 1, 1.0, "4"), ("5", 5.0, 1, 1.0, "5"),
    ("6", 6.0, 1, 1.0, "6"), ("7", 7.0, 1, 1.0, "7"), ("8", 8.0, 1, 1.0, "8"), ("9", 9.0, 1, 1.0, "9"), ("0", 10.0, 1, 1.0, "0"),
    ("minus", 11.0, 1, 1.0, "-"), ("equal", 12.0, 1, 1.0, "="), ("backspace", 13.0, 1, 2.0, "Backspace"),
    ("insert", 15.25, 1, 1.0, "Ins"), ("home", 16.25, 1, 1.0, "Home"), ("pageup", 17.25, 1, 1.0, "PgUp"),
    ("0x53", 18.5, 1, 1.0, "Num"), ("0x54", 19.5, 1, 1.0, "/"), ("0x55", 20.5, 1, 1.0, "*"), ("0x56", 21.5, 1, 1.0, "-"),

    ("tab", 0.0, 2, 1.5, "Tab"),
    ("q", 1.5, 2, 1.0, "Q"), ("w", 2.5, 2, 1.0, "W"), ("e", 3.5, 2, 1.0, "E"), ("r", 4.5, 2, 1.0, "R"), ("t", 5.5, 2, 1.0, "T"),
    ("y", 6.5, 2, 1.0, "Y"), ("u", 7.5, 2, 1.0, "U"), ("i", 8.5, 2, 1.0, "I"), ("o", 9.5, 2, 1.0, "O"), ("p", 10.5, 2, 1.0, "P"),
    ("lbracket", 11.5, 2, 1.0, "["), ("rbracket", 12.5, 2, 1.0, "]"), ("backslash", 13.5, 2, 1.5, "＼"),
    ("delete", 15.25, 2, 1.0, "Del"), ("end", 16.25, 2, 1.0, "End"), ("pagedown", 17.25, 2, 1.0, "PgDn"),
    ("0x5f", 18.5, 2, 1.0, "7"), ("0x60", 19.5, 2, 1.0, "8"), ("0x61", 20.5, 2, 1.0, "9"), ("0x57", 21.5, 2, 1.0, "+"),

    ("capslock", 0.0, 3, 1.75, "Caps"),
    ("a", 1.75, 3, 1.0, "A"), ("s", 2.75, 3, 1.0, "S"), ("d", 3.75, 3, 1.0, "D"), ("f", 4.75, 3, 1.0, "F"), ("g", 5.75, 3, 1.0, "G"),
    ("h", 6.75, 3, 1.0, "H"), ("j", 7.75, 3, 1.0, "J"), ("k", 8.75, 3, 1.0, "K"), ("l", 9.75, 3, 1.0, "L"),
    ("semicolon", 10.75, 3, 1.0, ";"), ("quote", 11.75, 3, 1.0, "'"), ("enter", 12.75, 3, 2.25, "Enter"),
    ("0x5c", 18.5, 3, 1.0, "4"), ("0x5d", 19.5, 3, 1.0, "5"), ("0x5e", 20.5, 3, 1.0, "6"),

    ("shift", 0.0, 4, 2.25, "Shift"),
    ("z", 2.25, 4, 1.0, "Z"), ("x", 3.25, 4, 1.0, "X"), ("c", 4.25, 4, 1.0, "C"), ("v", 5.25, 4, 1.0, "V"), ("b", 6.25, 4, 1.0, "B"),
    ("n", 7.25, 4, 1.0, "N"), ("m", 8.25, 4, 1.0, "M"), ("comma", 9.25, 4, 1.0, ","), ("period", 10.25, 4, 1.0, "."), ("slash", 11.25, 4, 1.0, "/"),
    ("rshift", 12.25, 4, 2.75, "右Shift"), ("arrowup", 16.25, 4, 1.0, "↑"),
    ("0x59", 18.5, 4, 1.0, "1"), ("0x5a", 19.5, 4, 1.0, "2"), ("0x5b", 20.5, 4, 1.0, "3"), ("0x58", 21.5, 4, 1.0, "Ent"),

    ("ctrl", 0.0, 5, 1.25, "Ctrl"), ("win", 1.25, 5, 1.25, "Win"), ("alt", 2.5, 5, 1.25, "Alt"), ("space", 3.75, 5, 6.25, "Space"),
    ("ralt", 10.0, 5, 1.25, "右Alt"), ("fn", 11.25, 5, 1.25, "Fn"), ("rwin", 11.25, 5, 1.25, "右Win"),
    ("menu", 12.5, 5, 1.25, "Menu"), ("rctrl", 13.75, 5, 1.25, "右Ctrl"),
    ("arrowleft", 15.25, 5, 1.0, "←"), ("arrowdown", 16.25, 5, 1.0, "↓"), ("arrowright", 17.25, 5, 1.0, "→"),
    ("0x62", 18.5, 5, 2.0, "0"), ("0x63", 20.5, 5, 1.0, "."),
];

/// 配列の分からない機種のための図。割り当てられたキーの名前から、標準的な
/// 位置に並べる。置けないキーは下にまとめる。
pub fn generic(keys: &[KeyTrigger]) -> Vec<KeyCap> {
    let has = |name: &str| keys.iter().any(|k| k.name == name);
    // 60% などでは、Esc が数字の行の左端にある
    let esc_row = if has("f1") || has("grave") { 0 } else { 1 };
    let mut caps: Vec<KeyCap> = Vec::new();
    let mut rest = Vec::new();
    for key in keys {
        let slot = STANDARD.iter().find(|(name, ..)| *name == key.name);
        let Some(&(name, x, row, width, label)) = slot else {
            rest.push(key);
            continue;
        };
        let row = if name == "esc" { esc_row } else { row };
        let y = f32::from(row) + if row > 0 { 0.2 } else { 0.0 };
        // 同じ割り当てのキーや、右 Win と Fn のように場所が重なるもの
        if caps
            .iter()
            .any(|c| c.y == y && x < c.x + c.width && c.x < x + width)
        {
            rest.push(key);
            continue;
        }
        caps.push(KeyCap {
            position: key.position,
            label: label.into(),
            x,
            y,
            width,
        });
    }
    // 使わない行を詰める
    let top = caps.iter().map(|c| c.y).fold(f32::INFINITY, f32::min);
    let mut y = 0.0;
    for cap in &mut caps {
        cap.y -= top;
        y = cap.y.max(y);
    }
    y += if caps.is_empty() { 0.0 } else { 1.2 };
    let mut x = 0.0;
    for key in rest {
        let width = (key.name.chars().count() as f32 * 0.25).clamp(1.0, 4.0);
        if x + width > 15.0 {
            (x, y) = (0.0, y + 1.0);
        }
        caps.push(KeyCap {
            position: key.position,
            label: key.name.clone(),
            x,
            y,
            width,
        });
        x += width;
    }
    caps
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    fn keys(names: &[&str]) -> Vec<KeyTrigger> {
        use crate::keyboard::{KeyMode, Travel, TriggerSettings};
        let settings = TriggerSettings {
            mode: KeyMode::Normal,
            actuation: Travel(2000),
            release: Travel(2000),
            rapid_trigger: false,
            rapid_press: Travel(500),
            rapid_release: Travel(500),
            bottom_deadzone: Travel(0),
        };
        let key = |(i, name): (usize, &&str)| KeyTrigger {
            position: i as u8,
            name: (*name).into(),
            settings,
        };
        names.iter().enumerate().map(key).collect()
    }

    #[test]
    fn generic_layout_places_every_key_once() {
        // 標準の全キーに、重複・未知・割り当て変更のキーを加える
        let mut names: Vec<_> = STANDARD.iter().map(|(name, ..)| *name).collect();
        names.extend(["a", "a", "0x64", "raw:03000000", "f13"]);
        let caps = generic(&keys(&names));
        let positions: BTreeSet<_> = caps.iter().map(|c| c.position).collect();
        assert_eq!((caps.len(), positions.len()), (names.len(), names.len()));
        for (i, a) in caps.iter().enumerate() {
            for b in &caps[i + 1..] {
                let apart = a.x + a.width <= b.x || b.x + b.width <= a.x;
                let rows_apart = (a.y - b.y).abs() >= 0.999;
                assert!(apart || rows_apart, "{} と {}", a.label, b.label);
            }
        }
        assert!(generic(&[]).is_empty());
    }

    #[test]
    fn generic_layout_handles_60_percent() {
        let caps = generic(&keys(&["esc", "1", "tab", "space", "fn"]));
        let at = |label: &str| {
            let cap = caps.iter().find(|c| c.label == label).unwrap();
            (cap.x, cap.y.round())
        };
        assert_eq!((at("Esc"), at("1")), ((0.0, 0.0), (1.0, 0.0)));
        assert_eq!(at("Tab"), (0.0, 1.0));
        assert_eq!(at("Fn"), (11.25, 4.0));
    }

    #[test]
    fn fun60_is_consistent() {
        let caps = key_caps(FUN60);
        let positions: BTreeSet<_> = caps.iter().map(|c| c.position).collect();
        assert_eq!((caps.len(), positions.len()), (61, 61));
        for cap in &caps {
            // ファンクションキーの行が無い
            assert_eq!(cap.y as u8 + 1, cap.position % 6, "{}", cap.label);
        }
        for label in ["Backspace", "＼", "Enter", "右Shift", "右Ctrl"] {
            let cap = caps.iter().find(|c| c.label == label).unwrap();
            assert_eq!(cap.x + cap.width, 15.0, "{label}");
        }
    }

    #[test]
    fn r85_he_is_consistent() {
        let caps = key_caps(R85_HE);
        let positions: BTreeSet<_> = caps.iter().map(|c| c.position).collect();
        assert_eq!((caps.len(), positions.len()), (79, 79));
        for cap in &caps {
            // 位置 = 列 × 6 + 行
            assert_eq!(cap.y as u8, cap.position % 6, "{}", cap.label);
        }
        // 右端の列がそろう
        for label in ["Del", "PgUp", "PgDn", "→"] {
            let cap = caps.iter().find(|c| c.label == label).unwrap();
            assert!((cap.x - 15.1).abs() < 0.01, "{label} {}", cap.x);
        }
    }
}
