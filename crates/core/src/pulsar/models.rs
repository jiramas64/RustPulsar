//! 機種表。出典と確度は docs/protocol.md を参照。

use crate::model::{Button, Capabilities, Connection, LiftOff};

pub const VID_PULSAR: u16 = 0x3710;
/// 旧世代 (Xlite V3 など) の VID。同じチップを使う他社製品とも共有されている。
pub const VID_NORDIC: u16 = 0x3554;
/// 初期の X2 Wireless の一部が使う、無線チップのメーカーの VID。他社製品にも多い。
pub const VID_ARESON: u16 = 0x25a7;

/// メモリ配置の世代。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Family {
    /// Xlite V3 / X2 V2 / X2H / X2A など
    V3,
    /// X2 / X3 CrazyLight
    CrazyLight,
    /// Feinmann F01 Noctua Edition。CrazyLight と同じ並びだが DPI の表が別にある
    Noctua,
    /// VID 25a7 の X2 Wireless。V3 と同じ並びで、応答のレポート ID が違う
    Areson,
}

/// USB 上の接続口。機種ではなくケーブル・ドングルの種類を表す。
pub struct Port {
    pub vid: u16,
    pub pid: u16,
    pub label: &'static str,
    pub connection: Connection,
    pub max_polling: u32,
}

use Connection::{Wired, Wireless};

const PID_NOCTUA_WIRED: u16 = 0x7507;
const PID_NOCTUA_DONGLE: u16 = 0x5504;

#[rustfmt::skip]
pub const PORTS: &[Port] = &[
    Port { vid: VID_PULSAR, pid: 0x3507, label: "X3 CrazyLight (有線)",     connection: Wired,    max_polling: 1000 },
    Port { vid: VID_PULSAR, pid: 0x3527, label: "X3 LHD CrazyLight (有線)", connection: Wired,    max_polling: 1000 },
    Port { vid: VID_PULSAR, pid: 0x3414, label: "X2 CrazyLight (有線)",     connection: Wired,    max_polling: 1000 },
    Port { vid: VID_PULSAR, pid: 0x5406, label: "CrazyLight 8K ドングル",   connection: Wireless, max_polling: 8000 },
    Port { vid: VID_PULSAR, pid: PID_NOCTUA_WIRED,  label: "Feinmann F01 Noctua (有線)",     connection: Wired,    max_polling: 8000 },
    Port { vid: VID_PULSAR, pid: PID_NOCTUA_DONGLE, label: "Feinmann F01 Noctua ドングル",   connection: Wireless, max_polling: 8000 },
    Port { vid: VID_NORDIC, pid: 0xf507, label: "Pulsar (有線)",            connection: Wired,    max_polling: 1000 },
    Port { vid: VID_NORDIC, pid: 0xf508, label: "Pulsar 1K ドングル",       connection: Wireless, max_polling: 1000 },
    Port { vid: VID_NORDIC, pid: 0xf509, label: "Pulsar 4K ドングル",       connection: Wireless, max_polling: 4000 },
    Port { vid: VID_ARESON, pid: 0xfa7b, label: "X2 Wireless など (25a7 有線)", connection: Wired,    max_polling: 1000 },
    Port { vid: VID_ARESON, pid: 0xfa7c, label: "X2 Wireless など (25a7 ドングル)", connection: Wireless, max_polling: 1000 },
];

pub fn port(vid: u16, pid: u16) -> Option<&'static Port> {
    PORTS.iter().find(|p| p.vid == vid && p.pid == pid)
}

const CID_V3: u8 = 0x06;
const CID_CRAZYLIGHT: u8 = 0x57;

/// 世代を決める。2 つ目が `false` なら推測なので、書き込んではいけない。
pub fn identify(vid: u16, pid: u16, cid: u8, mid: u8) -> (Family, bool) {
    let named = model_name(cid, mid).is_some();
    match (vid, pid, cid) {
        // Noctua の cid / mid は資料に無いが、USB ID が専用なのでそちらで決める。
        // ドングルに別の機種がつながっていれば、その機種として扱う。
        (VID_PULSAR, PID_NOCTUA_WIRED, _) => (Family::Noctua, true),
        (VID_PULSAR, PID_NOCTUA_DONGLE, _) if !named => (Family::Noctua, true),
        // USB ID が他社製品と共通なので、Pulsar の番号を返したものだけ信用する
        (VID_ARESON, ..) => (Family::Areson, cid == CID_V3 && named),
        (_, _, CID_V3) => (Family::V3, true),
        (_, _, CID_CRAZYLIGHT) => (Family::CrazyLight, true),
        (VID_PULSAR, ..) => (Family::CrazyLight, false),
        _ => (Family::V3, false),
    }
}

/// 実機で読み書きを確かめた組み合わせ。
pub fn is_verified(cid: u8, mid: u8, pid: u16) -> bool {
    (cid, mid) == (CID_CRAZYLIGHT, 0x14) && matches!(pid, 0x3507 | 0x5406)
}

pub fn model_name(cid: u8, mid: u8) -> Option<&'static str> {
    Some(match (cid, mid) {
        (CID_CRAZYLIGHT, 0x03) => "X2 CrazyLight",
        (CID_CRAZYLIGHT, 0x14) => "X3 CrazyLight",
        (CID_CRAZYLIGHT, 0x68) => "X3 LHD CrazyLight Medium",
        (CID_V3, 0x01) => "Xlite Wireless",
        (CID_V3, 0x02) => "Xlite Mini Wireless",
        (CID_V3, 0x03) => "X2 Mini Wireless",
        (CID_V3, 0x04) => "X2 Wireless",
        (CID_V3, 0x05) => "X2 Mini Bruce Lee",
        (CID_V3, 0x06) => "X2 Bruce Lee",
        (CID_V3, 0x07) => "Xlite V3",
        (CID_V3, 0x08) => "X2A Wireless",
        (CID_V3, 0x09) => "X2A Mini Wireless",
        (CID_V3, 0x0a) => "X2 V2 Wireless",
        (CID_V3, 0x0b) => "X2 V2 Mini Wireless",
        (CID_V3, 0x0c) => "X2H Wireless",
        (CID_V3, 0x0d) => "X2H Mini Wireless",
        (CID_V3, 0x0e) => "Xlite V3 Mini",
        (CID_V3, 0x0f) => "Xlite V3 Large",
        (CID_V3, 0x10) => "Xlite V3 Custom Optical",
        (CID_V3, 0x11) => "Xlite V3 Custom Mech",
        (CID_V3, 0x12 | 0x14) => "X2 Custom Optical",
        (CID_V3, 0x13 | 0x15) => "X2 Custom Mech",
        _ => return None,
    })
}

/// 右側面にもサイドボタンがある機種。他機種の同じ領域は別用途なので触らない。
fn has_right_side_buttons(family: Family, mid: u8) -> bool {
    family == Family::V3 && matches!(mid, 0x08 | 0x09 | 0x12 | 0x13)
}

pub fn capabilities(family: Family, mid: u8, link_max: u32) -> Capabilities {
    let mut buttons = vec![
        Button::Left,
        Button::Right,
        Button::Middle,
        Button::Back,
        Button::Forward,
    ];
    if family != Family::Areson {
        buttons.push(Button::Dpi);
    }
    if has_right_side_buttons(family, mid) {
        buttons.extend([Button::RightBack, Button::RightForward]);
    }
    // CrazyLight は有線で読んでもドングル用の 8000 Hz が保存されている。接続で
    // 選択肢を絞ると元の値に戻せなくなるので、保存できる値はすべて出す。
    let max_polling = match family {
        Family::CrazyLight | Family::Noctua => 8000,
        Family::V3 | Family::Areson => link_max,
    };
    let polling_rates = [125, 250, 500, 1000, 2000, 4000, 8000]
        .into_iter()
        .filter(|hz| *hz <= max_polling)
        .collect();
    let common = Capabilities {
        profiles: 4,
        polling_rates,
        link_max_polling: link_max,
        buttons,
        ..Default::default()
    };
    match family {
        Family::CrazyLight => Capabilities {
            max_dpi_stages: 6,
            dpi_min: 10,
            dpi_max: 32000,
            dpi_step: 10,
            lift_off: vec![LiftOff(7), LiftOff(10), LiftOff(20)],
            debounce_max_ms: Some(20),
            sleep_max_secs: Some(1800),
            ..common
        },
        Family::Noctua => Capabilities {
            max_dpi_stages: 6,
            dpi_min: 50,
            dpi_max: 42000,
            dpi_step: 1,
            lift_off: (7..=17).map(LiftOff).collect(),
            debounce_max_ms: Some(20),
            sleep_max_secs: Some(1800),
            ..common
        },
        // スリープは資料で確かめられていないので扱わない
        Family::Areson => Capabilities {
            max_dpi_stages: 4,
            dpi_min: 50,
            dpi_max: 26000,
            dpi_step: 50,
            lift_off: vec![LiftOff(10), LiftOff(20)],
            debounce_max_ms: Some(20),
            ..common
        },
        Family::V3 => Capabilities {
            max_dpi_stages: 4,
            dpi_min: 50,
            dpi_max: 26000,
            dpi_step: 50,
            lift_off: vec![LiftOff(10), LiftOff(20)],
            debounce_max_ms: Some(30),
            sleep_max_secs: Some(600),
            ..common
        },
    }
}
