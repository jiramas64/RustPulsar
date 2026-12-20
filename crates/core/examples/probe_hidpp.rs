//! Logitech (HID++ 2.0) のマウスを調べる読み取り専用ツール。

use rustpulsar_core::hid::{self, HidChannel};
use rustpulsar_core::logitech::protocol::{DIRECT, Link, Query, q};

fn hex(bytes: &[u8]) -> String {
    let parts: Vec<_> = bytes.iter().map(|b| format!("{b:02x}")).collect();
    parts.join(" ")
}

fn show(link: &mut Link, name: &str, query: Query, params: &[u8]) {
    match link.query(query, params) {
        Ok(r) => println!("    {name:16} {}", hex(&r)),
        Err(e) => println!("    {name:16} {e}"),
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let all = hid::enumerate()?;
    let find = |pid, usage| {
        all.iter()
            .find(|i| (i.vid, i.pid, i.usage_page, i.usage) == (0x046d, pid, 0xff00, usage))
    };
    for long in all
        .iter()
        .filter(|i| (i.vid, i.usage_page, i.usage) == (0x046d, 0xff00, 2))
    {
        let Some(short) = find(long.pid, 1) else {
            continue;
        };
        println!("{:04x}:{:04x} {}", long.vid, long.pid, long.product);
        for index in [DIRECT, 1, 2, 3, 4, 5, 6] {
            let mut link = Link::new(
                Box::new(HidChannel::open(long)?),
                Box::new(HidChannel::open(short)?),
                index,
            );
            match link.query(q::ROOT_PING, &[0, 0, 0x5a]) {
                Ok(r) => println!("  [{index:02x}] HID++ {}.{}", r[0], r[1]),
                Err(e) => {
                    println!("  [{index:02x}] {e}");
                    continue;
                }
            }
            let count = link.query(q::FEATURE_COUNT, &[])?[0];
            let mut features = Vec::new();
            for i in 1..=count {
                let r = link.query(q::FEATURE_ID, &[i])?;
                features.push(format!("{:02x}{:02x}", r[0], r[1]));
            }
            println!("    features {}", features.join(" "));
            show(&mut link, "name length", q::NAME_LENGTH, &[]);
            show(&mut link, "name", q::NAME_CHARS, &[0]);
            show(&mut link, "name+16", q::NAME_CHARS, &[16]);
            show(&mut link, "type", q::DEVICE_TYPE, &[]);
            for entity in 0..4 {
                show(&mut link, "firmware", q::FIRMWARE_INFO, &[entity]);
            }
            show(&mut link, "battery level", q::BATTERY_LEVEL, &[]);
            show(&mut link, "battery voltage", q::BATTERY_VOLTAGE, &[]);
            show(&mut link, "unified caps", q::UNIFIED_BATTERY_CAPS, &[]);
            show(&mut link, "unified battery", q::UNIFIED_BATTERY, &[]);
            show(&mut link, "dpi list", q::DPI_LIST, &[0]);
            show(&mut link, "dpi", q::DPI, &[0]);
            show(&mut link, "rate list", q::RATE_LIST, &[]);
            show(&mut link, "rate", q::RATE, &[]);
            show(&mut link, "profiles info", q::PROFILES_INFO, &[]);
            show(&mut link, "profiles mode", q::PROFILES_MODE, &[]);
            show(&mut link, "current profile", q::CURRENT_PROFILE, &[]);
            show(&mut link, "current dpi idx", q::CURRENT_DPI_INDEX, &[]);
            for (sector, len) in [(0u16, 32u16), (1, 256), (0x0101, 256)] {
                for offset in (0..len).step_by(16) {
                    // 末尾 16 バイトより先は読めない (セクターが 255 バイトの機種がある)
                    let offset = offset.min(255 - 16);
                    let [a, b] = sector.to_be_bytes();
                    let [c, d] = offset.to_be_bytes();
                    let name = format!("{sector:04x}+{offset:02x}");
                    show(&mut link, &name, q::PROFILE_MEMORY, &[a, b, c, d]);
                }
            }
        }
    }
    Ok(())
}
