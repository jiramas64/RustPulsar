//! メーカー非依存のドライバ抽象。

use crate::hid::{self, HidInterface};
use crate::lock::DeviceLock;
use crate::model::{Battery, Capabilities, DeviceInfo, Settings};
use crate::{Error, Result, logitech, pulsar};
use std::ops::{Deref, DerefMut};
use std::time::Duration;

/// 1 つのプロトコル系統。検出と接続を受け持つ。
pub trait Driver: Send + Sync {
    fn id(&self) -> &'static str;

    /// 列挙結果から自分が扱えるデバイスを選ぶ。通信はしない。
    ///
    /// 全インターフェースを渡すので、HID++ のように 1 台が複数コレクションに
    /// またがる方式や、1 ドングルに複数台ぶら下がる方式も表現できる。
    fn detect(&self, interfaces: &[HidInterface]) -> Vec<Device>;

    fn open(&self, device: &Device) -> Result<Box<dyn Mouse>>;
}

/// 接続済みのマウス。プロファイル番号は 0 始まり。
pub trait Mouse: Send {
    fn info(&self) -> &DeviceInfo;
    fn capabilities(&self) -> &Capabilities;
    fn battery(&mut self) -> Result<Battery>;
    fn active_profile(&mut self) -> Result<u8>;
    fn set_active_profile(&mut self, profile: u8) -> Result<()>;
    /// 指定プロファイルを読む。使用中のプロファイルは変えずに戻る。
    fn read_settings(&mut self, profile: u8) -> Result<Settings>;
    /// `Some` の項目のうち現在値と違うものだけ書き、読み戻して照合する。
    /// 使用中のプロファイルは変えずに戻る。
    fn write_settings(&mut self, profile: u8, settings: &Settings) -> Result<()>;
    /// 解析用の生メモリ読み出し。
    fn dump(&mut self, _start: u16, _len: u16) -> Result<Vec<u8>> {
        Err(Error::Unsupported("メモリダンプ"))
    }
}

/// 検出されたデバイス。`driver.open` に渡すと接続できる。
#[derive(Clone)]
pub struct Device {
    pub driver: &'static dyn Driver,
    /// 接続前に分かる名前 (USB の製品名など)。
    pub name: String,
    /// 通信に使うコレクション。意味はドライバが決める。
    pub interfaces: Vec<HidInterface>,
    /// 1 つのドングルに複数台つながる方式での番号。不要なら 0。
    pub index: u8,
}

impl std::fmt::Debug for Device {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.debug_struct("Device")
            .field("driver", &self.driver.id())
            .field("name", &self.name)
            .field("index", &self.index)
            .finish_non_exhaustive()
    }
}

impl Device {
    /// 列挙し直した後でも同じ接続口かどうか。
    pub fn same_as(&self, other: &Device) -> bool {
        self.index == other.index
            && self.interfaces.len() == other.interfaces.len()
            && self
                .interfaces
                .iter()
                .zip(&other.interfaces)
                .all(|(a, b)| a.path == b.path)
    }

    /// 他の RustPulsar プロセスと排他しながら接続する。
    pub fn open(&self) -> Result<Session> {
        let lock = DeviceLock::acquire(Duration::from_secs(5))?;
        Ok(Session {
            mouse: self.driver.open(self)?,
            _lock: lock,
        })
    }
}

/// 排他ロックを握った接続。長く持ち続けず、操作ごとに開閉する。
pub struct Session {
    mouse: Box<dyn Mouse>,
    _lock: DeviceLock,
}

impl Deref for Session {
    type Target = dyn Mouse;
    fn deref(&self) -> &Self::Target {
        &*self.mouse
    }
}

impl DerefMut for Session {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut *self.mouse
    }
}

/// 有効なドライバの一覧。**新しいメーカーはここに足す。**
pub fn drivers() -> &'static [&'static dyn Driver] {
    &[&pulsar::PulsarDriver, &logitech::HidppDriver]
}

/// 応答する最初のデバイスに接続し、その番号とともに返す。
///
/// 充電ケーブルとドングルを同時につなぐと、同じマウスの接続口が 2 つ見え、
/// 片方は応答しない。
pub fn open_responsive(devices: &[Device]) -> Result<(usize, Session)> {
    let mut error = Error::NotFound;
    for (i, device) in devices.iter().enumerate() {
        match device.open() {
            Ok(session) => return Ok((i, session)),
            // 起こせば使えるマウスがあるなら、それを優先して伝える
            Err(_) if matches!(error, Error::Asleep) => {}
            Err(e) => error = e,
        }
    }
    Err(error)
}

pub fn discover() -> Result<Vec<Device>> {
    let interfaces = hid::enumerate()?;
    Ok(drivers()
        .iter()
        .flat_map(|d| d.detect(&interfaces))
        .collect())
}
