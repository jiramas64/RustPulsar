//! HID の列挙と送受信。

use crate::Result;
use hidapi::{HidApi, HidDevice};
use std::ffi::CString;
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

/// HID のトップレベルコレクション 1 つ分の情報。
#[derive(Debug, Clone)]
pub struct HidInterface {
    pub vid: u16,
    pub pid: u16,
    pub usage_page: u16,
    pub usage: u16,
    pub interface: i32,
    pub product: String,
    pub serial: String,
    pub path: CString,
}

/// 初期化と列挙は全デバイスを開くため数百 ms かかる。1 つを使い回す。
static API: Mutex<Option<HidApi>> = Mutex::new(None);

/// 接続中の HID コレクションをすべて返す。デバイスへの書き込みは行わない。
pub fn enumerate() -> Result<Vec<HidInterface>> {
    let mut slot = API.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(api) = slot.as_mut() {
        api.refresh_devices()?;
        return Ok(list(api));
    }
    Ok(list(slot.insert(HidApi::new()?)))
}
fn list(api: &HidApi) -> Vec<HidInterface> {
    api.device_list()
        .map(|d| HidInterface {
            vid: d.vendor_id(),
            pid: d.product_id(),
            usage_page: d.usage_page(),
            usage: d.usage(),
            interface: d.interface_number(),
            product: d.product_string().unwrap_or_default().trim().to_owned(),
            serial: d.serial_number().unwrap_or_default().to_owned(),
            path: d.path().to_owned(),
        })
        .collect()
}

/// レポートの送受信路。テストでは擬似マウスに差し替える。
pub trait Channel: Send {
    /// 先頭バイトがレポート ID の出力レポートを送る。
    fn write(&mut self, report: &[u8]) -> Result<()>;
    /// 入力レポートを 1 つ読む。時間切れなら `None`。
    fn read(&mut self, buf: &mut [u8], timeout: Duration) -> Result<Option<usize>>;
}

/// フィーチャーレポートの送受信路。
pub trait FeatureChannel: Send {
    /// 先頭バイトがレポート ID のフィーチャーレポートを送る。
    fn send(&mut self, report: &[u8]) -> Result<()>;
    /// `buf` の先頭バイトに入れたレポート ID のレポートを読む。
    fn receive(&mut self, buf: &mut [u8]) -> Result<usize>;
}

pub struct HidChannel(HidDevice);

impl HidChannel {
    pub fn open(interface: &HidInterface) -> Result<Self> {
        let mut slot = API.lock().unwrap_or_else(PoisonError::into_inner);
        let api = match slot.as_mut() {
            Some(api) => api,
            None => slot.insert(HidApi::new()?),
        };
        Ok(Self(api.open_path(&interface.path)?))
    }
}

impl Channel for HidChannel {
    fn write(&mut self, report: &[u8]) -> Result<()> {
        self.0.write(report)?;
        Ok(())
    }

    fn read(&mut self, buf: &mut [u8], timeout: Duration) -> Result<Option<usize>> {
        let n = self.0.read_timeout(buf, timeout.as_millis() as i32)?;
        Ok((n > 0).then_some(n))
    }
}

impl FeatureChannel for HidChannel {
    fn send(&mut self, report: &[u8]) -> Result<()> {
        Ok(self.0.send_feature_report(report)?)
    }

    fn receive(&mut self, buf: &mut [u8]) -> Result<usize> {
        Ok(self.0.get_feature_report(buf)?)
    }
}
