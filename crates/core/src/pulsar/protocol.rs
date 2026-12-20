//! 17 バイトレポートの組み立てと送受信。詳細は docs/protocol.md。

use crate::hid::Channel;
use crate::{Error, Result};
use std::time::{Duration, Instant};

pub const REPORT_ID: u8 = 0x08;
/// 25a7 の X2 Wireless は、0x08 で送った要求に 0x09 で答える。
pub const REPORT_ID_ARESON: u8 = 0x09;
pub const REPORT_LEN: usize = 17;
/// 1 レポートで運べるデータ長。
pub const CHUNK: usize = 10;

pub type Report = [u8; REPORT_LEN];

pub mod cmd {
    pub const IDENTIFY: u8 = 0x01;
    pub const STATUS: u8 = 0x03;
    pub const POWER: u8 = 0x04;
    pub const MEM_WRITE: u8 = 0x07;
    pub const MEM_READ: u8 = 0x08;
    // 0x09 は工場出荷時リセット。誤送信を避けるため定義しない。
    pub const PROFILE_GET: u8 = 0x0e;
    pub const PROFILE_SET: u8 = 0x0f;
    pub const FIRMWARE: u8 = 0x12;
}

const REPLY_TIMEOUT: Duration = Duration::from_millis(400);
const ATTEMPTS: usize = 3;

/// `0x55 - 総和`。レポート末尾とメモリ上の各レコードの両方で使われる。
pub fn checksum(bytes: &[u8]) -> u8 {
    bytes.iter().fold(0x55, |acc: u8, b| acc.wrapping_sub(*b))
}

pub fn build(command: u8, addr: u16, len: u8, data: &[u8]) -> Report {
    let mut r = [0; REPORT_LEN];
    r[0] = REPORT_ID;
    r[1] = command;
    r[3..5].copy_from_slice(&addr.to_be_bytes());
    r[5] = len;
    r[6..6 + data.len()].copy_from_slice(data);
    r[16] = checksum(&r[..16]);
    r
}

/// `request` への応答かどうか。マウスは DPI ボタン操作などで 0x0a の
/// 通知を勝手に送ってくるので、無関係なレポートは読み飛ばす必要がある。
fn answers(reply_ids: &[u8], request: &Report, reply: &[u8]) -> bool {
    // Windows では、コレクションの宣言長まで 0 で埋めて渡されることがある
    reply.len() >= REPORT_LEN
        && reply_ids.contains(&reply[0])
        && reply[1] == request[1]
        && checksum(&reply[..16]) == reply[16]
        // メモリ読み出しはアドレスと長さがそのまま返る
        && (request[1] != cmd::MEM_READ || reply[3..6] == request[3..6])
}

pub struct Link {
    channel: Box<dyn Channel>,
    reply_ids: &'static [u8],
}

impl Link {
    /// `reply_ids` は応答として受け取るレポート ID。
    pub fn new(channel: Box<dyn Channel>, reply_ids: &'static [u8]) -> Self {
        Self { channel, reply_ids }
    }

    /// コマンドを送り、対応する応答を待つ。
    pub fn request(&mut self, command: u8, addr: u16, len: u8, data: &[u8]) -> Result<Report> {
        let request = build(command, addr, len, data);
        let mut buf = [0u8; 64];
        for _ in 0..ATTEMPTS {
            // 前回の遅れてきた応答を今回のものと取り違えないよう捨てておく
            while self.channel.read(&mut buf, Duration::ZERO)?.is_some() {}
            self.channel.write(&request)?;
            let deadline = Instant::now() + REPLY_TIMEOUT;
            loop {
                let left = deadline.saturating_duration_since(Instant::now());
                if left.is_zero() {
                    break;
                }
                let Some(n) = self.channel.read(&mut buf, left)? else {
                    break;
                };
                if answers(self.reply_ids, &request, &buf[..n]) {
                    let reply: Report = buf[..REPORT_LEN].try_into().expect("長さは確認済み");
                    if reply[2] != 0 {
                        return Err(Error::Rejected {
                            command,
                            status: reply[2],
                        });
                    }
                    return Ok(reply);
                }
            }
        }
        Err(Error::Timeout(command))
    }

    pub fn query(&mut self, command: u8) -> Result<Report> {
        self.request(command, 0, 0, &[])
    }

    pub fn read_memory(&mut self, start: u16, len: usize) -> Result<Vec<u8>> {
        let mut out = Vec::with_capacity(len);
        while out.len() < len {
            let n = CHUNK.min(len - out.len());
            let reply = self.request(cmd::MEM_READ, start + out.len() as u16, n as u8, &[])?;
            out.extend_from_slice(&reply[6..6 + n]);
        }
        Ok(out)
    }

    pub fn write_memory(&mut self, start: u16, data: &[u8]) -> Result<()> {
        for (i, chunk) in data.chunks(CHUNK).enumerate() {
            let addr = start + (i * CHUNK) as u16;
            self.request(cmd::MEM_WRITE, addr, chunk.len() as u8, chunk)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checksum_matches_captures() {
        // 公式ソフトのキャプチャにある電源イベント: 末尾 0xf9
        let mut r = [0u8; 16];
        (r[0], r[1], r[5], r[6]) = (0x08, 0x0a, 0x0a, 0x40);
        assert_eq!(checksum(&r), 0xf9);
        assert_eq!(checksum(&[0x27, 0x27, 0x00]), 0x07);
    }

    #[test]
    fn events_and_other_addresses_are_not_replies() {
        let answers = |q: &Report, r: &Report| super::answers(&[REPORT_ID], q, r);
        let request = build(cmd::MEM_READ, 0x0a, 10, &[]);
        assert!(answers(&request, &build(cmd::MEM_READ, 0x0a, 10, &[1; 10])));
        assert!(!answers(
            &request,
            &build(cmd::MEM_READ, 0x14, 10, &[1; 10])
        ));
        assert!(!answers(&request, &build(0x0a, 0, 10, &[1])));
        let mut broken = build(cmd::MEM_READ, 0x0a, 10, &[1; 10]);
        broken[7] ^= 1;
        assert!(!answers(&request, &broken));
    }

    #[test]
    fn areson_replies_use_another_report_id() {
        // 公開資料にある、25a7:fa7b から読んだ先頭 10 バイトの応答
        let reply = [
            0x09, 0x08, 0, 0, 0, 0x0a, 0x01, 0x54, 0x04, 0x51, 0, 0x55, 0, 0x55, 0, 0x55, 0x91,
        ];
        let request = build(cmd::MEM_READ, 0, 10, &[]);
        assert!(answers(&[REPORT_ID, REPORT_ID_ARESON], &request, &reply));
        assert!(!answers(&[REPORT_ID], &request, &reply));
        let mut padded = [0; 49];
        padded[..REPORT_LEN].copy_from_slice(&reply);
        assert!(answers(&[REPORT_ID_ARESON], &request, &padded));
    }
}
