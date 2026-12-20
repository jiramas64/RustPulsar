//! 未知の機種を調べるための読み取り専用ツール。
//! 既知の問い合わせコマンドだけを送り、応答と設定メモリを 16 進で表示する。

use rustpulsar_core::hid::{self, HidChannel};
use rustpulsar_core::pulsar::protocol::{Link, cmd};
use std::time::Instant;

fn hex(bytes: &[u8]) -> String {
    let parts: Vec<_> = bytes.iter().map(|b| format!("{b:02x}")).collect();
    parts.join(" ")
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    for i in hid::enumerate()? {
        if !matches!(i.vid, 0x3710 | 0x3554 | 0x25a7) || i.usage_page != 0xff02 || i.usage != 2 {
            continue;
        }
        println!(
            "{:04x}:{:04x} {} (interface {})",
            i.vid, i.pid, i.product, i.interface
        );
        let mut link = Link::new(Box::new(HidChannel::open(&i)?), &[0x08, 0x09]);
        for (name, command) in [
            ("status", cmd::STATUS),
            ("power", cmd::POWER),
            ("profile", cmd::PROFILE_GET),
            ("firmware", cmd::FIRMWARE),
        ] {
            match link.query(command) {
                Ok(r) => println!("  {name:9} {}", hex(&r)),
                Err(e) => println!("  {name:9} {e}"),
            }
        }
        match link.request(cmd::IDENTIFY, 0, 8, &[0x5f, 0x5f, 0x32, 0x5d]) {
            Ok(r) => println!("  identify  {}", hex(&r)),
            Err(e) => println!("  identify  {e}"),
        }
        let t = Instant::now();
        let memory = link.read_memory(0, 0x200)?;
        println!("  512 バイトを {:?} で読み出し", t.elapsed());
        for (n, row) in memory.chunks(16).enumerate() {
            println!("  {:04x}: {}", n * 16, hex(row));
        }
    }
    Ok(())
}
