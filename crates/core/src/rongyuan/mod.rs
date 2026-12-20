//! RongYuan 製ファームウェア (RY5088) の磁気スイッチキーボード。
//!
//! Akko、MonsGeek、Attack Shark などが採用している。状態を変えるコマンドは
//! キーごとのスイッチ設定を書くものだけを使い、ファームウェア更新や
//! 初期化、キャリブレーションは実装しない。

mod beta_models;
mod layout;
pub mod protocol;

use crate::hid::{HidChannel, HidInterface};
use crate::keyboard::{
    KeyCap, KeyMode, KeyTrigger, Keyboard, KeyboardDevice, KeyboardDriver, Travel, TriggerLimits,
    TriggerSettings,
};
use crate::keys;
use crate::model::{Access, Connection, DeviceInfo};
use crate::{Error, Result};
use protocol::{Link, POSITIONS, Table, q};
use std::time::Duration;

const VID: u16 = 0x3151;
const USAGE_PAGE: u16 = 0xffff;
const USAGE: u16 = 0x0002;

struct Model {
    /// 機種番号。USB の PID は 100 以上の機種が共有しているので使えない。
    id: u32,
    name: &'static str,
    layout: &'static [layout::Row],
}

/// 実機で確かめた機種。
const MODELS: [Model; 2] = [
    Model {
        id: 3123,
        name: "Attack Shark R85 HE",
        layout: layout::R85_HE,
    },
    Model {
        id: 2306,
        name: "MonsGeek FUN60 MAX",
        layout: layout::FUN60,
    },
];

/// 保存の直後は、しばらく表全体がずれて読める。
const SETTLE: Duration = Duration::from_millis(if cfg!(test) { 1 } else { 300 });
const VERIFY_ATTEMPTS: usize = 5;

/// 受け付ける範囲 (µm)。作動点の上限は、短めのスイッチでも届く深さにしている。
const ACTUATION: (u32, u32) = (100, 3300);
const RAPID: (u32, u32) = (5, 2000);
const DEADZONE: (u32, u32) = (0, 1000);

pub struct RongYuanDriver;

impl KeyboardDriver for RongYuanDriver {
    fn detect(&self, interfaces: &[HidInterface]) -> Vec<KeyboardDevice> {
        interfaces
            .iter()
            .filter(|i| (i.vid, i.usage_page, i.usage) == (VID, USAGE_PAGE, USAGE))
            .map(|i| KeyboardDevice {
                driver: &RongYuanDriver,
                name: i.product.clone(),
                interface: i.clone(),
            })
            .collect()
    }

    fn open(&self, device: &KeyboardDevice) -> Result<Box<dyn Keyboard>> {
        let channel = HidChannel::open(&device.interface)?;
        let link = Link::new(Box::new(channel));
        Ok(Box::new(RongYuanKeyboard::connect(
            link,
            device.interface.pid,
        )?))
    }
}

struct RongYuanKeyboard {
    link: Link,
    info: DeviceInfo,
    /// `None` なら、割り当てから推定する。
    layout: Option<&'static [layout::Row]>,
    /// 設定値 1 あたりの µm。
    unit: u32,
}

impl RongYuanKeyboard {
    fn connect(mut link: Link, pid: u16) -> Result<Self> {
        let r = link.query(q::IDENTIFY)?;
        let id = u32::from_le_bytes([r[1], r[2], r[3], r[4]]);
        let version = u16::from_le_bytes([r[7], r[8]]);
        // 同じ VID のマウスや、磁気スイッチでない機種もある
        let verified = MODELS.iter().find(|m| m.id == id);
        let listed = beta_models::BETA.iter().find(|(known, ..)| *known == id);
        let (name, step) = match (verified, listed) {
            (Some(model), _) => (model.name, 0),
            (None, Some(&(_, step, name))) => (name, step),
            (None, None) => return Err(Error::UnknownModel(format!("機種番号 {id}"))),
        };
        let unit = match version {
            0x0500.. => 5,
            0x0300.. => 10,
            _ => 100,
        };
        // 公表されている刻みが版の規則と合わない機種は、単位を取り違える恐れがある
        let known_unit = step == 0 || [5, 10, 100].contains(&step) && step % unit == 0;
        Ok(Self {
            link,
            info: DeviceInfo {
                name: name.into(),
                vid: VID,
                pid,
                connection: Connection::Wired,
                firmware: Some(format!("{:x}.{:02x}", version >> 8, version & 0xff)),
                model_id: Some(id.to_string()),
                // それより前の版は実機で確かめていない
                access: if version < 0x0300 || !known_unit {
                    Access::ReadOnly
                } else if verified.is_some() {
                    Access::Full
                } else {
                    Access::Locked
                },
                beta: verified.is_none(),
            },
            layout: verified.map(|m| m.layout),
            unit,
        })
    }
}

impl Keyboard for RongYuanKeyboard {
    fn info(&self) -> &DeviceInfo {
        &self.info
    }

    fn read_triggers(&mut self) -> Result<Vec<KeyTrigger>> {
        let profile = self.link.query(q::PROFILE)?[1];
        let keys = self.link.read_key_matrix(profile)?;
        let state = self.read_state()?;
        let travel = |v: u16| Travel(u32::from(v) * self.unit);
        Ok((0..POSITIONS)
            // スイッチの無い位置 (隙間やノブ) は値が 0 か、割り当てが空
            .filter(|&i| state.press[i] != 0 && keys[i] != [0; 4])
            .map(|i| KeyTrigger {
                position: i as u8,
                name: key_label(keys[i]),
                settings: TriggerSettings {
                    mode: key_mode(state.mode[i] as u8),
                    actuation: travel(state.press[i]),
                    release: travel(state.release[i]),
                    rapid_trigger: state.mode[i] & RAPID_FLAG != 0,
                    rapid_press: travel(state.rapid_press[i]),
                    rapid_release: travel(state.rapid_release[i]),
                    bottom_deadzone: travel(state.bottom_deadzone[i]),
                },
            })
            .collect())
    }

    fn limits(&self) -> TriggerLimits {
        let range = |(min, max)| (Travel(min), Travel(max));
        TriggerLimits {
            actuation: range(ACTUATION),
            rapid: range((RAPID.0.max(self.unit), RAPID.1)),
            bottom_deadzone: range(DEADZONE),
            step: Travel(self.unit),
        }
    }

    fn layout(&self, keys: &[KeyTrigger]) -> Vec<KeyCap> {
        match self.layout {
            Some(rows) => layout::key_caps(rows),
            None => layout::generic(keys),
        }
    }

    fn unlock(&mut self) {
        if self.info.access == Access::Locked {
            self.info.access = Access::Full;
        }
    }

    fn write_triggers(&mut self, keys: &[KeyTrigger]) -> Result<()> {
        match self.info.access {
            Access::Full => {}
            Access::Locked => return Err(Error::Locked),
            _ => return Err(Error::ReadOnly),
        }
        let limits = self.limits();
        let current = self.read_triggers()?;
        let before = self.read_state()?;
        let mut after = before.clone();
        for key in keys {
            let Some(now) = current.iter().find(|k| k.position == key.position) else {
                return Err(Error::Invalid(format!("キー {} はありません", key.name)));
            };
            let (now, new) = (&now.settings, &key.settings);
            if now.mode != new.mode {
                return Err(Error::Invalid(format!(
                    "キー {} のモードが違います (いま: {}、指定: {})",
                    key.name,
                    now.mode.label(),
                    new.mode.label()
                )));
            }
            // 変えない項目は、範囲外でもそのまま残す
            let raw = |label: &str, now: Travel, new: Travel, (min, max): (Travel, Travel)| {
                if now != new && (!(min..=max).contains(&new) || !new.0.is_multiple_of(self.unit)) {
                    return Err(Error::Invalid(format!(
                        "{label}は {}〜{} mm の {} mm 刻みです",
                        min, max, limits.step
                    )));
                }
                Ok((new.0 / self.unit) as u16)
            };
            let i = usize::from(key.position);
            after.press[i] = raw("作動点", now.actuation, new.actuation, limits.actuation)?;
            after.release[i] = raw("リリース点", now.release, new.release, limits.actuation)?;
            after.rapid_press[i] = raw("感度", now.rapid_press, new.rapid_press, limits.rapid)?;
            after.rapid_release[i] =
                raw("感度", now.rapid_release, new.rapid_release, limits.rapid)?;
            after.bottom_deadzone[i] = raw(
                "デッドゾーン",
                now.bottom_deadzone,
                new.bottom_deadzone,
                limits.bottom_deadzone,
            )?;
            after.mode[i] =
                after.mode[i] & !RAPID_FLAG | if new.rapid_trigger { RAPID_FLAG } else { 0 };
        }

        let mut writes = Vec::new();
        for ((table, old), (_, new)) in before.tables().into_iter().zip(after.tables()) {
            for (i, (old, new)) in old.iter().zip(new).enumerate() {
                if old != new {
                    writes.push((table, i as u8, *new));
                }
            }
        }
        let count = writes.len();
        if count == 0 {
            return Ok(());
        }
        for (n, (table, position, value)) in writes.into_iter().enumerate() {
            self.link
                .write_key(table, position, value, n + 1 == count)?;
        }

        // 変えていないキーも含めて、全体が意図どおりかを確かめる
        let mut wrong = Vec::new();
        for _ in 0..VERIFY_ATTEMPTS {
            std::thread::sleep(SETTLE);
            let found = self.read_state()?;
            if found == after {
                return Ok(());
            }
            wrong = current
                .iter()
                .filter(|k| found.at(k.position) != after.at(k.position))
                .map(|k| k.name.as_str())
                .collect();
        }
        Err(Error::VerifyKeys(wrong.join(" ")))
    }
}

const RAPID_FLAG: u16 = 0x80;

/// 全キー位置の、設定値そのもの。
#[derive(Clone, PartialEq, Eq)]
struct State {
    press: Vec<u16>,
    release: Vec<u16>,
    rapid_press: Vec<u16>,
    rapid_release: Vec<u16>,
    bottom_deadzone: Vec<u16>,
    mode: Vec<u16>,
}

impl State {
    fn tables(&self) -> [(Table, &[u16]); 6] {
        [
            (Table::Press, &self.press),
            (Table::Release, &self.release),
            (Table::RapidPress, &self.rapid_press),
            (Table::RapidRelease, &self.rapid_release),
            (Table::BottomDeadzone, &self.bottom_deadzone),
            (Table::Mode, &self.mode),
        ]
    }

    fn at(&self, position: u8) -> [u16; 6] {
        self.tables()
            .map(|(_, values)| values[usize::from(position)])
    }
}

impl RongYuanKeyboard {
    /// 公式ドライバーが同時に通信していたり、保存の直後だったりすると、
    /// 誤った内容が読めることがある。2 回続けて同じになるまで読み直す。
    fn read_state(&mut self) -> Result<State> {
        let mut last = self.read_state_once()?;
        for _ in 0..VERIFY_ATTEMPTS {
            let next = self.read_state_once()?;
            if next == last {
                return Ok(next);
            }
            last = next;
            std::thread::sleep(SETTLE);
        }
        Err(Error::Busy)
    }

    fn read_state_once(&mut self) -> Result<State> {
        Ok(State {
            press: self.link.read_table(Table::Press)?,
            release: self.link.read_table(Table::Release)?,
            rapid_press: self.link.read_table(Table::RapidPress)?,
            rapid_release: self.link.read_table(Table::RapidRelease)?,
            bottom_deadzone: self.link.read_table(Table::BottomDeadzone)?,
            mode: self.link.read_table(Table::Mode)?,
        })
    }
}

fn key_mode(byte: u8) -> KeyMode {
    match byte & 0x7f {
        0 => KeyMode::Normal,
        2 => KeyMode::DynamicKeystroke,
        3 => KeyMode::ModTap,
        4 | 5 => KeyMode::Toggle,
        7 => KeyMode::SnapTap,
        n => KeyMode::Unknown(n),
    }
}

fn key_label(entry: [u8; 4]) -> String {
    match entry {
        [0, 0, key, 0] => keys::usage_name(key),
        [0x0a, 1, 0, 0] => "fn".into(),
        [a, b, c, d] => format!("raw:{a:02x}{b:02x}{c:02x}{d:02x}"),
    }
}

#[cfg(test)]
mod tests {
    use super::protocol::checksum;
    use super::*;
    use crate::hid::FeatureChannel;
    use std::sync::{Arc, Mutex};

    /// (表の番号, 全位置の値)
    type Tables = Vec<(u8, Vec<u8>)>;

    /// 実機 (R85 HE、ファームウェア 5.11) と同じ応答をする擬似キーボード。
    struct Fake {
        id: u32,
        version: u16,
        /// この回数だけ、前の応答を返し続ける
        lag: usize,
        pending: usize,
        previous: [u8; 64],
        reply: [u8; 64],
        tables: Arc<Mutex<Tables>>,
        /// 保存の直後に、ずれた内容を返す残り回数
        garbled: usize,
        /// 書き込みを捨てる
        stuck: bool,
    }

    impl Fake {
        fn new(id: u32, lag: usize) -> Self {
            Self {
                id,
                version: 0x0511,
                lag,
                pending: 0,
                previous: [0; 64],
                reply: [0; 64],
                tables: Arc::new(Mutex::new(
                    [0, 1, 2, 3, 6, 7].map(|id| (id, table(id))).into(),
                )),
                garbled: 0,
                stuck: false,
            }
        }
    }

    /// W、A、K、Fn、ノブ、キーの無い位置だけを持つ。
    const KEYS: [(usize, [u8; 4]); 5] = [
        (9, [0, 0, 0x04, 0]),
        (14, [0, 0, 0x1a, 0]),
        (51, [0, 0, 0x0e, 0]),
        (65, [0x0a, 1, 0, 0]),
        (90, [3, 0, 0xe9, 0]),
    ];

    fn table(id: u8) -> Vec<u8> {
        let has_switch = |i: &usize| matches!(i, 9 | 14 | 51 | 65);
        let wide = |f: &dyn Fn(usize) -> u16| -> Vec<u8> {
            (0..128).flat_map(|i| f(i).to_le_bytes()).collect()
        };
        match id {
            0 | 1 => wide(&|i| match i {
                96..=98 => 400, // 実機にもある、キーの無い位置の値
                i if has_switch(&i) => 100,
                _ => 0,
            }),
            2 | 3 => wide(&|i| if has_switch(&i) { 25 } else { 0 }),
            6 => wide(&|i| match i {
                51 => 60,
                i if has_switch(&i) => 20,
                _ => 0,
            }),
            7 => (0..128)
                .map(|i| if has_switch(&i) { 0x80 } else { 0 })
                .collect(),
            _ => panic!("想定外の表 {id}"),
        }
    }

    impl FeatureChannel for Fake {
        fn send(&mut self, r: &[u8]) -> Result<()> {
            assert_eq!((r.len(), r[0], r[8]), (65, 0, checksum(&r[1..8])));
            self.previous = self.reply;
            self.pending = self.lag;
            let mut reply: [u8; 64] = r[1..].try_into().unwrap();
            match r[1] {
                0x8f => {
                    reply[1..5].copy_from_slice(&self.id.to_le_bytes());
                    reply[7..9].copy_from_slice(&self.version.to_le_bytes());
                }
                0x84 => {}
                0x8a => {
                    assert_eq!((r[2], r[3], r[5]), (0, 0xff, 0));
                    let mut all = [0u8; 512];
                    for (i, key) in KEYS {
                        all[4 * i..][..4].copy_from_slice(&key);
                    }
                    reply.copy_from_slice(&all[64 * usize::from(r[4])..][..64]);
                }
                0xe5 => {
                    assert_eq!(r[3], 1);
                    let tables = self.tables.lock().unwrap();
                    let (_, data) = tables.iter().find(|(id, _)| *id == r[2]).unwrap();
                    reply.copy_from_slice(&data[64 * usize::from(r[4])..][..64]);
                    if self.garbled > 0 {
                        self.garbled -= 1;
                        reply.rotate_left(self.garbled % 5 + 1);
                        reply[63] ^= 0x55;
                    }
                }
                0x65 => {
                    let (id, key, save) = (r[2], usize::from(r[4]), r[5]);
                    assert_eq!((r[3], r[6], r[7]), (0, 0, 0));
                    let width = if id == 7 { 1 } else { 2 };
                    if !self.stuck {
                        let mut tables = self.tables.lock().unwrap();
                        let (_, data) = tables.iter_mut().find(|(t, _)| *t == id).unwrap();
                        data[key * width..][..width].copy_from_slice(&r[9..9 + width]);
                    }
                    if save == 1 {
                        self.garbled = 30;
                    }
                }
                other => panic!("想定外のコマンド {other:02x}"),
            }
            self.reply = reply;
            Ok(())
        }

        fn receive(&mut self, buf: &mut [u8]) -> Result<usize> {
            let data = if self.pending > 0 {
                self.pending -= 1;
                &self.previous
            } else {
                &self.reply
            };
            buf[1..65].copy_from_slice(data);
            Ok(65)
        }
    }

    fn connect(fake: Fake) -> Result<RongYuanKeyboard> {
        RongYuanKeyboard::connect(Link::new(Box::new(fake)), 0x5029)
    }

    #[test]
    fn reads_r85_he() {
        // 応答が遅れて、しばらく前の内容が読める場合も取り違えないこと
        for lag in [0, 3] {
            let mut keyboard = connect(Fake::new(3123, lag)).unwrap();
            assert_eq!(keyboard.info().name, "Attack Shark R85 HE");
            assert_eq!(keyboard.info().firmware.as_deref(), Some("5.11"));
            let keys = keyboard.read_triggers().unwrap();
            let names: Vec<_> = keys.iter().map(|k| k.name.as_str()).collect();
            assert_eq!(names, ["a", "w", "k", "fn"]);
            let a = keys[0].settings;
            assert_eq!(
                a,
                TriggerSettings {
                    mode: KeyMode::Normal,
                    actuation: Travel(500),
                    release: Travel(500),
                    rapid_trigger: true,
                    rapid_press: Travel(125),
                    rapid_release: Travel(125),
                    bottom_deadzone: Travel(100),
                }
            );
            assert_eq!(keys[2].settings.bottom_deadzone, Travel(300));
        }
    }

    #[test]
    fn writes_only_what_changed() {
        let fake = Fake::new(3123, 0);
        let tables = fake.tables.clone();
        let original = tables.lock().unwrap().clone();
        let mut keyboard = connect(fake).unwrap();
        let before = keyboard.read_triggers().unwrap();

        let mut w = before[1].clone();
        assert_eq!(w.name, "w");
        w.settings.actuation = Travel(1200);
        w.settings.release = Travel(1000);
        w.settings.rapid_press = Travel(5);
        w.settings.rapid_trigger = false;
        keyboard.write_triggers(&[w.clone()]).unwrap();
        let after = keyboard.read_triggers().unwrap();
        assert_eq!(after[1], w);
        assert_eq!((&after[0], &after[2..]), (&before[0], &before[2..]));

        // 元に戻すと、1 バイトも違わない
        keyboard.write_triggers(&before).unwrap();
        assert_eq!(*tables.lock().unwrap(), original);
    }

    #[test]
    fn rejects_bad_values_without_writing() {
        let fake = Fake::new(3123, 0);
        let tables = fake.tables.clone();
        let original = tables.lock().unwrap().clone();
        let mut keyboard = connect(fake).unwrap();
        let a = keyboard.read_triggers().unwrap()[0].clone();
        let edits: [fn(&mut KeyTrigger); 6] = [
            |k| k.settings.actuation = Travel(0),
            |k| k.settings.actuation = Travel(5000),
            |k| k.settings.rapid_press = Travel(0),
            |k| k.settings.rapid_release = Travel(102),
            |k| k.settings.mode = KeyMode::SnapTap,
            |k| k.position = 90, // ノブ
        ];
        for edit in edits {
            let mut key = a.clone();
            edit(&mut key);
            assert!(keyboard.write_triggers(&[key.clone()]).is_err(), "{key:?}");
        }
        assert_eq!(*tables.lock().unwrap(), original);
    }

    #[test]
    fn detects_failed_writes() {
        let mut fake = Fake::new(3123, 0);
        fake.stuck = true;
        let mut keyboard = connect(fake).unwrap();
        let mut a = keyboard.read_triggers().unwrap()[0].clone();
        a.settings.bottom_deadzone = Travel(0);
        let result = keyboard.write_triggers(&[a]);
        assert!(matches!(result, Err(Error::VerifyKeys(keys)) if keys == "a"));
    }

    #[test]
    fn older_firmware_uses_coarser_unit() {
        let mut fake = Fake::new(2306, 0);
        fake.version = 0x0306;
        let mut keyboard = connect(fake).unwrap();
        assert_eq!(keyboard.info().name, "MonsGeek FUN60 MAX");
        let before = keyboard.read_triggers().unwrap();
        assert_eq!(before[0].settings.actuation, Travel(1000));
        let mut a = before[0].clone();
        a.settings.rapid_press = Travel(125);
        assert!(keyboard.write_triggers(&[a.clone()]).is_err());
        a.settings.rapid_press = Travel(120);
        // 初期値のように、リリース点が作動点より深くてもよい
        a.settings.release = Travel(2800);
        keyboard.write_triggers(&[a.clone()]).unwrap();
        assert_eq!(keyboard.read_triggers().unwrap()[0], a);
    }

    #[test]
    fn beta_models_are_locked_until_enabled() {
        let with = |id, version| {
            let mut fake = Fake::new(id, 0);
            fake.version = version;
            fake
        };
        let fake = with(2743, 0x0306); // Akko RAY68
        let tables = fake.tables.clone();
        let original = tables.lock().unwrap().clone();
        let mut keyboard = connect(fake).unwrap();
        assert!(keyboard.info().beta);
        let mut keys = keyboard.read_triggers().unwrap();
        assert_eq!(keyboard.layout(&keys).len(), keys.len());
        keys[0].settings.actuation = Travel(1500);
        assert!(matches!(keyboard.write_triggers(&keys), Err(Error::Locked)));
        assert_eq!(*tables.lock().unwrap(), original);
        keyboard.unlock();
        keyboard.write_triggers(&keys).unwrap();
        assert_eq!(keyboard.read_triggers().unwrap(), keys);

        // 版が古い機種と、刻みが規則に合わない機種は、解除できない
        let odd = beta_models::BETA.iter().find(|(_, step, _)| *step == 20);
        for fake in [with(2743, 0x0211), with(odd.unwrap().0, 0x0306)] {
            let mut keyboard = connect(fake).unwrap();
            keyboard.unlock();
            assert_eq!(keyboard.info().access, Access::ReadOnly);
        }
    }

    #[test]
    fn beta_list_is_sorted_and_separate() {
        let ids: Vec<_> = beta_models::BETA.iter().map(|(id, ..)| *id).collect();
        assert!(ids.is_sorted_by(|a, b| a < b));
        assert!(MODELS.iter().all(|m| !ids.contains(&m.id)));
    }

    #[test]
    fn refuses_unknown_models() {
        assert!(matches!(
            connect(Fake::new(1643, 0)),
            Err(Error::UnknownModel(_))
        ));
    }

    #[test]
    fn decodes_modes() {
        assert_eq!(key_mode(0x80), KeyMode::Normal);
        assert_eq!(key_mode(0x87), KeyMode::SnapTap);
        assert_eq!(key_mode(0x01), KeyMode::Unknown(1));
    }
}
