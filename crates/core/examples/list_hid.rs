//! 接続中の HID コレクションを一覧表示する。デバイスとの通信はしない。
//! 引数に VID を渡すと絞り込む。例: `list_hid 046d`

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let vid = match std::env::args().nth(1) {
        Some(v) => Some(u16::from_str_radix(&v, 16)?),
        None => None,
    };
    for i in rustpulsar_core::hid::enumerate()? {
        if vid.is_none_or(|v| v == i.vid) {
            println!(
                "{:04x}:{:04x} if{} {:04x}/{:04x} [{}] {}",
                i.vid,
                i.pid,
                i.interface,
                i.usage_page,
                i.usage,
                i.product,
                i.path.to_string_lossy()
            );
        }
    }
    Ok(())
}
