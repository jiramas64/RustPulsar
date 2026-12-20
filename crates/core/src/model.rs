//! メーカー非依存の共通データ型。

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fmt;
use std::str::FromStr;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Connection {
    Wired,
    Wireless,
}

/// 設定を書き込めるかどうかと、できない場合の理由。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Access {
    Full,
    /// 機種を識別できない。読めた内容も正しいとは限らない。
    UnknownModel,
    /// このドライバは読み取りだけに対応している。
    ReadOnly,
    /// PC 側のソフトが制御していて、本体に保存した設定が使われていない。
    SoftwareControlled,
    /// 書き込めるはずだが実機で確かめておらず、利用者がまだ有効にしていない。
    Locked,
}

impl Access {
    /// 書き込めない場合の、利用者への説明。
    pub fn notice(self) -> Option<&'static str> {
        match self {
            Access::Full => None,
            Access::SoftwareControlled => Some(
                "G HUB などのソフトが制御しているため、設定は変更できません。いま効いている値を表示しています",
            ),
            Access::UnknownModel => {
                Some("未知の機種のため読み取り専用です。表示内容は正しくない可能性があります")
            }
            Access::Locked => Some("書き込みはまだ無効です"),
            Access::ReadOnly => Some("この機器は表示のみの対応です。設定は変更できません"),
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct DeviceInfo {
    pub name: String,
    pub vid: u16,
    pub pid: u16,
    pub connection: Connection,
    pub firmware: Option<String>,
    /// メーカー内部の機種 ID (Pulsar なら "cid:mid")。
    pub model_id: Option<String>,
    pub access: Access,
    /// 公開資料だけをもとに対応していて、実機で確かめていない。
    pub beta: bool,
}

impl DeviceInfo {
    pub fn beta_notice(&self) -> Option<&'static str> {
        self.beta.then_some(
            "ベータ対応: この機種は実機で確かめていません。公式ドライバーの表示と同じ値か確認してください",
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Battery {
    pub percent: u8,
    pub charging: bool,
    pub millivolts: Option<u16>,
}

/// UI が選択肢を組み立てるための機種ごとの能力。空・None は「非対応」。
#[derive(Debug, Clone, Default, Serialize)]
pub struct Capabilities {
    pub profiles: u8,
    /// 保存できる値。
    pub polling_rates: Vec<u32>,
    /// いまの接続で実際に出せる上限。これを超える保存値は、より速い
    /// ドングルにつないだときに効く。
    pub link_max_polling: u32,
    pub max_dpi_stages: usize,
    pub dpi_min: u32,
    pub dpi_max: u32,
    pub dpi_step: u32,
    pub lift_off: Vec<LiftOff>,
    pub debounce_max_ms: Option<u8>,
    pub sleep_max_secs: Option<u32>,
    pub buttons: Vec<Button>,
}

/// 1 プロファイル分の設定。`None` は読み取り時は「非対応・不明」、
/// 書き込み時は「変更しない」を表す。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Settings {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub polling_hz: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dpi: Option<DpiSettings>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lift_off: Option<LiftOff>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub debounce_ms: Option<u8>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub motion_sync: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub angle_snap: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ripple_control: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub turbo: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sleep_secs: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub led: Option<Led>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub buttons: BTreeMap<Button, Action>,
}

impl Settings {
    /// `base` から変わった項目だけを残す。編集中にマウス側で変わった
    /// 無関係な設定を、古い値で上書きしないために使う。
    pub fn changes_from(&self, base: &Settings) -> Settings {
        fn diff<T: Clone + PartialEq>(new: &Option<T>, old: &Option<T>) -> Option<T> {
            new.clone().filter(|_| new != old)
        }
        Settings {
            polling_hz: diff(&self.polling_hz, &base.polling_hz),
            dpi: diff(&self.dpi, &base.dpi),
            lift_off: diff(&self.lift_off, &base.lift_off),
            debounce_ms: diff(&self.debounce_ms, &base.debounce_ms),
            motion_sync: diff(&self.motion_sync, &base.motion_sync),
            angle_snap: diff(&self.angle_snap, &base.angle_snap),
            ripple_control: diff(&self.ripple_control, &base.ripple_control),
            turbo: diff(&self.turbo, &base.turbo),
            sleep_secs: diff(&self.sleep_secs, &base.sleep_secs),
            led: diff(&self.led, &base.led),
            buttons: self
                .buttons
                .iter()
                .filter(|(b, a)| base.buttons.get(b) != Some(a))
                .map(|(b, a)| (*b, *a))
                .collect(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DpiSettings {
    pub stages: Vec<DpiStage>,
    /// 使用中の段。0 始まり。
    pub active: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct DpiStage {
    pub dpi: u32,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub color: Option<Rgb>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rgb(pub u8, pub u8, pub u8);

impl fmt::Display for Rgb {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "#{:02x}{:02x}{:02x}", self.0, self.1, self.2)
    }
}

impl FromStr for Rgb {
    type Err = String;
    fn from_str(s: &str) -> Result<Self, String> {
        let hex = s.strip_prefix('#').unwrap_or(s);
        match u32::from_str_radix(hex, 16) {
            Ok(v) if hex.len() == 6 => Ok(Self((v >> 16) as u8, (v >> 8) as u8, v as u8)),
            _ => Err(format!("色は #rrggbb 形式で指定してください: {s}")),
        }
    }
}

/// リフトオフディスタンス。0.1 mm 単位。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LiftOff(pub u8);

impl fmt::Display for LiftOff {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "{}.{}", self.0 / 10, self.0 % 10)
    }
}

impl FromStr for LiftOff {
    type Err = String;
    fn from_str(s: &str) -> Result<Self, String> {
        let mm: f32 = s
            .trim_end_matches("mm")
            .trim()
            .parse()
            .map_err(|_| format!("LOD は mm で指定してください: {s}"))?;
        if (0.1..=10.0).contains(&mm) {
            Ok(Self((mm * 10.0).round() as u8))
        } else {
            Err(format!("LOD が範囲外です: {s}"))
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LedMode {
    Off,
    Steady,
    Breathing,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Led {
    pub mode: LedMode,
    pub brightness: u8,
    /// 明滅の速さ 1..=5。
    pub speed: u8,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Button {
    Left,
    Right,
    Middle,
    Back,
    Forward,
    Dpi,
    /// 右側面・手前 (X2A など)
    RightBack,
    /// 右側面・奥 (X2A など)
    RightForward,
}

impl Button {
    pub const ALL: [Button; 8] = [
        Button::Left,
        Button::Right,
        Button::Middle,
        Button::Back,
        Button::Forward,
        Button::Dpi,
        Button::RightBack,
        Button::RightForward,
    ];

    pub fn id(self) -> &'static str {
        match self {
            Button::Left => "left",
            Button::Right => "right",
            Button::Middle => "middle",
            Button::Back => "back",
            Button::Forward => "forward",
            Button::Dpi => "dpi",
            Button::RightBack => "right_back",
            Button::RightForward => "right_forward",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Button::Left => "左ボタン",
            Button::Right => "右ボタン",
            Button::Middle => "ホイールボタン",
            Button::Back => "サイド手前",
            Button::Forward => "サイド奥",
            Button::Dpi => "DPIボタン",
            Button::RightBack => "右サイド手前",
            Button::RightForward => "右サイド奥",
        }
    }
}

impl FromStr for Button {
    type Err = String;
    fn from_str(s: &str) -> Result<Self, String> {
        Button::ALL
            .into_iter()
            .find(|b| b.id() == s)
            .ok_or_else(|| {
                let ids: Vec<_> = Button::ALL.iter().map(|b| b.id()).collect();
                format!("不明なボタン: {s} (使えるのは {})", ids.join(", "))
            })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Click {
    Left,
    Right,
    Middle,
    Back,
    Forward,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DpiAction {
    Loop,
    Up,
    Down,
}

/// ボタンに割り当てる動作。テキスト表現は [`crate::keys`] を参照。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Disabled,
    Click(Click),
    Dpi(DpiAction),
    /// 修飾キーは HID のビット並び (bit0=左Ctrl … bit7=右Win)、key は HID usage。
    Key {
        mods: u8,
        key: u8,
    },
    /// HID Consumer usage (音量など)。
    Media(u16),
    /// このソフトが解釈できない割り当て (マクロ等)。生の値を保持する。
    Raw([u8; 3]),
}

macro_rules! serde_as_string {
    ($($t:ty),*) => {$(
        impl Serialize for $t {
            fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
                s.collect_str(self)
            }
        }
        impl<'de> Deserialize<'de> for $t {
            fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
                String::deserialize(d)?.parse().map_err(serde::de::Error::custom)
            }
        }
    )*};
}
serde_as_string!(Rgb, LiftOff, Action);
