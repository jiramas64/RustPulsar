//! RongYuan 製ファームウェアのキーボードを調べる読み取り専用ツール。

use rustpulsar_core::hid::{self, HidChannel};
use rustpulsar_core::rongyuan::protocol::{Link, Table, q};
use std::time::Instant;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let all = hid::enumerate()?;
    let target = all
        .iter()
        .find(|i| (i.vid, i.usage_page, i.usage) == (0x3151, 0xffff, 2))
        .ok_or("対象のキーボードがありません")?;
    println!("{:04x}:{:04x} {}", target.vid, target.pid, target.product);
    let mut link = Link::new(Box::new(HidChannel::open(target)?));
    for (name, query) in [("identify", q::IDENTIFY), ("profile", q::PROFILE)] {
        match link.query(query) {
            Ok(r) => {
                let hex: Vec<_> = r[..24].iter().map(|b| format!("{b:02x}")).collect();
                println!("{name:9} {}", hex.join(" "));
            }
            Err(e) => println!("{name:9} {e}"),
        }
    }
    let profile = link.query(q::PROFILE)?[1];
    let start = Instant::now();
    println!("key matrix");
    for (i, row) in link.read_key_matrix(profile)?.chunks(6).enumerate() {
        let cells: Vec<_> = row
            .iter()
            .map(|k| format!("{:02x}{:02x}{:02x}{:02x}", k[0], k[1], k[2], k[3]))
            .collect();
        println!("  {:3}: {}", i * 6, cells.join(" "));
    }
    for table in [
        Table::Mode,
        Table::Press,
        Table::Release,
        Table::RapidPress,
        Table::RapidRelease,
        Table::BottomDeadzone,
    ] {
        println!("{table:?}");
        for (i, row) in link.read_table(table)?.chunks(18).enumerate() {
            let cells: Vec<_> = row.iter().map(|v| format!("{v:4}")).collect();
            println!("  {:3}: {}", i * 18, cells.join(" "));
        }
    }
    println!("{} ms", start.elapsed().as_millis());
    Ok(())
}
