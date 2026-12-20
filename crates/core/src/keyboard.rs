//! メーカー非依存のキーボード抽象。いまは磁気スイッチの設定だけを扱う。
//!
//! マウスとは設定項目がほぼ重ならないので、[`crate::driver`] とは分けている。

use crate::hid::{self, HidInterface};
use crate::lock::DeviceLock;
use crate::model::{Access, DeviceInfo};
use crate::{Error, Result, beta, rongyuan};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::fmt;
use std::ops::{Deref, DerefMut};
use std::path::PathBuf;
use std::str::FromStr;
use std::time::Duration;

/// 1 つのプロトコル系統。検出と接続を受け持つ。
pub trait KeyboardDriver: Send + Sync {
    /// 列挙結果から、扱える可能性のあるデバイスを選ぶ。通信はしない。
    fn detect(&self, interfaces: &[HidInterface]) -> Vec<KeyboardDevice>;

    fn open(&self, device: &KeyboardDevice) -> Result<Box<dyn Keyboard>>;
}

/// 接続済みのキーボード。
pub trait Keyboard: Send {
    fn info(&self) -> &DeviceInfo;
    /// いま効いている、全キーのスイッチ設定。
    fn read_triggers(&mut self) -> Result<Vec<KeyTrigger>>;
    /// `keys` の設定のうち現在値と違うものだけ書き、読み戻して照合する。
    /// キーは `position` で見分ける。モードは変えられない。
    fn write_triggers(&mut self, keys: &[KeyTrigger]) -> Result<()>;
    fn limits(&self) -> TriggerLimits;
    /// キーの並び。`keys` は [`Keyboard::read_triggers`] で読んだもの。
    fn layout(&self, keys: &[KeyTrigger]) -> Vec<KeyCap>;
    /// [`Access::Locked`] を解除する。
    fn unlock(&mut self);
}

#[derive(Clone)]
pub struct KeyboardDevice {
    pub driver: &'static dyn KeyboardDriver,
    /// 接続前に分かる名前 (USB の製品名など)。
    pub name: String,
    pub interface: HidInterface,
}

impl KeyboardDevice {
    /// 他の RustPulsar プロセスと排他しながら接続する。
    pub fn open(&self) -> Result<KeyboardSession> {
        let lock = DeviceLock::acquire(Duration::from_secs(5))?;
        let mut keyboard = self.driver.open(self)?;
        if keyboard.info().access == Access::Locked && beta::is_enabled(keyboard.info()) {
            keyboard.unlock();
        }
        Ok(KeyboardSession {
            keyboard,
            _lock: lock,
        })
    }
}

/// 排他ロックを握った接続。長く持ち続けず、操作ごとに開閉する。
pub struct KeyboardSession {
    keyboard: Box<dyn Keyboard>,
    _lock: DeviceLock,
}

impl KeyboardSession {
    /// 元の設定の控えを保存してから、ベータ対応の機種への書き込みを有効にする。
    /// 控えの場所を返す。次に接続したときも有効のまま。
    pub fn enable_beta(&mut self) -> Result<PathBuf> {
        if !self.info().beta || !matches!(self.info().access, Access::Locked | Access::Full) {
            return Err(Error::ReadOnly);
        }
        let keys = self.read_triggers()?;
        let path = beta::enable(self.info(), keys)?;
        self.unlock();
        Ok(path)
    }
}

/// ファイルに保存する、全キーの設定。
#[derive(Debug, Serialize, Deserialize)]
pub struct Backup {
    pub model: String,
    pub model_id: Option<String>,
    pub keys: Vec<KeyTrigger>,
}

impl Backup {
    pub fn new(info: &DeviceInfo, keys: Vec<KeyTrigger>) -> Self {
        Self {
            model: info.name.clone(),
            model_id: info.model_id.clone(),
            keys,
        }
    }
}

impl Deref for KeyboardSession {
    type Target = dyn Keyboard;
    fn deref(&self) -> &Self::Target {
        &*self.keyboard
    }
}

impl DerefMut for KeyboardSession {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut *self.keyboard
    }
}

pub fn discover_keyboards() -> Result<Vec<KeyboardDevice>> {
    let drivers: [&dyn KeyboardDriver; 1] = [&rongyuan::RongYuanDriver];
    let interfaces = hid::enumerate()?;
    Ok(drivers.iter().flat_map(|d| d.detect(&interfaces)).collect())
}

/// キーの押し込み量。単位は µm。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Travel(pub u32);

impl fmt::Display for Travel {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        let (mm, rest) = (self.0 / 1000, self.0 % 1000);
        if rest % 10 == 0 {
            write!(f, "{mm}.{:02}", rest / 10)
        } else {
            write!(f, "{mm}.{rest:03}")
        }
    }
}

/// mm の数値として出力する。
impl Serialize for Travel {
    fn serialize<S: Serializer>(&self, s: S) -> std::result::Result<S::Ok, S::Error> {
        s.serialize_f64(f64::from(self.0) / 1000.0)
    }
}

impl<'de> Deserialize<'de> for Travel {
    fn deserialize<D: Deserializer<'de>>(d: D) -> std::result::Result<Self, D::Error> {
        Self::from_mm(f64::deserialize(d)?)
            .ok_or_else(|| serde::de::Error::custom("キーの深さが範囲外です"))
    }
}

impl FromStr for Travel {
    type Err = String;
    fn from_str(s: &str) -> std::result::Result<Self, String> {
        s.trim_end_matches("mm")
            .trim()
            .parse()
            .ok()
            .and_then(Self::from_mm)
            .ok_or_else(|| format!("深さは 0〜10 mm で指定してください: {s}"))
    }
}

impl Travel {
    fn from_mm(mm: f64) -> Option<Self> {
        (0.0..=10.0)
            .contains(&mm)
            .then(|| Self((mm * 1000.0).round() as u32))
    }
}

/// スイッチの働き方。ラピッドトリガーの有無とは独立している。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum KeyMode {
    Normal,
    /// 押し込みの深さごとに別の動作をする (DKS)。
    DynamicKeystroke,
    /// 短く押すか長く押すかで動作が変わる。
    ModTap,
    Toggle,
    /// 対になるキーのうち、後から押した方を優先する。
    SnapTap,
    Unknown(u8),
}

impl KeyMode {
    pub fn label(self) -> String {
        match self {
            KeyMode::Normal => "通常".into(),
            KeyMode::DynamicKeystroke => "DKS".into(),
            KeyMode::ModTap => "Mod-Tap".into(),
            KeyMode::Toggle => "トグル".into(),
            KeyMode::SnapTap => "Snap Tap".into(),
            KeyMode::Unknown(n) => format!("不明なモード {n}"),
        }
    }
}

/// 設定できる範囲 (両端を含む)。
#[derive(Debug, Clone, Copy)]
pub struct TriggerLimits {
    /// 作動点とリリース点。
    pub actuation: (Travel, Travel),
    /// ラピッドトリガーの感度。
    pub rapid: (Travel, Travel),
    pub bottom_deadzone: (Travel, Travel),
    pub step: Travel,
}

/// 図の中のキー 1 つ。長さの単位は標準的なキーの幅 (1u)、高さは 1。
#[derive(Debug, Clone)]
pub struct KeyCap {
    /// [`KeyTrigger::position`] に対応する。
    pub position: u8,
    /// 刻印。
    pub label: String,
    pub x: f32,
    pub y: f32,
    pub width: f32,
}

/// 1 キー分のスイッチ設定。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeyTrigger {
    /// キーボード内部での位置。
    pub position: u8,
    /// 割り当てられている動作の名前。刻印とは限らない。
    pub name: String,
    #[serde(flatten)]
    pub settings: TriggerSettings,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct TriggerSettings {
    pub mode: KeyMode,
    /// 作動点。ここまで押すとオンになる。
    pub actuation: Travel,
    /// リリース点。ここまで戻すとオフになる。作動点より深くてもよく、
    /// その場合は底から少し戻しただけでオフになる。
    pub release: Travel,
    pub rapid_trigger: bool,
    /// ラピッドトリガーで、押し直しとみなす距離。
    pub rapid_press: Travel,
    /// ラピッドトリガーで、離したとみなす距離。
    pub rapid_release: Travel,
    /// 底付近の、動きを無視する範囲。
    pub bottom_deadzone: Travel,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn travel_is_parsed_exactly() {
        assert_eq!("0.125".parse(), Ok(Travel(125)));
        assert_eq!("0.5mm".parse(), Ok(Travel(500)));
        for bad in ["", "-1", "11", "NaN", "a"] {
            assert!(bad.parse::<Travel>().is_err(), "{bad}");
        }
    }

    #[test]
    fn travel_is_shown_exactly() {
        let shown = [0, 5, 100, 125, 500, 2000, 3995].map(|um| Travel(um).to_string());
        assert_eq!(
            shown,
            ["0.00", "0.005", "0.10", "0.125", "0.50", "2.00", "3.995"]
        );
    }
}
