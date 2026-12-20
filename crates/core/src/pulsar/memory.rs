//! 設定メモリの読み解きと、変更点から書き込み内容を作る処理。通信はしない。
//!
//! メモリ上の値はすべてチェックサム付き。チェックサムが合わない項目は
//! 「この機種には無い、または配置が違う」とみなして `None` にし、書き込みも拒む。

use super::models::Family;
use super::protocol::checksum;
use crate::model::*;
use crate::{Error, Result};

/// 読み出す範囲。0xb8 (スリープのチェックサム) までを含む。
pub const SIZE: usize = 0xba;

mod addr {
    pub const POLLING: u16 = 0x00;
    pub const DPI_COUNT: u16 = 0x02;
    pub const DPI_ACTIVE: u16 = 0x04;
    pub const LIFT_OFF: u16 = 0x0a;
    pub const DPI_STAGES: u16 = 0x0c;
    pub const DPI_COLORS: u16 = 0x2c;
    pub const LED_EFFECT: u16 = 0x4c;
    pub const LED_BRIGHTNESS: u16 = 0x4e;
    pub const LED_SPEED: u16 = 0x50;
    pub const LED_ENABLED: u16 = 0x52;
    pub const BUTTONS: u16 = 0x60;
    pub const DEBOUNCE: u16 = 0xa9;
    pub const MOTION_SYNC: u16 = 0xab;
    /// CrazyLight では公式ソフトが SLEEP と同じ値を書く。V3 では用途不明。
    pub const SLEEP_MIRROR: u16 = 0xad;
    pub const ANGLE_SNAP: u16 = 0xaf;
    pub const RIPPLE: u16 = 0xb1;
    pub const TURBO: u16 = 0xb5;
    pub const SLEEP: u16 = 0xb7;
    /// キー割り当ての本体。ボタン 1 つにつき 32 バイト。
    pub const SHORTCUTS: u16 = 0x100;
}

pub const SHORTCUT_LEN: usize = 32;
const BUTTON_SHORTCUT: u8 = 0x05;
const BUTTON_MACRO: u8 = 0x06;

const POLLING_CODES: [(u32, u8); 7] = [
    (1000, 0x01),
    (500, 0x02),
    (250, 0x04),
    (125, 0x08),
    (2000, 0x10),
    (4000, 0x20),
    (8000, 0x40),
];
const LIFT_OFF_CODES: &[(LiftOff, u8)] =
    &[(LiftOff(10), 0x01), (LiftOff(20), 0x02), (LiftOff(7), 0x03)];
/// 0.1 mm 刻み。これより大きい符号も保存はされるが、公式ソフトは使わない。
#[rustfmt::skip]
const LIFT_OFF_CODES_NOCTUA: &[(LiftOff, u8)] = &[
    (LiftOff(7), 1), (LiftOff(8), 2), (LiftOff(9), 3), (LiftOff(10), 4),
    (LiftOff(11), 5), (LiftOff(12), 6), (LiftOff(13), 7), (LiftOff(14), 8),
    (LiftOff(15), 9), (LiftOff(16), 10), (LiftOff(17), 11),
];

fn lift_off_codes(family: Family) -> &'static [(LiftOff, u8)] {
    match family {
        Family::Noctua => LIFT_OFF_CODES_NOCTUA,
        _ => LIFT_OFF_CODES,
    }
}

fn code_of<K: PartialEq, V: Copy>(table: &[(K, V)], key: &K) -> Option<V> {
    table.iter().find(|(k, _)| k == key).map(|(_, v)| *v)
}

fn key_of<K: Copy, V: PartialEq>(table: &[(K, V)], code: &V) -> Option<K> {
    table.iter().find(|(_, v)| v == code).map(|(k, _)| *k)
}

// ---- DPI ----

/// DPI の刻みは範囲で変わる。(mode, 刻み, 基準, この mode で表す上限)
type DpiMode = (u8, u32, u32, u32);
const DPI_MODES_V3: &[DpiMode] = &[(0, 50, 1, u32::MAX)];
const DPI_MODES_CRAZYLIGHT: &[DpiMode] = &[
    (0, 10, 1, 10_240),
    (2, 50, 201, 25_600),
    (3, 100, 201, u32::MAX),
];

fn dpi_modes(family: Family) -> &'static [DpiMode] {
    match family {
        Family::V3 | Family::Areson => DPI_MODES_V3,
        Family::CrazyLight => DPI_MODES_CRAZYLIGHT,
        Family::Noctua => unreachable!("専用の DPI 表を使う"),
    }
}

/// Noctua だけにある DPI の表。0x0c にも値はあるが、センサーはこちらを使う。
const NOCTUA_DPI: u16 = 0x1b00;
const NOCTUA_DPI_LEN: usize = 6;
const NOCTUA_DPI_STAGES: usize = 6;

/// 先頭の領域とは別に読む必要がある、DPI の表の範囲。
pub fn dpi_table_range(family: Family) -> Option<(u16, usize)> {
    (family == Family::Noctua).then_some((NOCTUA_DPI, NOCTUA_DPI_LEN * NOCTUA_DPI_STAGES))
}

/// `[X 下位, X 上位, Y 下位, Y 上位, 0, checksum]`。値は DPI - 1。
/// X と Y が違う設定は 1 つの値で表せず、書き戻すと壊すので読めない扱いにする。
fn decode_noctua_dpi(raw: &[u8]) -> Option<u32> {
    let [xl, xh, yl, yh, 0, sum] = *raw else {
        return None;
    };
    let same = (xl, xh) == (yl, yh) && checksum(&raw[..5]) == sum;
    same.then(|| u32::from(u16::from_le_bytes([xl, xh])) + 1)
}

fn encode_noctua_dpi(dpi: u32) -> [u8; 5] {
    let [lo, hi] = ((dpi - 1) as u16).to_le_bytes();
    [lo, hi, lo, hi, 0]
}

/// 4 ビット値を 2 ビット回転する。2 回で元に戻る。
fn rot2(nibble: u8) -> u8 {
    ((nibble << 2) | (nibble >> 2)) & 0x0f
}

fn decode_dpi(family: Family, raw: [u8; 3]) -> Option<u32> {
    let high = rot2(raw[2] & 0x0f);
    let (mode, page) = (high >> 2, u32::from(high & 3));
    let (_, step, base, _) = dpi_modes(family).iter().find(|m| m.0 == mode)?;
    Some((u32::from(raw[0]) + base + 256 * page) * step)
}

/// その範囲で表せる最も近い値に丸めて符号化する。
fn encode_dpi(family: Family, dpi: u32) -> [u8; 3] {
    let pick = |v: u32| {
        *dpi_modes(family)
            .iter()
            .find(|m| v <= m.3)
            .expect("最後の mode は上限なし")
    };
    let round = |v: u32, step: u32| (v + step / 2) / step * step;
    let rounded = round(dpi, pick(dpi).1);
    // 丸めた結果が細かい mode の上限に乗ったら、その mode で表す
    let (mode, step, base, _) = pick(rounded);
    let index = rounded / step - base;
    let nibble = rot2(mode << 2 | (index / 256) as u8);
    let low = (index % 256) as u8;
    [low, low, nibble << 4 | nibble]
}

// ---- ボタン ----

fn slot(button: Button) -> u16 {
    match button {
        Button::Left => 0,
        Button::Right => 1,
        Button::Middle => 2,
        Button::Back => 3,
        Button::Forward => 4,
        Button::Dpi => 5,
        Button::RightBack => 6,
        Button::RightForward => 7,
    }
}

fn button_addr(button: Button) -> u16 {
    addr::BUTTONS + 4 * slot(button)
}

const CLICK_CODES: [(Click, u8); 5] = [
    (Click::Left, 0x01),
    (Click::Right, 0x02),
    (Click::Middle, 0x04),
    (Click::Back, 0x08),
    (Click::Forward, 0x10),
];
const DPI_ACTION_CODES: [(DpiAction, u8); 3] = [
    (DpiAction::Loop, 0x01),
    (DpiAction::Up, 0x02),
    (DpiAction::Down, 0x03),
];

const PRESS: u8 = 0x80;
const RELEASE: u8 = 0x40;
const EVENT_MODIFIER: u8 = 0x00;
const EVENT_KEY: u8 = 0x01;
const EVENT_CONSUMER: u8 = 0x02;

/// `[件数, (種別, 値 lo, 値 hi)…, checksum]` を 0xff で 32 バイトに埋めたもの。
/// 押下を順に、解放を逆順に並べる。
fn encode_shortcut(events: &[(u8, u16)]) -> Vec<u8> {
    let mut out = vec![2 * events.len() as u8];
    let mut push = |flag: u8, (kind, value): (u8, u16)| {
        out.push(flag | kind);
        out.extend_from_slice(&value.to_le_bytes());
    };
    events.iter().for_each(|e| push(PRESS, *e));
    events.iter().rev().for_each(|e| push(RELEASE, *e));
    out.push(checksum(&out));
    out.resize(SHORTCUT_LEN, 0xff);
    out
}

pub fn decode_shortcut(blob: &[u8]) -> Option<Action> {
    let body = 1 + 3 * usize::from(*blob.first()?);
    if body == 1 || blob.len() <= body || checksum(&blob[..body]) != blob[body] {
        return None;
    }
    let (mut mods, mut key, mut media) = (0u8, None, None);
    for e in blob[1..body].chunks(3).filter(|e| e[0] & PRESS != 0) {
        match (e[0] & 0x0f, u16::from_le_bytes([e[1], e[2]])) {
            (EVENT_MODIFIER, m @ 1..=0xff) => mods |= m as u8,
            (EVENT_KEY, k @ 1..=0xff) if key.is_none() => key = Some(k as u8),
            (EVENT_CONSUMER, u) if media.is_none() => media = Some(u),
            _ => return None,
        }
    }
    let action = match (mods, key, media) {
        (0, None, Some(usage)) => Action::Media(usage),
        (_, _, None) => Action::Key {
            mods,
            key: key.unwrap_or(0),
        },
        _ => return None,
    };
    // 押下順などが違う複雑な割り当ては、書き戻しで壊さないよう未知扱いにする
    let same = encode_shortcut(&shortcut_events(action)?)[..=body] == blob[..=body];
    same.then_some(action)
}

fn shortcut_events(action: Action) -> Option<Vec<(u8, u16)>> {
    match action {
        Action::Key { mods, key } => {
            let mut events: Vec<_> = (0..8)
                .filter(|i| mods & (1 << i) != 0)
                .map(|i| (EVENT_MODIFIER, 1 << i))
                .collect();
            if key != 0 {
                events.push((EVENT_KEY, key.into()));
            }
            // 押下・解放 3 バイトずつ + 件数 + checksum が 32 バイトに収まること
            (1..=5).contains(&events.len()).then_some(events)
        }
        Action::Media(usage) => Some(vec![(EVENT_CONSUMER, usage)]),
        _ => None,
    }
}

// ---- メモリ全体 ----

/// 連続した書き込み 1 件。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Patch {
    pub addr: u16,
    pub bytes: Vec<u8>,
}

impl Patch {
    fn value(addr: u16, value: u8) -> Self {
        Self::record(addr, &[value])
    }

    /// データの後ろにチェックサムを付ける。
    fn record(addr: u16, data: &[u8]) -> Self {
        let mut bytes = data.to_vec();
        bytes.push(checksum(data));
        Self { addr, bytes }
    }
}

pub struct Memory {
    family: Family,
    bytes: Vec<u8>,
    /// [`dpi_table_range`] の内容。無い機種では空。
    dpi_table: Vec<u8>,
}

impl Memory {
    pub fn new(family: Family, bytes: Vec<u8>, dpi_table: Vec<u8>) -> Self {
        assert_eq!(bytes.len(), SIZE);
        Self {
            family,
            bytes,
            dpi_table,
        }
    }

    fn value(&self, addr: u16) -> Option<u8> {
        let a = usize::from(addr);
        (checksum(&self.bytes[a..=a]) == self.bytes[a + 1]).then(|| self.bytes[a])
    }

    fn flag(&self, addr: u16) -> Option<bool> {
        match self.value(addr)? {
            0 => Some(false),
            1 => Some(true),
            _ => None,
        }
    }

    fn record(&self, addr: u16) -> Option<[u8; 3]> {
        let a = usize::from(addr);
        let data: [u8; 3] = self.bytes[a..a + 3].try_into().ok()?;
        (checksum(&data) == self.bytes[a + 3]).then_some(data)
    }

    fn stage(&self, index: usize) -> Option<DpiStage> {
        if self.family == Family::Noctua {
            let raw = self.dpi_table.chunks(NOCTUA_DPI_LEN).nth(index)?;
            return Some(DpiStage {
                dpi: decode_noctua_dpi(raw)?,
                color: None,
            });
        }
        let offset = 4 * index as u16;
        Some(DpiStage {
            dpi: decode_dpi(self.family, self.record(addr::DPI_STAGES + offset)?)?,
            color: self
                .record(addr::DPI_COLORS + offset)
                .map(|[r, g, b]| Rgb(r, g, b)),
        })
    }

    fn dpi(&self, max_stages: usize) -> Option<DpiSettings> {
        let count = usize::from(self.value(addr::DPI_COUNT)?);
        let active = usize::from(self.value(addr::DPI_ACTIVE)?);
        if !(1..=max_stages).contains(&count) || active >= count {
            return None;
        }
        let stages = (0..count).map(|i| self.stage(i)).collect::<Option<_>>()?;
        Some(DpiSettings { stages, active })
    }

    fn led(&self) -> Option<Led> {
        match self.family {
            Family::V3 | Family::CrazyLight => {}
            // Noctua には LED が無いのに、メモリには値がある。
            // Areson は消灯の表し方が違い、書き込みの手順も確かめられていない。
            Family::Noctua | Family::Areson => return None,
        }
        let mode = match (self.flag(addr::LED_ENABLED)?, self.value(addr::LED_EFFECT)?) {
            (false, _) => LedMode::Off,
            (true, 1) => LedMode::Steady,
            (true, 2) => LedMode::Breathing,
            _ => return None,
        };
        Some(Led {
            mode,
            brightness: self.value(addr::LED_BRIGHTNESS)?,
            speed: self.value(addr::LED_SPEED)?,
        })
    }

    /// キー割り当ては本体が別領域にあるため、読むべきアドレスを返す。
    pub fn shortcut_addr(&self, button: Button) -> Option<u16> {
        let [kind, hi, lo] = self.record(button_addr(button))?;
        if kind != BUTTON_SHORTCUT {
            return None;
        }
        // 公式ソフトは 0 を書き、位置はボタン番号で決まる
        let pointer = u16::from_be_bytes([hi, lo]);
        Some(if pointer >= addr::SHORTCUTS {
            pointer
        } else {
            canonical_shortcut(button)
        })
    }

    /// `shortcuts` は [`Self::shortcut_addr`] の位置から読んだ内容を返す関数。
    pub fn settings(
        &self,
        caps: &Capabilities,
        mut shortcuts: impl FnMut(u16) -> Result<Vec<u8>>,
    ) -> Result<Settings> {
        let mut settings = Settings {
            polling_hz: self
                .value(addr::POLLING)
                .and_then(|c| key_of(&POLLING_CODES, &c)),
            dpi: self.dpi(caps.max_dpi_stages),
            lift_off: self
                .value(addr::LIFT_OFF)
                .and_then(|c| key_of(lift_off_codes(self.family), &c)),
            debounce_ms: self.value(addr::DEBOUNCE),
            motion_sync: self.flag(addr::MOTION_SYNC),
            angle_snap: self.flag(addr::ANGLE_SNAP),
            ripple_control: self.flag(addr::RIPPLE),
            turbo: self
                .flag(addr::TURBO)
                .filter(|_| self.family != Family::Areson),
            sleep_secs: self
                .value(addr::SLEEP)
                .filter(|_| caps.sleep_max_secs.is_some())
                .map(|v| u32::from(v) * 10),
            led: self.led(),
            buttons: Default::default(),
        };
        for &button in &caps.buttons {
            let Some(raw) = self.record(button_addr(button)) else {
                continue;
            };
            let known = match raw {
                [0x00, ..] => Some(Action::Disabled),
                [0x01, c, _] => key_of(&CLICK_CODES, &c).map(Action::Click),
                [0x02, c, _] => key_of(&DPI_ACTION_CODES, &c).map(Action::Dpi),
                [BUTTON_SHORTCUT, ..] => {
                    let at = self.shortcut_addr(button).expect("種別は確認済み");
                    decode_shortcut(&shortcuts(at)?)
                }
                _ => None,
            };
            settings
                .buttons
                .insert(button, known.unwrap_or(Action::Raw(raw)));
        }
        Ok(settings)
    }

    /// `desired` にするための書き込み一覧。現在値と同じ項目は含めない。
    pub fn plan(
        &self,
        caps: &Capabilities,
        current: &Settings,
        desired: &Settings,
    ) -> Result<Vec<Patch>> {
        let mut out = Vec::new();

        if let Some(hz) = changed("ポーリングレート", &current.polling_hz, &desired.polling_hz)?
        {
            let code = code_of(&POLLING_CODES, hz).filter(|_| caps.polling_rates.contains(hz));
            let code = code.ok_or_else(|| {
                Error::Invalid(format!(
                    "この接続で選べるポーリングレートは {:?} Hz です",
                    caps.polling_rates
                ))
            })?;
            out.push(Patch::value(addr::POLLING, code));
        }
        if let Some(dpi) = changed("DPI", &current.dpi, &desired.dpi)? {
            let before = current.dpi.as_ref().expect("changed が確認済み");
            self.plan_dpi(caps, before, dpi, &mut out)?;
        }
        if let Some(lod) = changed("LOD", &current.lift_off, &desired.lift_off)? {
            let code =
                code_of(lift_off_codes(self.family), lod).filter(|_| caps.lift_off.contains(lod));
            let code = code.ok_or_else(|| {
                let all: Vec<_> = caps.lift_off.iter().map(|l| l.to_string()).collect();
                Error::Invalid(format!("選べる LOD は {} mm です", all.join(" / ")))
            })?;
            out.push(Patch::value(addr::LIFT_OFF, code));
        }
        if let Some(&ms) = changed("デバウンス", &current.debounce_ms, &desired.debounce_ms)? {
            let max = caps.debounce_max_ms.unwrap_or(0);
            if ms > max {
                return Err(Error::Invalid(format!("デバウンスは 0〜{max} ms です")));
            }
            out.push(Patch::value(addr::DEBOUNCE, ms));
        }
        for (name, at, now, want) in [
            (
                "モーションシンク",
                addr::MOTION_SYNC,
                &current.motion_sync,
                &desired.motion_sync,
            ),
            (
                "直線補正",
                addr::ANGLE_SNAP,
                &current.angle_snap,
                &desired.angle_snap,
            ),
            (
                "リップルコントロール",
                addr::RIPPLE,
                &current.ripple_control,
                &desired.ripple_control,
            ),
            ("ターボモード", addr::TURBO, &current.turbo, &desired.turbo),
        ] {
            if let Some(&on) = changed(name, now, want)? {
                out.push(Patch::value(at, on.into()));
            }
        }
        if let Some(&secs) = changed("スリープ時間", &current.sleep_secs, &desired.sleep_secs)?
        {
            let max = caps.sleep_max_secs.unwrap_or(0);
            if secs % 10 != 0 || !(10..=max).contains(&secs) {
                return Err(Error::Invalid(format!(
                    "スリープ時間は 10〜{max} 秒の 10 秒単位です"
                )));
            }
            let units = (secs / 10) as u8;
            if matches!(self.family, Family::CrazyLight | Family::Noctua)
                && self.value(addr::SLEEP_MIRROR).is_some()
            {
                out.push(Patch::value(addr::SLEEP_MIRROR, units));
            }
            out.push(Patch::value(addr::SLEEP, units));
        }
        if let Some(led) = changed("LED", &current.led, &desired.led)? {
            if !(1..=5).contains(&led.speed) {
                return Err(Error::Invalid("LED の速さは 1〜5 です".into()));
            }
            match led.mode {
                LedMode::Off => {}
                LedMode::Steady => out.push(Patch::value(addr::LED_EFFECT, 1)),
                LedMode::Breathing => out.push(Patch::value(addr::LED_EFFECT, 2)),
            }
            out.push(Patch::value(addr::LED_BRIGHTNESS, led.brightness));
            out.push(Patch::value(addr::LED_SPEED, led.speed));
            out.push(Patch::value(
                addr::LED_ENABLED,
                (led.mode != LedMode::Off).into(),
            ));
        }
        self.plan_buttons(current, desired, &mut out)?;

        // 例えば LED の明るさだけ変えたときに、速さまで書かない
        out.retain(|p| {
            let a = usize::from(p.addr);
            self.bytes.get(a..a + p.bytes.len()) != Some(&p.bytes)
        });
        Ok(out)
    }

    fn plan_dpi(
        &self,
        caps: &Capabilities,
        before: &DpiSettings,
        dpi: &DpiSettings,
        out: &mut Vec<Patch>,
    ) -> Result<()> {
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
        for (i, stage) in dpi.stages.iter().enumerate() {
            let now = self.stage(i).ok_or(Error::Unsupported("DPI"))?;
            let offset = 4 * i as u16;
            if stage.dpi != now.dpi {
                if !(caps.dpi_min..=caps.dpi_max).contains(&stage.dpi) {
                    return Err(Error::Invalid(format!(
                        "DPI は {}〜{} です",
                        caps.dpi_min, caps.dpi_max
                    )));
                }
                out.push(if self.family == Family::Noctua {
                    let at = NOCTUA_DPI + (NOCTUA_DPI_LEN * i) as u16;
                    Patch::record(at, &encode_noctua_dpi(stage.dpi))
                } else {
                    let raw = encode_dpi(self.family, stage.dpi);
                    Patch::record(addr::DPI_STAGES + offset, &raw)
                });
            }
            if let Some(Rgb(r, g, b)) =
                *changed("DPI の色", &now.color, &stage.color)?.map_or(&None, |_| &stage.color)
            {
                out.push(Patch::record(addr::DPI_COLORS + offset, &[r, g, b]));
            }
        }
        // 途中の状態でも「使用中の段 < 段数」が崩れない順に書く
        let count_patch = Patch::value(addr::DPI_COUNT, count as u8);
        let active_patch = Patch::value(addr::DPI_ACTIVE, dpi.active as u8);
        if count < before.stages.len() {
            out.extend([active_patch, count_patch]);
        } else {
            out.extend([count_patch, active_patch]);
        }
        Ok(())
    }

    fn plan_buttons(
        &self,
        current: &Settings,
        desired: &Settings,
        out: &mut Vec<Patch>,
    ) -> Result<()> {
        let mut after = current.buttons.clone();
        for (&button, &action) in &desired.buttons {
            let Some(now) = after.insert(button, action) else {
                return Err(Error::Unsupported(button.label()));
            };
            if now == action {
                continue;
            }
            let raw = match action {
                Action::Disabled => [0, 0, 0],
                Action::Click(c) => [0x01, code_of(&CLICK_CODES, &c).expect("全種類あり"), 0],
                Action::Dpi(d) => [0x02, code_of(&DPI_ACTION_CODES, &d).expect("全種類あり"), 0],
                Action::Key { .. } | Action::Media(_) => {
                    let events = shortcut_events(action).ok_or_else(|| {
                        Error::Invalid("修飾キーは通常キーと合わせて 5 つまでです".into())
                    })?;
                    // 先に本体を書き、最後にボタンから参照させる
                    out.push(Patch {
                        addr: canonical_shortcut(button),
                        bytes: encode_shortcut(&events),
                    });
                    [BUTTON_SHORTCUT, 0, 0]
                }
                Action::Raw([BUTTON_SHORTCUT | BUTTON_MACRO, ..]) => {
                    return Err(Error::Invalid(format!(
                        "{}のマクロ割り当ては復元できません",
                        button.label()
                    )));
                }
                Action::Raw(raw) => raw,
            };
            out.push(Patch::record(button_addr(button), &raw));
        }
        let left = Action::Click(Click::Left);
        let has_left =
            |b: &std::collections::BTreeMap<Button, Action>| b.values().any(|a| *a == left);
        if has_left(&current.buttons) && !has_left(&after) {
            return Err(Error::Invalid(
                "左クリックを割り当てたボタンが無くなるため中止しました".into(),
            ));
        }
        Ok(())
    }
}

fn canonical_shortcut(button: Button) -> u16 {
    addr::SHORTCUTS + SHORTCUT_LEN as u16 * slot(button)
}

/// 変更が必要なら新しい値を返す。読めなかった項目への書き込みは拒む。
fn changed<'a, T: PartialEq>(
    name: &'static str,
    current: &Option<T>,
    desired: &'a Option<T>,
) -> Result<Option<&'a T>> {
    match (current, desired) {
        (_, None) => Ok(None),
        (None, Some(_)) => Err(Error::Unsupported(name)),
        (Some(c), Some(d)) => Ok((c != d).then_some(d)),
    }
}

#[cfg(test)]
mod tests {
    use super::super::models::capabilities;
    use super::*;

    /// 実機 (X3 CrazyLight, fw 3.04, 有線) から読んだ先頭 0xba バイト。
    pub const X3_DUMP: &str = "
        40 15 02 53 00 55 00 55 00 55 03 52 27 27 00 07
        4f 4f 00 b7 9f 9f 00 17 3f 3f 44 93 7f 7f 88 cf
        37 37 22 c5 37 37 22 c5 37 37 22 c5 34 f8 f2 37
        00 00 ff 56 00 ff 00 56 ff ff 00 57 ff a3 00 b3
        f2 0a ea 6f f2 0a ea 6f f2 0a ea 6f 01 54 80 d5
        03 52 00 55 ff 00 ff 57 00 55 80 d5 03 52 00 55
        01 01 00 53 01 02 00 52 01 04 00 50 01 08 00 4c
        01 10 00 44 02 01 00 52 02 02 00 51 02 03 00 50
        07 00 00 4e 08 04 00 49 04 0a 03 44 00 00 00 55
        00 00 00 55 00 00 00 55 00 00 00 55 00 00 00 55
        01 ff 00 ff 07 09 46 00 55 00 55 01 54 06 4f 00
        55 00 55 00 55 01 54 06 4f 00";

    fn x3() -> (Memory, Capabilities, Settings) {
        let bytes = X3_DUMP
            .split_whitespace()
            .map(|h| u8::from_str_radix(h, 16).unwrap())
            .collect();
        let memory = Memory::new(Family::CrazyLight, bytes, Vec::new());
        let caps = capabilities(Family::CrazyLight, 0x14, 1000);
        let settings = memory.settings(&caps, |_| unreachable!()).unwrap();
        (memory, caps, settings)
    }

    #[test]
    fn decodes_real_x3_crazylight() {
        let (_, _, s) = x3();
        assert_eq!(s.polling_hz, Some(8000));
        let dpi = s.dpi.unwrap();
        assert_eq!(dpi.active, 0);
        let stages: Vec<_> = dpi.stages.iter().map(|s| s.dpi).collect();
        assert_eq!(stages, [400, 800]);
        assert_eq!(dpi.stages[0].color, Some(Rgb(0x34, 0xf8, 0xf2)));
        assert_eq!(s.lift_off, Some(LiftOff(7)));
        assert_eq!(s.debounce_ms, Some(0));
        assert_eq!(s.motion_sync, Some(true));
        assert_eq!(s.angle_snap, Some(false));
        assert_eq!(s.ripple_control, Some(false));
        assert_eq!(s.turbo, Some(true));
        assert_eq!(s.sleep_secs, Some(60));
        assert_eq!(s.led.unwrap().mode, LedMode::Off);
        assert_eq!(s.buttons[&Button::Forward], Action::Click(Click::Forward));
        assert_eq!(s.buttons[&Button::Dpi], Action::Dpi(DpiAction::Loop));
    }

    #[test]
    fn unchanged_settings_write_nothing() {
        let (m, caps, s) = x3();
        assert_eq!(m.plan(&caps, &s, &s).unwrap(), []);
    }

    #[test]
    fn writes_only_what_changed() {
        let (m, caps, now) = x3();
        let want = Settings {
            debounce_ms: Some(2),
            ..Default::default()
        };
        let patch = |addr, bytes: &[u8]| Patch {
            addr,
            bytes: bytes.to_vec(),
        };
        assert_eq!(
            m.plan(&caps, &now, &want).unwrap(),
            [patch(0xa9, &[2, 0x53])]
        );

        let mut want = now.clone();
        want.dpi.as_mut().unwrap().stages[1].dpi = 1600;
        want.dpi.as_mut().unwrap().active = 1;
        assert_eq!(
            m.plan(&caps, &now, &want).unwrap(),
            [
                patch(0x10, &[0x9f, 0x9f, 0x00, 0x17]),
                patch(0x04, &[1, 0x54])
            ]
        );
    }

    #[test]
    fn dpi_codec_matches_captures() {
        // 公式ソフトのキャプチャから得られた組
        for (raw, dpi) in [
            ([0x27, 0x27, 0x00], 400),
            ([0xef, 0xef, 0x00], 2400),
            ([0x3f, 0x3f, 0x44], 3200),
            ([0x7f, 0x7f, 0x88], 6400),
            ([0x1f, 0x1f, 0xcc], 8000),
            ([0xe7, 0xe7, 0xcc], 10000),
            ([0x37, 0x37, 0x22], 12800),
            ([0x77, 0x77, 0x22], 16000),
            ([0xc7, 0xc7, 0x22], 20000),
            ([0x17, 0x17, 0x66], 24000),
            ([0x37, 0x37, 0x66], 25600),
            ([0x77, 0x77, 0x33], 32000),
        ] {
            assert_eq!(decode_dpi(Family::CrazyLight, raw), Some(dpi));
            assert_eq!(encode_dpi(Family::CrazyLight, dpi), raw);
        }
        assert_eq!(encode_dpi(Family::CrazyLight, 25610), [0x37, 0x37, 0x66]);
        // V3 は全域 50 刻み
        for dpi in (50..=26000).step_by(50) {
            assert_eq!(
                decode_dpi(Family::V3, encode_dpi(Family::V3, dpi)),
                Some(dpi)
            );
        }
        assert_eq!(encode_dpi(Family::V3, 12850), [0x00, 0x00, 0x44]);
    }

    #[test]
    fn noctua_dpi_matches_captures() {
        // 公開資料にある、公式ソフトの表示と対応の取れた組
        for (raw, dpi) in [
            ([0x8f, 0x01, 0x8f, 0x01, 0x00, 0x35], 400),
            ([0x1f, 0x03, 0x1f, 0x03, 0x00, 0x11], 800),
            ([0x3f, 0x06, 0x3f, 0x06, 0x00, 0xcb], 1600),
            ([0x7f, 0x0c, 0x7f, 0x0c, 0x00, 0x3f], 3200),
            ([0xff, 0x18, 0xff, 0x18, 0x00, 0x27], 6400),
            ([0xff, 0x31, 0xff, 0x31, 0x00, 0xf5], 12800),
        ] {
            assert_eq!(decode_noctua_dpi(&raw), Some(dpi));
            assert_eq!(Patch::record(0, &encode_noctua_dpi(dpi)).bytes, raw);
        }
        assert_eq!(encode_noctua_dpi(42000)[..2], [0x0f, 0xa4]);
        // X と Y が違う設定は扱わない
        let split = Patch::record(0, &[0x8f, 0x01, 0x1f, 0x03, 0]).bytes;
        assert_eq!(decode_noctua_dpi(&split), None);
    }

    #[test]
    fn every_crazylight_dpi_is_encodable() {
        for dpi in 10..=32000 {
            let back = decode_dpi(Family::CrazyLight, encode_dpi(Family::CrazyLight, dpi)).unwrap();
            assert!(back.abs_diff(dpi) <= 50, "{dpi} -> {back}");
        }
    }

    #[test]
    fn shortcut_matches_xlite_v3_capture() {
        let blob = encode_shortcut(&shortcut_events(Action::Media(0xe9)).unwrap());
        assert_eq!(blob[..8], [0x02, 0x82, 0xe9, 0x00, 0x42, 0xe9, 0x00, 0xbd]);
        for action in [
            Action::Media(0xea),
            Action::Key {
                mods: 0x03,
                key: 0x04,
            },
            Action::Key { mods: 0x08, key: 0 },
        ] {
            let blob = encode_shortcut(&shortcut_events(action).unwrap());
            assert_eq!(blob.len(), SHORTCUT_LEN);
            assert_eq!(decode_shortcut(&blob), Some(action));
        }
        assert_eq!(decode_shortcut(&[0xff; 32]), None);
        assert_eq!(decode_shortcut(&[0x00; 32]), None);
    }

    #[test]
    fn refuses_dangerous_or_impossible_writes() {
        let (m, caps, now) = x3();
        let refuse = |want: Settings| m.plan(&caps, &now, &want).unwrap_err();
        refuse(Settings {
            polling_hz: Some(3000),
            ..Default::default()
        });
        refuse(Settings {
            debounce_ms: Some(21),
            ..Default::default()
        });
        refuse(Settings {
            sleep_secs: Some(15),
            ..Default::default()
        });
        refuse(Settings {
            lift_off: Some(LiftOff(15)),
            ..Default::default()
        });
        refuse(Settings {
            buttons: [(Button::Left, Action::Disabled)].into(),
            ..Default::default()
        });
        // 左右入れ替えは許す
        let swap = Settings {
            buttons: [
                (Button::Left, Action::Click(Click::Right)),
                (Button::Right, Action::Click(Click::Left)),
            ]
            .into(),
            ..Default::default()
        };
        assert_eq!(m.plan(&caps, &now, &swap).unwrap().len(), 2);
    }

    #[test]
    fn bad_checksum_disables_the_field() {
        let (mut m, caps, _) = x3();
        m.bytes[0xaa] ^= 1;
        let now = m.settings(&caps, |_| unreachable!()).unwrap();
        assert_eq!(now.debounce_ms, None);
        let want = Settings {
            debounce_ms: Some(1),
            ..Default::default()
        };
        assert!(matches!(
            m.plan(&caps, &now, &want),
            Err(Error::Unsupported(_))
        ));
    }
}
