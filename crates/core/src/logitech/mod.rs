//! Logitech のゲーミングマウス (HID++ 2.0)。
//!
//! 読み取りは HID++ 2.0 のマウス全般、書き込みは本体メモリの並びを実機で
//! 確かめた機種だけに対応する。変えられるのは DPI とポーリングレート。

pub mod protocol;

use crate::driver::{Device, Driver, Mouse};
use crate::hid::{HidChannel, HidInterface};
use crate::model::{
    Access, Battery, Capabilities, Connection, DeviceInfo, DpiSettings, DpiStage, Settings,
};
use crate::{Error, Result};
use protocol::{DIRECT, Link, c, q};
use std::time::Duration;

const VID: u16 = 0x046d;
const USAGE_PAGE: u16 = 0xff00;
const USAGE_SHORT: u16 = 1;
const USAGE_LONG: u16 = 2;

pub struct HidppDriver;

impl Driver for HidppDriver {
    fn id(&self) -> &'static str {
        "logitech"
    }

    fn detect(&self, interfaces: &[HidInterface]) -> Vec<Device> {
        let collection = |usage| {
            interfaces
                .iter()
                .filter(move |i| (i.vid, i.usage_page, i.usage) == (VID, USAGE_PAGE, usage))
        };
        collection(USAGE_LONG)
            .filter_map(|long| {
                let index = match long.pid >> 8 {
                    0xc0 => DIRECT,
                    // LIGHTSPEED レシーバーのマウスは 1 番。複数台を登録できる
                    // Unifying などの 2 番以降は扱わない
                    0xc5 => 1,
                    _ => return None, // キーボードなど
                };
                let short = collection(USAGE_SHORT)
                    .find(|s| (s.pid, s.interface) == (long.pid, long.interface))?;
                Some(Device {
                    driver: &HidppDriver,
                    name: display_name(&long.product),
                    interfaces: vec![long.clone(), short.clone()],
                    index,
                })
            })
            .collect()
    }

    fn open(&self, device: &Device) -> Result<Box<dyn Mouse>> {
        let [long, short] = &device.interfaces[..] else {
            return Err(Error::NotFound);
        };
        let link = Link::new(
            Box::new(HidChannel::open(long)?),
            Box::new(HidChannel::open(short)?),
            device.index,
        );
        Ok(Box::new(HidppMouse::connect(link, long.pid)?))
    }
}

/// 初代 Superlight が名乗る名前。旧機種と紛らわしいので表示では使わない。
const SUPERLIGHT: &str = "PRO X Wireless";

fn display_name(reported: &str) -> String {
    match reported.trim() {
        SUPERLIGHT => "Logitech G PRO X SUPERLIGHT".into(),
        name => format!("Logitech {name}"),
    }
}

struct HidppMouse {
    link: Link,
    info: DeviceInfo,
    caps: Capabilities,
    /// 本体メモリの設定で動いているときだけ `Some`。`None` なら PC 側の
    /// ソフトが制御しているか、読み方の分からない機種。
    onboard: Option<Onboard>,
}

#[derive(Clone, Copy)]
struct Onboard {
    sector_size: u16,
    rom_profiles: u8,
}

struct Profile {
    sector: u16,
    is_active: bool,
    data: Vec<u8>,
    settings: Settings,
}

impl HidppMouse {
    fn connect(mut link: Link, pid: u16) -> Result<Self> {
        link.query(q::ROOT_PING, &[]).map_err(|e| match e {
            Error::Timeout(_) => Error::Asleep,
            e => e,
        })?;
        // レシーバーにはキーボードもつながる。3: マウス、5: トラックボール
        if !matches!(link.query(q::DEVICE_TYPE, &[])?[0], 3 | 5) {
            return Err(Error::NotFound);
        }
        let reported = read_name(&mut link)?;
        let mut info = DeviceInfo {
            name: display_name(&reported),
            vid: VID,
            pid,
            connection: if link.index() == DIRECT {
                Connection::Wired
            } else {
                Connection::Wireless
            },
            firmware: optional(read_firmware(&mut link))?.flatten(),
            model_id: Some(reported.clone()),
            access: Access::ReadOnly,
            beta: false,
        };

        let polling_rates = match optional(link.query(q::RATE_LIST, &[]))? {
            // ビット n が (n + 1) ms 間隔への対応を表す
            Some(r) => (0..8)
                .rev()
                .filter(|n| r[0] >> n & 1 != 0)
                .map(|n| 1000 / (n + 1))
                .collect(),
            None => Vec::new(),
        };
        let mut caps = Capabilities {
            profiles: 1,
            link_max_polling: polling_rates.last().copied().unwrap_or(1000),
            polling_rates,
            max_dpi_stages: 1,
            dpi_min: 1,
            dpi_max: u16::MAX.into(),
            dpi_step: 1,
            ..Default::default()
        };
        if let Some(r) = optional(link.query(q::DPI_LIST, &[0]))? {
            (caps.dpi_min, caps.dpi_max, caps.dpi_step) = parse_dpi_list(&r[1..]);
        }

        let onboard = match optional(link.query(q::PROFILES_INFO, &[]))? {
            // r[1] は設定の並びの版。6 以降は項目の位置が違う
            Some(r) if (1..=5).contains(&r[1]) && r[3] > 0 => {
                let sector_size = u16::from_be_bytes([r[7], r[8]]);
                let in_use = link.query(q::PROFILES_MODE, &[])?[0] == 1;
                // 並びを実機で確かめた機種だけに書き込む
                if reported == SUPERLIGHT && r[..3] == [1, 4, 1] && sector_size == 255 {
                    info.access = if in_use {
                        Access::Full
                    } else {
                        Access::SoftwareControlled
                    };
                }
                (in_use && sector_size >= 32).then(|| {
                    caps.profiles = r[3];
                    caps.max_dpi_stages = 5;
                    Onboard {
                        sector_size,
                        rom_profiles: r[4],
                    }
                })
            }
            _ => None,
        };
        Ok(Self {
            link,
            info,
            caps,
            onboard,
        })
    }

    /// 使用中のプロファイルのセクター番号。上位バイトが 1 なら工場出荷時の領域。
    fn active_sector(&mut self) -> Result<u16> {
        let r = self.link.query(q::CURRENT_PROFILE, &[])?;
        Ok(u16::from_be_bytes([r[0], r[1]]))
    }

    fn check_profile(&self, profile: u8) -> Result<()> {
        if profile < self.caps.profiles {
            Ok(())
        } else {
            Err(Error::Invalid(format!(
                "プロファイルは 1〜{} です",
                self.caps.profiles
            )))
        }
    }

    /// 書き込みを受け付けてよい状態なら、本体メモリの情報を返す。
    fn writable(&self) -> Result<Onboard> {
        match (self.info.access, self.onboard) {
            (Access::Full, Some(onboard)) => Ok(onboard),
            (Access::SoftwareControlled, _) => Err(Error::SoftwareControlled),
            _ => Err(Error::ReadOnly),
        }
    }

    fn load_profile(&mut self, profile: u8, onboard: Onboard) -> Result<Profile> {
        let size = onboard.sector_size;
        let active = self.active_sector()?;
        let is_active = active & 0xff == u16::from(profile) + 1;
        let sector = if is_active {
            active
        } else {
            u16::from(profile) + 1
        };
        let data = match self.link.read_sector(sector, size) {
            Ok(data) if sector >> 8 != 0 || crc_ok(&data) => data,
            // 一度も書かれていない領域は、拒否する機種とゴミを返す機種がある。
            // マウスもこの場合は工場出荷時の設定で動く
            Ok(_) | Err(Error::Rejected { .. }) => {
                let rom = if profile < onboard.rom_profiles {
                    profile
                } else {
                    0
                };
                self.link.read_sector(0x0101 + u16::from(rom), size)?
            }
            Err(e) => return Err(e),
        };
        let mut settings = parse_profile(&data);
        // DPI ボタンで切り替えた段は、既定の段とは別に管理されている
        if is_active && let Some(dpi) = &mut settings.dpi {
            let stage = usize::from(self.link.query(q::CURRENT_DPI_INDEX, &[])?[0]);
            if stage < dpi.stages.len() {
                dpi.active = stage;
            }
        }
        Ok(Profile {
            sector,
            is_active,
            data,
            settings,
        })
    }

    /// 保存した内容を、いまの動作に反映させる。
    fn reload(&mut self, sector: u16, stage: usize) -> Result<()> {
        self.link
            .command(c::SET_CURRENT_PROFILE, &sector.to_be_bytes())?;
        // 読み込み直すと既定の段に戻る
        self.link.command(c::SET_DPI_INDEX, &[stage as u8])?;
        Ok(())
    }

    /// 反映には少し時間がかかるので、待ちながら確かめる。
    fn wait_until_applied(&mut self, wanted: &Settings) -> Result<()> {
        let wanted_dpi = wanted.dpi.as_ref().map(|d| d.stages[d.active].dpi);
        for _ in 0..10 {
            let live = self.read_live()?;
            let dpi = live.dpi.map(|d| d.stages[d.active].dpi);
            if live.polling_hz == wanted.polling_hz && dpi == wanted_dpi {
                return Ok(());
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        Err(Error::NotApplied)
    }

    /// いま効いている値。
    fn read_live(&mut self) -> Result<Settings> {
        let dpi = optional(self.link.query(q::DPI, &[0]))?.map(|r| DpiSettings {
            stages: vec![DpiStage {
                dpi: u16::from_be_bytes([r[1], r[2]]).into(),
                color: None,
            }],
            active: 0,
        });
        let polling_hz = optional(self.link.query(q::RATE, &[]))?.and_then(|r| rate_hz(r[0]));
        Ok(Settings {
            polling_hz,
            dpi,
            ..Default::default()
        })
    }
}

/// 機種が持たない機能は、エラーではなく「無し」として扱う。
fn optional<T>(result: Result<T>) -> Result<Option<T>> {
    match result {
        Ok(v) => Ok(Some(v)),
        Err(Error::Unsupported(_)) => Ok(None),
        Err(e) => Err(e),
    }
}

fn read_name(link: &mut Link) -> Result<String> {
    let len = link.query(q::NAME_LENGTH, &[])?[0];
    let mut name = Vec::new();
    while name.len() < len.into() {
        name.extend(link.query(q::NAME_CHARS, &[name.len() as u8])?);
    }
    name.truncate(len.into());
    Ok(String::from_utf8_lossy(&name)
        .trim_end_matches('\0')
        .to_owned())
}

/// 部品ごとに版がある。本体のもの (種別 0) を「MPM 25.02.B0023」の形で返す。
fn read_firmware(link: &mut Link) -> Result<Option<String>> {
    let count = link.query(q::FIRMWARE_COUNT, &[])?[0];
    for entity in 0..count {
        let r = link.query(q::FIRMWARE_INFO, &[entity])?;
        if r[0] & 0x0f == 0 {
            let prefix = String::from_utf8_lossy(&r[1..4]).into_owned();
            return Ok(Some(format!(
                "{} {:02x}.{:02x}.B{:02x}{:02x}",
                prefix.trim(),
                r[4],
                r[5],
                r[6],
                r[7]
            )));
        }
    }
    Ok(None)
}

/// (最小, 最大, 刻み)。値の列挙と「最小, 0xe000 + 刻み, 最大」の範囲指定がある。
fn parse_dpi_list(bytes: &[u8]) -> (u32, u32, u32) {
    let (mut min, mut max, mut step) = (u32::MAX, 0, 1);
    for &pair in bytes.as_chunks::<2>().0 {
        match u32::from(u16::from_be_bytes(pair)) {
            0 => break,
            v @ 0xe001.. => step = v - 0xe000,
            v => (min, max) = (min.min(v), max.max(v)),
        }
    }
    if max == 0 {
        return (1, u16::MAX.into(), 1);
    }
    (min, max, step)
}

fn rate_hz(interval_ms: u8) -> Option<u32> {
    1000u32.checked_div(interval_ms.into())
}

fn parse_profile(data: &[u8]) -> Settings {
    let stages: Vec<_> = data[3..13]
        .as_chunks::<2>()
        .0
        .iter()
        .map(|&b| u16::from_le_bytes(b))
        .take_while(|dpi| !matches!(dpi, 0 | 0xffff))
        .map(|dpi| DpiStage {
            dpi: dpi.into(),
            color: None,
        })
        .collect();
    let default_stage = usize::from(data[1]);
    Settings {
        polling_hz: rate_hz(data[0]),
        dpi: (!stages.is_empty()).then(|| DpiSettings {
            active: default_stage.min(stages.len() - 1),
            stages,
        }),
        ..Default::default()
    }
}

/// `data` を `desired` に合わせて書き換え、書き換え後の設定を返す。
/// 触るのは該当する項目だけで、ボタン割り当てなどはそのまま残る。
fn edit_profile(
    data: &mut [u8],
    current: &Settings,
    desired: &Settings,
    caps: &Capabilities,
) -> Result<Settings> {
    let others = Settings {
        polling_hz: None,
        dpi: None,
        ..desired.clone()
    };
    if others != Settings::default() {
        return Err(Error::Unsupported("DPI とポーリングレート以外の項目"));
    }
    let mut after = current.clone();
    if let Some(hz) = desired.polling_hz
        && desired.polling_hz != current.polling_hz
    {
        if !caps.polling_rates.contains(&hz) {
            return Err(Error::Invalid(format!(
                "選べるポーリングレートは {:?} Hz です",
                caps.polling_rates
            )));
        }
        data[0] = (1000 / hz) as u8;
        after.polling_hz = Some(hz);
    }
    if let Some(dpi) = &desired.dpi
        && desired.dpi != current.dpi
    {
        let count = dpi.stages.len();
        if !(1..=caps.max_dpi_stages).contains(&count) {
            return Err(Error::Invalid(format!(
                "DPI は 1〜{} 段です",
                caps.max_dpi_stages
            )));
        }
        if dpi.active >= count {
            return Err(Error::Invalid(format!(
                "使用する DPI は 1〜{count} 段目です"
            )));
        }
        let (min, max, step) = (caps.dpi_min, caps.dpi_max, caps.dpi_step);
        for stage in &dpi.stages {
            if stage.color.is_some() {
                return Err(Error::Unsupported("DPI の色"));
            }
            if !(min..=max).contains(&stage.dpi) || (stage.dpi - min) % step != 0 {
                return Err(Error::Invalid(format!(
                    "DPI は {min}〜{max} の {step} 刻みです"
                )));
            }
        }
        for i in 0..5 {
            // 0 は未使用の段
            let value = dpi.stages.get(i).map_or(0, |s| s.dpi as u16);
            data[3 + 2 * i..][..2].copy_from_slice(&value.to_le_bytes());
        }
        let last = (count - 1) as u8;
        // 段を選び直したときだけ、電源投入時の段も変える
        if current.dpi.as_ref().map(|d| d.active) != Some(dpi.active) {
            data[1] = dpi.active as u8;
        }
        data[1] = data[1].min(last);
        // 一時切替の段。5 以上は「無し」なので触らない
        if data[2] < 5 {
            data[2] = data[2].min(last);
        }
        after.dpi = Some(dpi.clone());
    }
    let crc = crc(&data[..data.len() - 2]).to_be_bytes();
    let end = data.len();
    data[end - 2..].copy_from_slice(&crc);
    Ok(after)
}

/// 末尾 2 バイトが、それより前の CRC。
fn crc_ok(sector: &[u8]) -> bool {
    let (body, stored) = sector.split_at(sector.len() - 2);
    stored == crc(body).to_be_bytes()
}

/// CRC-16/CCITT (初期値 0xffff)。
fn crc(body: &[u8]) -> u16 {
    body.iter().fold(0xffffu16, |crc, &byte| {
        (0..8).fold(crc ^ u16::from(byte) << 8, |crc, _| {
            crc << 1 ^ if crc & 0x8000 != 0 { 0x1021 } else { 0 }
        })
    })
}

/// 電圧しか返さない機種のための放電曲線。間は直線で補う。
fn percent_from_voltage(mv: u16) -> u8 {
    const CURVE: [(i32, i32); 13] = [
        (4186, 100),
        (4067, 90),
        (3989, 80),
        (3922, 70),
        (3859, 60),
        (3811, 50),
        (3778, 40),
        (3751, 30),
        (3717, 20),
        (3671, 10),
        (3646, 5),
        (3579, 2),
        (3500, 0),
    ];
    let mv = i32::from(mv).clamp(3500, 4186);
    for pair in CURVE.windows(2) {
        let [(v1, p1), (v0, p0)] = [pair[0], pair[1]];
        if mv >= v0 {
            return (p0 + (p1 - p0) * (mv - v0) / (v1 - v0)) as u8;
        }
    }
    0
}

impl Mouse for HidppMouse {
    fn info(&self) -> &DeviceInfo {
        &self.info
    }

    fn capabilities(&self) -> &Capabilities {
        &self.caps
    }

    fn battery(&mut self) -> Result<Battery> {
        if let Some(r) = optional(self.link.query(q::UNIFIED_BATTERY, &[]))? {
            let has_percent = self.link.query(q::UNIFIED_BATTERY_CAPS, &[])?[1] & 2 != 0;
            let percent = match r[1] {
                _ if has_percent => r[0].min(100),
                // 段階しか分からない機種では、おおよその値にする
                8 => 90,
                4 => 50,
                2 => 20,
                _ => 5,
            };
            return Ok(Battery {
                percent,
                charging: matches!(r[2], 1 | 2),
                millivolts: None,
            });
        }
        if let Some(r) = optional(self.link.query(q::BATTERY_VOLTAGE, &[]))? {
            let mv = u16::from_be_bytes([r[0], r[1]]);
            return Ok(Battery {
                percent: percent_from_voltage(mv),
                charging: r[2] & 0x80 != 0,
                millivolts: Some(mv),
            });
        }
        let r = self.link.query(q::BATTERY_LEVEL, &[])?;
        Ok(Battery {
            percent: r[0].min(100),
            charging: matches!(r[2], 1 | 2 | 4),
            millivolts: None,
        })
    }

    fn active_profile(&mut self) -> Result<u8> {
        if self.onboard.is_none() {
            return Ok(0);
        }
        Ok((self.active_sector()? as u8).saturating_sub(1))
    }

    fn set_active_profile(&mut self, profile: u8) -> Result<()> {
        let onboard = self.writable()?;
        self.check_profile(profile)?;
        if self.active_profile()? == profile {
            return Ok(());
        }
        // セクター 0 は [セクター番号 2 バイト, 有効, 0xff] の一覧
        let directory = self.link.read_sector(0, onboard.sector_size)?;
        let sector = u16::from(profile) + 1;
        let [a, b] = sector.to_be_bytes();
        let enabled = crc_ok(&directory)
            && directory
                .as_chunks::<4>()
                .0
                .iter()
                .any(|e| e[..2] == [a, b] && e[2] == 1);
        if !enabled {
            return Err(Error::Invalid(format!(
                "プロファイル {sector} はマウス側で無効になっているため、使用できません"
            )));
        }
        self.link.command(c::SET_CURRENT_PROFILE, &[a, b])?;
        if self.active_profile()? != profile {
            return Err(Error::NotApplied);
        }
        Ok(())
    }

    fn read_settings(&mut self, profile: u8) -> Result<Settings> {
        self.check_profile(profile)?;
        match self.onboard {
            Some(onboard) => Ok(self.load_profile(profile, onboard)?.settings),
            None => self.read_live(),
        }
    }

    fn write_settings(&mut self, profile: u8, settings: &Settings) -> Result<()> {
        let onboard = self.writable()?;
        self.check_profile(profile)?;
        let before = self.load_profile(profile, onboard)?;
        let mut data = before.data.clone();
        let after = edit_profile(&mut data, &before.settings, settings, &self.caps)?;
        if after == before.settings {
            return Ok(());
        }
        if before.sector >> 8 != 0 {
            return Err(Error::Invalid(
                "マウスが工場出荷時の設定で動作しているため、変更できません".into(),
            ));
        }
        // 段の選択だけが変わり、保存値は元から一致していることがある
        if data != before.data {
            self.link.write_sector(before.sector, &data)?;
        }
        if before.is_active {
            let stage = after.dpi.as_ref().map_or(0, |d| d.active);
            self.reload(before.sector, stage)?;
            self.wait_until_applied(&after)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hid::Channel;
    use std::collections::{HashMap, VecDeque};
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    /// 実機 (G PRO X SUPERLIGHT、ファームウェア MPM 25.02.B0023) の応答を返す。
    struct Fake {
        /// (機能 ID, 関数番号) → 応答
        replies: HashMap<(u16, u8), Vec<u8>>,
        sectors: HashMap<u16, Vec<u8>>,
        /// 書き込み中の (セクター, 長さ, 受け取った内容)
        writing: Option<(u16, usize, Vec<u8>)>,
        /// 残り回数だけ、書き込みデータへの応答を失う
        lost_replies: usize,
        writes: usize,
        online: bool,
        long: VecDeque<Vec<u8>>,
        short: VecDeque<Vec<u8>>,
    }

    struct End {
        fake: Arc<Mutex<Fake>>,
        is_long: bool,
    }

    const FEATURES: [u16; 9] = [
        0, 0x0001, 0x0003, 0x0005, 0x1001, 0x1004, 0x8100, 0x8060, 0x2201,
    ];

    impl Fake {
        fn set_stage(&mut self, stage: Option<u8>) {
            let active = self.replies[&(0x8100, 4)].clone();
            let data = &self.sectors[&u16::from_be_bytes([active[0], active[1]])];
            let stage = stage.unwrap_or(data[1]);
            let at = 3 + 2 * usize::from(stage);
            let dpi = vec![0, data[at + 1], data[at]];
            let rate = vec![data[0]];
            self.replies.insert((0x2201, 2), dpi);
            self.replies.insert((0x8060, 1), rate);
            self.replies.insert((0x8100, 11), vec![stage]);
        }
    }

    impl Channel for End {
        fn write(&mut self, r: &[u8]) -> Result<()> {
            assert!(self.is_long && r.len() == 20 && r[0] == 0x11);
            let mut f = self.fake.lock().unwrap();
            let f = &mut *f;
            if !f.online {
                f.short.push_back(vec![0x10, r[1], 0x8f, r[2], r[3], 9, 0]);
                return Ok(());
            }
            let feature = FEATURES[usize::from(r[2])];
            let function = r[3] >> 4;
            let body = match (feature, function) {
                (0, 0) => {
                    let wanted = u16::from_be_bytes([r[4], r[5]]);
                    let known = f.replies.keys().any(|(id, _)| *id == wanted);
                    let index = FEATURES.iter().position(|id| *id == wanted && known);
                    Some(vec![index.unwrap_or(0) as u8])
                }
                (0, 1) => Some(vec![4, 2, r[6]]),
                (0x8100, 5) => {
                    let sector = u16::from_be_bytes([r[4], r[5]]);
                    let at = usize::from(u16::from_be_bytes([r[6], r[7]]));
                    f.sectors
                        .get(&sector)
                        .and_then(|s| s.get(at..at + 16))
                        .map(<[u8]>::to_vec)
                }
                (0x8100, 3) => {
                    // 読み込み直すと、保存した値が効き、既定の段に戻る
                    f.replies.insert((0x8100, 4), r[4..6].to_vec());
                    f.set_stage(None);
                    Some(vec![])
                }
                (0x8100, 6) => {
                    let sector = u16::from_be_bytes([r[4], r[5]]);
                    let size = u16::from_be_bytes([r[8], r[9]]).into();
                    assert!(sector < 0x100);
                    f.writing = Some((sector, size, Vec::new()));
                    Some(vec![])
                }
                (0x8100, 7) => {
                    f.writing.as_mut().unwrap().2.extend(&r[4..]);
                    if f.lost_replies > 0 {
                        f.lost_replies -= 1;
                        return Ok(());
                    }
                    Some(vec![])
                }
                (0x8100, 8) => {
                    let (sector, size, mut data) = f.writing.take().unwrap();
                    data.truncate(size);
                    f.sectors.insert(sector, data);
                    f.writes += 1;
                    Some(vec![])
                }
                (0x8100, 12) => {
                    f.set_stage(Some(r[4]));
                    Some(vec![])
                }
                key => f.replies.get(&key).cloned(),
            };
            // 電池の通知が割り込んでも取り違えないこと
            f.long.push_back(vec![0x11, r[1], r[2], 0, 99, 99, 99]);
            let mut reply = match body {
                Some(body) => [&[0x11, r[1], r[2], r[3]], &body[..]].concat(),
                None => vec![0x11, r[1], 0xff, r[2], r[3], 2],
            };
            reply.resize(20, 0);
            f.long.push_back(reply);
            Ok(())
        }

        fn read(&mut self, buf: &mut [u8], _: Duration) -> Result<Option<usize>> {
            let mut f = self.fake.lock().unwrap();
            let queue = if self.is_long {
                &mut f.long
            } else {
                &mut f.short
            };
            Ok(queue.pop_front().map(|r| {
                buf[..r.len()].copy_from_slice(&r);
                r.len()
            }))
        }
    }

    fn superlight() -> Arc<Mutex<Fake>> {
        // プロファイル 1 の全内容。末尾の CRC も実機のもの
        let mut sector = vec![0xff; 255];
        sector[..13].copy_from_slice(&[1, 0, 0, 0x90, 1, 0x20, 3, 0, 0, 0, 0, 0, 0]);
        sector[0x11] = 0;
        for at in [0x20, 0x60] {
            for i in 0..5 {
                sector[at + 4 * i..][..4].copy_from_slice(&[0x80, 1, 0, 1 << i]);
            }
        }
        sector[0xa0..0xd0].fill(0);
        for (i, c) in b"PROFILE_NAME_DEFAULT".iter().enumerate() {
            sector[0xa0 + 2 * i] = *c;
        }
        sector[253..].copy_from_slice(&[0x44, 0x63]);
        let mut rom = vec![0xff; 255];
        rom[..13].copy_from_slice(&[1, 1, 0, 0x90, 1, 0x20, 3, 0x40, 6, 0x80, 0xc, 0, 0x19]);

        let replies: [((u16, u8), &[u8]); 15] = [
            ((0x0003, 0), &[2]),
            ((0x0003, 1), &[0, b'M', b'P', b'M', 0x25, 0x02, 0x00, 0x23]),
            ((0x0005, 0), &[14]),
            ((0x0005, 1), b"PRO X Wireless"),
            ((0x0005, 2), &[3]),
            ((0x1004, 0), &[0x0f, 0x07, 1]),
            ((0x1004, 1), &[43, 4, 1, 1]),
            ((0x2201, 1), &[0, 0, 0x64, 0xe0, 0x32, 0x64, 0]),
            ((0x2201, 2), &[0, 0x01, 0x90, 0x03, 0x20]),
            ((0x8060, 0), &[0x8b]),
            ((0x8060, 1), &[1]),
            ((0x8100, 0), &[1, 4, 1, 5, 1, 5, 16, 0, 0xff]),
            ((0x8100, 2), &[1]),
            ((0x8100, 4), &[0, 1]),
            ((0x8100, 11), &[0]),
        ];
        Arc::new(Mutex::new(Fake {
            replies: replies.map(|(k, v)| (k, v.to_vec())).into(),
            sectors: [(1, sector), (0x0101, rom)].into(),
            writing: None,
            lost_replies: 0,
            writes: 0,
            online: true,
            long: VecDeque::new(),
            short: VecDeque::new(),
        }))
    }

    fn connect(fake: &Arc<Mutex<Fake>>, index: u8) -> Result<HidppMouse> {
        let end = |is_long| {
            Box::new(End {
                fake: fake.clone(),
                is_long,
            })
        };
        HidppMouse::connect(Link::new(end(true), end(false), index), 0xc094)
    }

    fn dpi(s: &Settings) -> (Vec<u32>, usize) {
        let d = s.dpi.as_ref().unwrap();
        (d.stages.iter().map(|s| s.dpi).collect(), d.active)
    }

    #[test]
    fn reads_superlight() {
        let fake = superlight();
        let mut mouse = connect(&fake, DIRECT).unwrap();
        assert_eq!(mouse.info().name, "Logitech G PRO X SUPERLIGHT");
        assert_eq!(mouse.info().connection, Connection::Wired);
        assert_eq!(mouse.info().firmware.as_deref(), Some("MPM 25.02.B0023"));
        let caps = mouse.capabilities();
        assert_eq!(caps.polling_rates, [125, 250, 500, 1000]);
        assert_eq!(
            (caps.dpi_min, caps.dpi_max, caps.dpi_step),
            (100, 25600, 50)
        );
        assert_eq!(caps.profiles, 5);
        let battery = mouse.battery().unwrap();
        assert_eq!((battery.percent, battery.charging), (43, true));

        assert_eq!(mouse.active_profile().unwrap(), 0);
        let s = mouse.read_settings(0).unwrap();
        assert_eq!(s.polling_hz, Some(1000));
        assert_eq!(dpi(&s), (vec![400, 800], 0));
        // DPI ボタンで 2 段目に切り替えた状態
        let mut f = fake.lock().unwrap();
        f.replies.insert((0x8100, 11), vec![1]);
        drop(f);
        assert_eq!(dpi(&mouse.read_settings(0).unwrap()).1, 1);
    }

    #[test]
    fn unused_or_corrupt_profiles_fall_back_to_rom() {
        let fake = superlight();
        let mut mouse = connect(&fake, 1).unwrap();
        assert_eq!(mouse.info().connection, Connection::Wireless);
        let rom = (vec![400, 800, 1600, 3200, 6400], 1);
        // セクター 2 は読み出しを拒否される
        assert_eq!(dpi(&mouse.read_settings(1).unwrap()), rom);
        let corrupt = vec![0x11; 255];
        fake.lock().unwrap().sectors.insert(2, corrupt);
        assert_eq!(dpi(&mouse.read_settings(1).unwrap()), rom);
        assert!(mouse.read_settings(5).is_err());
    }

    #[test]
    fn host_mode_shows_live_values() {
        let fake = superlight();
        fake.lock().unwrap().replies.insert((0x8100, 2), vec![2]);
        let mut mouse = connect(&fake, 1).unwrap();
        assert_eq!(mouse.capabilities().profiles, 1);
        let s = mouse.read_settings(0).unwrap();
        assert_eq!((dpi(&s), s.polling_hz), ((vec![400], 0), Some(1000)));
    }

    #[test]
    fn reports_offline_and_non_mice() {
        let fake = superlight();
        fake.lock().unwrap().online = false;
        assert!(matches!(connect(&fake, 1), Err(Error::Asleep)));
        fake.lock().unwrap().online = true;
        fake.lock().unwrap().replies.insert((0x0005, 2), vec![0]);
        assert!(matches!(connect(&fake, 1), Err(Error::NotFound)));
    }

    #[test]
    fn voltage_only_battery() {
        let fake = superlight();
        let mut f = fake.lock().unwrap();
        f.replies.retain(|(id, _), _| *id != 0x1004);
        f.replies.insert((0x1001, 0), vec![0x0e, 0xe3, 0x80]); // 3811 mV
        drop(f);
        let battery = connect(&fake, 1).unwrap().battery().unwrap();
        assert_eq!((battery.percent, battery.charging), (50, true));
        assert_eq!(percent_from_voltage(5000), 100);
        assert_eq!(percent_from_voltage(3000), 0);
        assert_eq!(percent_from_voltage(3794), 44);
    }

    fn want(polling_hz: Option<u32>, stages: &[u32], active: usize) -> Settings {
        Settings {
            polling_hz,
            dpi: (!stages.is_empty()).then(|| DpiSettings {
                stages: stages
                    .iter()
                    .map(|&dpi| DpiStage { dpi, color: None })
                    .collect(),
                active,
            }),
            ..Default::default()
        }
    }

    #[test]
    fn writes_only_what_changed() {
        let fake = superlight();
        let before = fake.lock().unwrap().sectors[&1].clone();
        let mut mouse = connect(&fake, 1).unwrap();
        mouse
            .write_settings(0, &want(Some(500), &[400, 850, 1600], 1))
            .unwrap();
        let s = mouse.read_settings(0).unwrap();
        assert_eq!(
            (dpi(&s), s.polling_hz),
            ((vec![400, 850, 1600], 1), Some(500))
        );
        {
            let f = fake.lock().unwrap();
            let after = &f.sectors[&1];
            assert!(crc_ok(after));
            assert_eq!(after[0x0d..253], before[0x0d..253]);
            // いまの動作にも反映される
            assert_eq!(f.replies[&(0x2201, 2)], [0, 0x03, 0x52]);
            assert_eq!(f.replies[&(0x8060, 1)], [2]);
        }
        // 段を減らすと、使わない段は 0 で埋める
        mouse.write_settings(0, &want(None, &[800], 0)).unwrap();
        assert_eq!(dpi(&mouse.read_settings(0).unwrap()), (vec![800], 0));
        // 元に戻すと、1 バイトも違わない
        mouse
            .write_settings(0, &want(Some(1000), &[400, 800], 0))
            .unwrap();
        assert_eq!(fake.lock().unwrap().sectors[&1], before);
        // 変更が無ければ書かない
        let writes = fake.lock().unwrap().writes;
        mouse
            .write_settings(0, &want(Some(1000), &[400, 800], 0))
            .unwrap();
        assert_eq!(fake.lock().unwrap().writes, writes);
    }

    #[test]
    fn editing_values_keeps_the_current_stage() {
        let fake = superlight();
        fake.lock().unwrap().set_stage(Some(1)); // 既定は 1 段目のまま
        let mut mouse = connect(&fake, 1).unwrap();
        mouse
            .write_settings(0, &want(None, &[400, 900], 1))
            .unwrap();
        assert_eq!(dpi(&mouse.read_settings(0).unwrap()), (vec![400, 900], 1));
        assert_eq!(fake.lock().unwrap().sectors[&1][1], 0);
    }

    #[test]
    fn editing_another_profile_leaves_the_active_one() {
        let fake = superlight();
        let mut mouse = connect(&fake, 1).unwrap();
        let before = mouse.read_settings(0).unwrap();
        mouse.write_settings(4, &want(Some(125), &[], 0)).unwrap();
        assert_eq!(mouse.read_settings(4).unwrap().polling_hz, Some(125));
        assert_eq!(mouse.active_profile().unwrap(), 0);
        assert_eq!(mouse.read_settings(0).unwrap(), before);
    }

    #[test]
    fn interrupted_writes_start_over() {
        let fake = superlight();
        fake.lock().unwrap().lost_replies = 1;
        let mut mouse = connect(&fake, 1).unwrap();
        mouse.write_settings(0, &want(Some(250), &[], 0)).unwrap();
        assert!(crc_ok(&fake.lock().unwrap().sectors[&1]));
        assert_eq!(mouse.read_settings(0).unwrap().polling_hz, Some(250));

        fake.lock().unwrap().lost_replies = 100;
        let result = mouse.write_settings(0, &want(Some(500), &[], 0));
        assert!(matches!(result, Err(Error::WriteInterrupted(1))));
    }

    #[test]
    fn rejects_bad_values_without_writing() {
        let fake = superlight();
        let mut mouse = connect(&fake, 1).unwrap();
        let mut debounce = want(None, &[], 0);
        debounce.debounce_ms = Some(1);
        for bad in [
            want(Some(2000), &[], 0),
            want(None, &[410], 0),
            want(None, &[50], 0),
            want(None, &[25650], 0),
            want(None, &[400, 800], 2),
            want(None, &[100, 200, 300, 400, 500, 600], 0),
            debounce,
        ] {
            assert!(mouse.write_settings(0, &bad).is_err(), "{bad:?}");
        }
        assert!(mouse.write_settings(5, &want(Some(500), &[], 0)).is_err());
        assert_eq!(fake.lock().unwrap().writes, 0);
    }

    #[test]
    fn switches_only_to_enabled_profiles() {
        let fake = superlight();
        let mut directory = vec![0xff; 255];
        directory[..12].copy_from_slice(&[0, 1, 1, 0xff, 0, 2, 0, 0xff, 0, 3, 1, 0xff]);
        let crc = crc(&directory[..253]).to_be_bytes();
        directory[253..].copy_from_slice(&crc);
        let rom = fake.lock().unwrap().sectors[&0x0101].clone();
        fake.lock()
            .unwrap()
            .sectors
            .extend([(0, directory), (3, rom)]);
        let mut mouse = connect(&fake, 1).unwrap();
        assert!(matches!(
            mouse.set_active_profile(1),
            Err(Error::Invalid(_))
        ));
        assert_eq!(mouse.active_profile().unwrap(), 0);
        mouse.set_active_profile(2).unwrap();
        assert_eq!(mouse.active_profile().unwrap(), 2);
    }

    #[test]
    fn refuses_unverified_models_and_host_mode() {
        let change = want(Some(500), &[], 0);
        let fake = superlight();
        fake.lock()
            .unwrap()
            .replies
            .insert((0x0005, 1), b"G502 X PLUS   ".to_vec());
        let mut other = connect(&fake, 1).unwrap();
        assert_eq!(other.info().access, Access::ReadOnly);
        assert!(matches!(
            other.write_settings(0, &change),
            Err(Error::ReadOnly)
        ));
        assert!(matches!(other.set_active_profile(0), Err(Error::ReadOnly)));

        let fake = superlight();
        fake.lock().unwrap().replies.insert((0x8100, 2), vec![2]);
        let mut hosted = connect(&fake, 1).unwrap();
        assert!(matches!(
            hosted.write_settings(0, &change),
            Err(Error::SoftwareControlled)
        ));
        assert_eq!(fake.lock().unwrap().writes, 0);
    }
}
