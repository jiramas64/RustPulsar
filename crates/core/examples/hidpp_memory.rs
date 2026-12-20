//! Logitech マウスの本体メモリを、解釈せずそのまま保存・復元する。
//!
//! ```text
//! hidpp_memory save <ファイル>                  プロファイルの一覧と全プロファイルを保存
//! hidpp_memory diff <ファイル>                  保存した内容と今の内容を比べる
//! hidpp_memory restore <ファイル> <セクター>    1 セクターだけ書き戻す
//! ```

use rustpulsar_core::discover;
use rustpulsar_core::hid::HidChannel;
use rustpulsar_core::logitech::protocol::{Link, q};
use std::fmt::Write;

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

fn connect() -> Result<(Link, u16, u16)> {
    for device in discover()?.iter().filter(|d| d.driver.id() == "logitech") {
        let mut link = Link::new(
            Box::new(HidChannel::open(&device.interfaces[0])?),
            Box::new(HidChannel::open(&device.interfaces[1])?),
            device.index,
        );
        if link.query(q::ROOT_PING, &[]).is_ok() {
            let info = link.query(q::PROFILES_INFO, &[])?;
            let size = u16::from_be_bytes([info[7], info[8]]);
            return Ok((link, info[3].into(), size));
        }
    }
    Err("応答する Logitech マウスがありません".into())
}

fn load(file: &str) -> Result<Vec<(u16, Vec<u8>)>> {
    let mut sectors = Vec::new();
    for line in std::fs::read_to_string(file)?.lines() {
        let Some((sector, hex)) = line.split_once(": ") else {
            continue;
        };
        let bytes = hex
            .split(' ')
            .map(|b| u8::from_str_radix(b, 16))
            .collect::<std::result::Result<_, _>>()?;
        sectors.push((u16::from_str_radix(sector, 16)?, bytes));
    }
    Ok(sectors)
}

fn main() -> Result<()> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    let args: Vec<_> = args.iter().map(String::as_str).collect();
    let (mut link, profiles, size) = connect()?;
    match args[..] {
        ["save", file] => {
            let mut out = String::new();
            for sector in 0..=profiles {
                match link.read_sector(sector, size) {
                    Ok(data) => {
                        let hex: Vec<_> = data.iter().map(|b| format!("{b:02x}")).collect();
                        writeln!(out, "{sector:04x}: {}", hex.join(" "))?;
                    }
                    Err(e) => writeln!(out, "# {sector:04x} は読めない ({e})")?,
                }
            }
            // 取り違えて唯一の控えを失わないよう、上書きはしない
            let mut f = std::fs::File::create_new(file)?;
            std::io::Write::write_all(&mut f, out.as_bytes())?;
            print!("{out}");
        }
        ["diff", file] => {
            for (sector, saved) in load(file)? {
                let now = link.read_sector(sector, size)?;
                let changed: Vec<_> = (0..saved.len())
                    .filter(|&i| now.get(i) != Some(&saved[i]))
                    .map(|i| format!("{i:02x}:{:02x}->{:02x}", saved[i], now[i]))
                    .collect();
                println!(
                    "{sector:04x}: 違い {} 件 {}",
                    changed.len(),
                    changed.join(" ")
                );
            }
        }
        ["restore", file, sector] => {
            let sector: u16 = sector.parse()?;
            let (_, data) = load(file)?
                .into_iter()
                .find(|(s, d)| *s == sector && d.len() == usize::from(size))
                .ok_or("そのセクターは保存されていません")?;
            link.write_sector(sector, &data)?;
            println!("セクター {sector} を書き戻しました");
        }
        _ => {
            return Err(
                "使い方: save <ファイル> | diff <ファイル> | restore <ファイル> <セクター>".into(),
            );
        }
    }
    Ok(())
}
