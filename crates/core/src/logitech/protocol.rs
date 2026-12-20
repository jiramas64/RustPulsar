//! HID++ 2.0 の送受信。詳細は docs/protocol-logitech.md。

use crate::hid::Channel;
use crate::{Error, Result};
use std::time::{Duration, Instant};

const SHORT_ID: u8 = 0x10;
const LONG_ID: u8 = 0x11;
const LONG_LEN: usize = 20;
pub const PARAMS: usize = 16;

/// 自分の要求への応答を見分けるための番号。マウスが自発的に送る通知は 0、
/// G HUB など他のソフトは別の番号を使う。
const SOFTWARE_ID: u8 = 0x0b;

/// ケーブル直結のマウスを指す番号。レシーバー配下は 1〜6。
pub const DIRECT: u8 = 0xff;

const REPLY_TIMEOUT: Duration = Duration::from_millis(500);
const ATTEMPTS: usize = 2;
/// 書き込みは不揮発メモリの消去を待つことがある。
const WRITE_TIMEOUT: Duration = Duration::from_millis(if cfg!(test) { 50 } else { 2000 });
const WRITE_ATTEMPTS: usize = 4;
const WRITE_RETRY_INTERVAL: Duration = Duration::from_millis(300);

/// 状態を変えないコマンド。外からは作れないので、[`q`] にあるもの以外を
/// [`Link::query`] で送ることはできない。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Query {
    pub feature: u16,
    function: u8,
}

const fn query(feature: u16, function: u8) -> Query {
    Query { feature, function }
}

pub mod q {
    use super::{Query, query};

    pub const ROOT_FEATURE: Query = query(0x0000, 0);
    pub const ROOT_PING: Query = query(0x0000, 1);
    pub const FEATURE_COUNT: Query = query(0x0001, 0);
    pub const FEATURE_ID: Query = query(0x0001, 1);
    pub const FIRMWARE_COUNT: Query = query(0x0003, 0);
    pub const FIRMWARE_INFO: Query = query(0x0003, 1);
    pub const NAME_LENGTH: Query = query(0x0005, 0);
    pub const NAME_CHARS: Query = query(0x0005, 1);
    pub const DEVICE_TYPE: Query = query(0x0005, 2);
    pub const BATTERY_LEVEL: Query = query(0x1000, 0);
    pub const BATTERY_VOLTAGE: Query = query(0x1001, 0);
    pub const UNIFIED_BATTERY_CAPS: Query = query(0x1004, 0);
    pub const UNIFIED_BATTERY: Query = query(0x1004, 1);
    pub const DPI_LIST: Query = query(0x2201, 1);
    pub const DPI: Query = query(0x2201, 2);
    pub const RATE_LIST: Query = query(0x8060, 0);
    pub const RATE: Query = query(0x8060, 1);
    pub const PROFILES_INFO: Query = query(0x8100, 0);
    pub const PROFILES_MODE: Query = query(0x8100, 2);
    pub const CURRENT_PROFILE: Query = query(0x8100, 4);
    pub const PROFILE_MEMORY: Query = query(0x8100, 5);
    pub const CURRENT_DPI_INDEX: Query = query(0x8100, 11);
}

/// 状態を変えるコマンド。応答が無くても送り直さない。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Command(Query);

pub mod c {
    use super::{Command, query};

    pub const SET_CURRENT_PROFILE: Command = Command(query(0x8100, 3));
    pub(super) const MEMORY_START: Command = Command(query(0x8100, 6));
    pub(super) const MEMORY_DATA: Command = Command(query(0x8100, 7));
    pub(super) const MEMORY_END: Command = Command(query(0x8100, 8));
    pub const SET_DPI_INDEX: Command = Command(query(0x8100, 12));
}

pub type Params = [u8; PARAMS];

pub struct Link {
    long: Box<dyn Channel>,
    /// レシーバーは「配下のマウスが居ない」という応答を短い形式で返す。
    short: Box<dyn Channel>,
    index: u8,
    /// 機能 ID → このマウスでの番号。0 は非対応。
    features: Vec<(u16, u8)>,
}

impl Link {
    pub fn new(long: Box<dyn Channel>, short: Box<dyn Channel>, index: u8) -> Self {
        Self {
            long,
            short,
            index,
            features: vec![(0x0000, 0x00)],
        }
    }

    pub fn index(&self) -> u8 {
        self.index
    }

    /// 機能の番号は機種やファームウェアで変わるので、最初に問い合わせる。
    fn feature_index(&mut self, feature: u16) -> Result<u8> {
        if let Some((_, index)) = self.features.iter().find(|(f, _)| *f == feature) {
            return Ok(*index);
        }
        let reply = self.exchange(
            0,
            q::ROOT_FEATURE.function,
            &feature.to_be_bytes(),
            ATTEMPTS,
            REPLY_TIMEOUT,
        )?;
        self.features.push((feature, reply[0]));
        Ok(reply[0])
    }

    pub fn supports(&mut self, feature: u16) -> Result<bool> {
        Ok(feature == 0 || self.feature_index(feature)? != 0)
    }

    pub fn query(&mut self, query: Query, params: &[u8]) -> Result<Params> {
        let index = self.feature_index(query.feature)?;
        if index == 0 && query.feature != 0 {
            return Err(Error::Unsupported("HID++ の機能"));
        }
        self.exchange(index, query.function, params, ATTEMPTS, REPLY_TIMEOUT)
    }

    pub fn command(&mut self, command: Command, params: &[u8]) -> Result<Params> {
        let index = self.feature_index(command.0.feature)?;
        if index == 0 {
            return Err(Error::Unsupported("HID++ の機能"));
        }
        self.exchange(index, command.0.function, params, 1, WRITE_TIMEOUT)
    }

    pub fn read_sector(&mut self, sector: u16, size: u16) -> Result<Vec<u8>> {
        let chunk = PARAMS as u16;
        let mut data = vec![0; size.into()];
        for offset in (0..size).step_by(PARAMS) {
            // 末尾をはみ出す読み出しは拒否されるので、最後は重ねて読む
            let offset = offset.min(size - chunk);
            let [a, b] = sector.to_be_bytes();
            let [c, d] = offset.to_be_bytes();
            let r = self.query(q::PROFILE_MEMORY, &[a, b, c, d])?;
            data[usize::from(offset)..][..PARAMS].copy_from_slice(&r);
        }
        Ok(data)
    }

    /// セクター全体を書き、読み戻して照合する。
    ///
    /// 途中で途切れた場合に一部だけ送り直すと位置がずれるので、最初から
    /// やり直す。中断しても CRC が合わなくなるだけで、マウスは工場出荷時の
    /// 設定で動き続ける。
    pub fn write_sector(&mut self, sector: u16, data: &[u8]) -> Result<()> {
        let mut started = false;
        let mut attempt = 1;
        loop {
            match self.try_write_sector(sector, data, &mut started) {
                Ok(()) => return Ok(()),
                // 開始を受け付けていなければ、元の内容は残っている
                Err(e) if !started => return Err(e),
                Err(_) if attempt == WRITE_ATTEMPTS => {
                    return Err(Error::WriteInterrupted(sector));
                }
                Err(_) => std::thread::sleep(WRITE_RETRY_INTERVAL),
            }
            attempt += 1;
        }
    }

    fn try_write_sector(&mut self, sector: u16, data: &[u8], started: &mut bool) -> Result<()> {
        // 0x0100 以降は工場出荷時の設定。触らない
        if sector >> 8 != 0 {
            return Err(Error::Verify(sector));
        }
        let size = data.len() as u16;
        let [a, b] = sector.to_be_bytes();
        let [c, d] = size.to_be_bytes();
        let start = self.command(c::MEMORY_START, &[a, b, 0, 0, c, d]);
        // 応答が届かなかっただけで、マウスは受け付けた可能性がある
        *started |= matches!(start, Ok(_) | Err(Error::Timeout(_)));
        start?;
        for chunk in data.chunks(PARAMS) {
            self.command(c::MEMORY_DATA, chunk)?;
        }
        self.command(c::MEMORY_END, &[])?;
        if self.read_sector(sector, size)? == data {
            Ok(())
        } else {
            Err(Error::Verify(sector))
        }
    }

    fn exchange(
        &mut self,
        feature_index: u8,
        function: u8,
        params: &[u8],
        attempts: usize,
        timeout: Duration,
    ) -> Result<Params> {
        let call = function << 4 | SOFTWARE_ID;
        let mut request = [0u8; LONG_LEN];
        request[..4].copy_from_slice(&[LONG_ID, self.index, feature_index, call]);
        request[4..4 + params.len()].copy_from_slice(params);

        let mut buf = [0u8; 64];
        for _ in 0..attempts {
            // 前回の遅れてきた応答を捨てる
            while self.long.read(&mut buf, Duration::ZERO)?.is_some() {}
            while self.short.read(&mut buf, Duration::ZERO)?.is_some() {}
            self.long.write(&request)?;
            let deadline = Instant::now() + timeout;
            while Instant::now() < deadline {
                if let Some(n) = self.short.read(&mut buf, Duration::ZERO)?
                    && let Some(reply) = parse(&request, &buf[..n])
                {
                    return reply;
                }
                if let Some(n) = self.long.read(&mut buf, Duration::from_millis(10))?
                    && let Some(reply) = parse(&request, &buf[..n])
                {
                    return reply;
                }
            }
        }
        Err(Error::Timeout(feature_index))
    }
}

/// `request` への応答なら解釈する。無関係なレポートは `None`。
fn parse(request: &[u8; LONG_LEN], reply: &[u8]) -> Option<Result<Params>> {
    let (&[id, index, kind, a, b, ..], [_, want_index, feature, call, ..]) = (reply, *request)
    else {
        return None;
    };
    if !matches!(id, SHORT_ID | LONG_ID) || index != want_index {
        return None;
    }
    match kind {
        // HID++ 1.0 のエラー。レシーバーが不在のマウスの代わりに答える
        0x8f if (a, b) == (feature, call) => Some(Err(match reply.get(5) {
            Some(1) => Error::Unsupported("HID++ 1.0 の機器"),
            _ => Error::Asleep,
        })),
        // HID++ 2.0 のエラー
        0xff if (a, b) == (feature, call) => Some(Err(Error::Rejected {
            command: feature,
            status: reply.get(5).copied().unwrap_or(0),
        })),
        _ if (kind, a) == (feature, call) => {
            let mut params = [0; PARAMS];
            let n = (reply.len() - 4).min(PARAMS);
            params[..n].copy_from_slice(&reply[4..4 + n]);
            Some(Ok(params))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request(feature: u8, call: u8) -> [u8; LONG_LEN] {
        let mut r = [0; LONG_LEN];
        r[..4].copy_from_slice(&[LONG_ID, 1, feature, call]);
        r
    }

    #[test]
    fn matches_only_own_replies() {
        let req = request(0x06, 0x1b);
        let reply = [0x11, 1, 0x06, 0x1b, 80, 8];
        assert_eq!(parse(&req, &reply).unwrap().unwrap()[..2], [80, 8]);
        // 通知 (software ID 0)、他ソフトの応答、別のマウス
        assert!(parse(&req, &[0x11, 1, 0x06, 0x10, 80, 8]).is_none());
        assert!(parse(&req, &[0x11, 1, 0x06, 0x1d, 80, 8]).is_none());
        assert!(parse(&req, &[0x11, 2, 0x06, 0x1b, 80, 8]).is_none());
        assert!(parse(&req, &[0x11, 1]).is_none());
    }

    #[test]
    fn recognises_errors() {
        let req = request(0x06, 0x1b);
        let offline = parse(&req, &[0x10, 1, 0x8f, 0x06, 0x1b, 0x09, 0]);
        assert!(matches!(offline, Some(Err(Error::Asleep))));
        let refused = parse(&req, &[0x11, 1, 0xff, 0x06, 0x1b, 0x02, 0]);
        assert!(matches!(
            refused,
            Some(Err(Error::Rejected { status: 2, .. }))
        ));
        assert!(parse(&req, &[0x11, 1, 0xff, 0x07, 0x1b, 0x02, 0]).is_none());
    }
}
