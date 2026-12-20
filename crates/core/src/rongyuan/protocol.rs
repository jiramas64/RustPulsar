//! 64 バイトのフィーチャーレポートの送受信。詳細は docs/protocol-rongyuan.md。

use crate::hid::FeatureChannel;
use crate::{Error, Result};
use std::time::{Duration, Instant};

pub const PAYLOAD: usize = 64;
/// 先頭にレポート ID (0) が付く。
const REPORT: usize = PAYLOAD + 1;

const REPLY_TIMEOUT: Duration = Duration::from_millis(300);
const POLL_INTERVAL: Duration = Duration::from_millis(1);
const ATTEMPTS: usize = 3;

/// 状態を変えないコマンド。外からは作れないので、[`q`] にあるもの以外を
/// [`Link::query`] で送ることはできない。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Query(u8);

pub mod q {
    use super::Query;

    pub const PROFILE: Query = Query(0x84);
    pub const IDENTIFY: Query = Query(0x8f);
    pub(super) const KEY_MATRIX: Query = Query(0x8a);
    pub(super) const MAGNETISM: Query = Query(0xe5);
}

/// キーごとの設定を書く。状態を変えるコマンドはこれだけを使う。
const SET_MAGNETISM: u8 = 0x65;
/// 1 件ごとの間隔。応答が無いので、処理を待つ目安として空ける。
const WRITE_INTERVAL: Duration = Duration::from_millis(if cfg!(test) { 0 } else { 30 });

/// キーごとの設定表。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Table {
    Press,
    Release,
    RapidPress,
    RapidRelease,
    BottomDeadzone,
    Mode,
}

impl Table {
    /// (表の番号, 1 キーのバイト数)
    fn layout(self) -> (u8, usize) {
        match self {
            Table::Press => (0x00, 2),
            Table::Release => (0x01, 2),
            Table::RapidPress => (0x02, 2),
            Table::RapidRelease => (0x03, 2),
            Table::BottomDeadzone => (0x06, 2),
            Table::Mode => (0x07, 1),
        }
    }
}

/// 表が持つキー位置の数。6 行 × 21 列で、実在しない位置も含む。
pub const POSITIONS: usize = 126;

pub type Payload = [u8; PAYLOAD];

pub struct Link {
    channel: Box<dyn FeatureChannel>,
}

impl Link {
    pub fn new(channel: Box<dyn FeatureChannel>) -> Self {
        Self { channel }
    }

    /// コマンド番号が応答の先頭に返ってくる、普通の問い合わせ。
    pub fn query(&mut self, query: Query) -> Result<Payload> {
        for _ in 0..ATTEMPTS {
            self.send(query.0, &[], &[])?;
            if let Some(reply) = self.wait(|r| r[0] == query.0)? {
                return Ok(reply);
            }
        }
        Err(Error::Timeout(query.0))
    }

    /// 応答に目印が無い問い合わせ。前の応答がそのまま読めてしまうことが
    /// あるので、別の問い合わせを先に済ませ、応答が変わるのを待つ。
    fn query_raw(&mut self, query: Query, params: &[u8]) -> Result<Payload> {
        for _ in 0..ATTEMPTS {
            let marker = self.query(q::PROFILE)?;
            let request = self.send(query.0, params, &[])?;
            // 未対応のコマンドは、要求がそのまま読める
            if let Some(reply) = self.wait(|r| *r != marker && *r != request)? {
                return Ok(reply);
            }
        }
        Err(Error::Timeout(query.0))
    }

    /// 全キー位置の値を読む。
    pub fn read_table(&mut self, table: Table) -> Result<Vec<u16>> {
        let (id, width) = table.layout();
        let mut bytes = Vec::new();
        for page in 0..(POSITIONS * width).div_ceil(PAYLOAD) {
            bytes.extend(self.query_raw(q::MAGNETISM, &[id, 1, page as u8])?);
        }
        Ok(bytes
            .chunks(width)
            .take(POSITIONS)
            .map(|b| u16::from(b[0]) | b.get(1).map_or(0, |&high| u16::from(high) << 8))
            .collect())
    }

    /// 1 キー分の値を書く。一連の書き込みの最後だけ `last` にすると、
    /// まとめて保存される。反映の確認は呼び出し側で行う。
    pub fn write_key(&mut self, table: Table, position: u8, value: u16, last: bool) -> Result<()> {
        if usize::from(position) >= POSITIONS {
            return Err(Error::Invalid(format!("キー位置 {position} はありません")));
        }
        let (id, width) = table.layout();
        let params = [id, 0, position, last.into()];
        self.send(SET_MAGNETISM, &params, &value.to_le_bytes()[..width])?;
        std::thread::sleep(WRITE_INTERVAL);
        Ok(())
    }

    /// 基本レイヤーのキー割り当て。1 キー 4 バイト。
    pub fn read_key_matrix(&mut self, profile: u8) -> Result<Vec<[u8; 4]>> {
        if profile > 3 {
            return Err(Error::Invalid("プロファイルは 1〜4 です".into()));
        }
        let mut bytes = Vec::new();
        for page in 0..(POSITIONS * 4).div_ceil(PAYLOAD) {
            bytes.extend(self.query_raw(q::KEY_MATRIX, &[profile, 0xff, page as u8, 0])?);
        }
        let (keys, _) = bytes.as_chunks::<4>();
        Ok(keys[..POSITIONS].to_vec())
    }

    /// `params` は 6 バイトまで。`data` はチェックサムの後ろに続く。
    fn send(&mut self, command: u8, params: &[u8], data: &[u8]) -> Result<Payload> {
        let mut report = [0; REPORT];
        report[1] = command;
        report[2..2 + params.len()].copy_from_slice(params);
        report[8] = checksum(&report[1..8]);
        report[9..9 + data.len()].copy_from_slice(data);
        self.channel.send(&report)?;
        let (_, payload) = report.split_at(1);
        Ok(payload.try_into().expect("長さは固定"))
    }

    fn wait(&mut self, accept: impl Fn(&Payload) -> bool) -> Result<Option<Payload>> {
        let deadline = Instant::now() + REPLY_TIMEOUT;
        while Instant::now() < deadline {
            let mut buf = [0; REPORT];
            let n = self.channel.receive(&mut buf)?;
            if n == REPORT
                && let Some(payload) = buf[1..].first_chunk()
                && accept(payload)
            {
                return Ok(Some(*payload));
            }
            std::thread::sleep(POLL_INTERVAL);
        }
        Ok(None)
    }
}

/// 先頭 7 バイトの和の反転。
pub fn checksum(head: &[u8]) -> u8 {
    !head.iter().fold(0u8, |sum, b| sum.wrapping_add(*b))
}
