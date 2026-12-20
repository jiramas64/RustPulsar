//! Pulsar の Nordic 系マウス (CrazyLight シリーズ、Xlite V3 世代など)。

mod memory;
mod models;
pub mod protocol;

use crate::driver::{Device, Driver, Mouse};
use crate::hid::{Channel, HidChannel, HidInterface};
use crate::model::{Access, Battery, Capabilities, Connection, DeviceInfo, Settings};
use crate::{Error, Result};
use memory::Memory;
use models::{Family, VID_ARESON, VID_NORDIC, VID_PULSAR};
use protocol::{Link, REPORT_ID, REPORT_ID_ARESON, cmd};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// 設定用コレクション。USB の PID が未知でもこれで見分けられる。
const USAGE_PAGE: u16 = 0xff02;
const USAGE: u16 = 0x0002;

pub struct PulsarDriver;

impl Driver for PulsarDriver {
    fn id(&self) -> &'static str {
        "pulsar"
    }

    fn detect(&self, interfaces: &[HidInterface]) -> Vec<Device> {
        interfaces
            .iter()
            .filter(|i| {
                // 25a7 は他社製品が多いので、資料にある USB ID だけを見る
                (matches!(i.vid, VID_PULSAR | VID_NORDIC) || models::port(i.vid, i.pid).is_some())
                    && (i.usage_page, i.usage) == (USAGE_PAGE, USAGE)
            })
            .map(|i| Device {
                driver: &PulsarDriver,
                name: match models::port(i.vid, i.pid) {
                    Some(port) => port.label.to_owned(),
                    None => format!("{} ({:04x}:{:04x})", i.product, i.vid, i.pid),
                },
                interfaces: std::iter::once(i)
                    .chain(interfaces.iter().filter(|o| carries_replies(i, o)))
                    .cloned()
                    .collect(),
                index: 0,
            })
            .collect()
    }

    fn open(&self, device: &Device) -> Result<Box<dyn Mouse>> {
        let interface = device.interfaces.first().ok_or(Error::NotFound)?;
        let mut channel: Box<dyn Channel> = Box::new(HidChannel::open(interface)?);
        if interface.vid == VID_ARESON {
            let replies = device.interfaces[1..]
                .iter()
                .filter_map(|i| Some(Box::new(HidChannel::open(i).ok()?) as Box<dyn Channel>))
                .collect();
            channel = Box::new(SplitChannel {
                request: channel,
                replies,
            });
        }
        Ok(Box::new(PulsarMouse::connect(
            channel,
            interface.vid,
            interface.pid,
            &interface.product,
        )?))
    }
}

/// Windows はレポート ID ごとにコレクションを分けて見せるので、要求と違う ID で
/// 答える Areson では、応答が `main` とは別の口に届くことがある。どの口かは資料に
/// 無いため、同じインターフェースのメーカー独自のものをすべて対象にする。
fn carries_replies(main: &HidInterface, other: &HidInterface) -> bool {
    main.vid == VID_ARESON
        && (main.vid, main.pid, main.interface) == (other.vid, other.pid, other.interface)
        && other.usage_page >= 0xff00
        && main.path != other.path
}

/// 要求を 1 つの口に送り、応答をどの口からでも受け取る。
struct SplitChannel {
    request: Box<dyn Channel>,
    replies: Vec<Box<dyn Channel>>,
}

impl Channel for SplitChannel {
    fn write(&mut self, report: &[u8]) -> Result<()> {
        self.request.write(report)
    }

    fn read(&mut self, buf: &mut [u8], timeout: Duration) -> Result<Option<usize>> {
        let deadline = Instant::now() + timeout;
        loop {
            for channel in std::iter::once(&mut self.request).chain(&mut self.replies) {
                if let Some(n) = channel.read(buf, Duration::ZERO)? {
                    return Ok(Some(n));
                }
            }
            if Instant::now() >= deadline {
                return Ok(None);
            }
            std::thread::sleep(Duration::from_millis(1));
        }
    }
}

struct PulsarMouse {
    link: Link,
    family: Family,
    info: DeviceInfo,
    caps: Capabilities,
}

impl PulsarMouse {
    fn connect(channel: Box<dyn Channel>, vid: u16, pid: u16, product: &str) -> Result<Self> {
        let reply_ids: &[u8] = match vid {
            VID_ARESON => &[REPORT_ID, REPORT_ID_ARESON],
            _ => &[REPORT_ID],
        };
        let mut link = Link::new(channel, reply_ids);
        wait_until_awake(&mut link)?;

        // 乱数は応答の中身に影響しないが、公式ソフトに合わせて毎回変える
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.subsec_nanos())
            | 1;
        let reply = link.request(cmd::IDENTIFY, 0, 8, &nonce.to_le_bytes())?;
        let (cid, mid, link_kind) = (reply[10], reply[11], reply[12]);

        let port = models::port(vid, pid);
        let (family, known) = models::identify(vid, pid, cid, mid);
        let name = match models::model_name(cid, mid) {
            _ if family == Family::Noctua => "Pulsar Feinmann F01 Noctua Edition".to_owned(),
            Some(model) => format!("Pulsar {model}"),
            None if product.is_empty() => format!("不明な機種 ({vid:04x}:{pid:04x})"),
            None => product.to_owned(),
        };
        let connection = match (port, link_kind) {
            (Some(p), _) => p.connection,
            (None, 2) => Connection::Wired,
            (None, _) => Connection::Wireless,
        };
        // 2 バイトの各桁がそのままバージョン番号 (02 18 → 2.18)
        let firmware = link
            .query(cmd::FIRMWARE)
            .ok()
            // Areson では意味のある値が返らない
            .filter(|_| family != Family::Areson)
            .map(|r| format!("{:x}.{:02x}", r[6], r[7]));

        Ok(Self {
            link,
            family,
            caps: models::capabilities(family, mid, port.map_or(1000, |p| p.max_polling)),
            info: DeviceInfo {
                name,
                vid,
                pid,
                connection,
                firmware,
                model_id: Some(format!("{cid:02x}:{mid:02x}")),
                access: if known {
                    Access::Full
                } else {
                    Access::UnknownModel
                },
                beta: known && !models::is_verified(cid, mid, pid),
            },
        })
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

    fn switch_profile(&mut self, profile: u8) -> Result<()> {
        self.link.request(cmd::PROFILE_SET, 0, 1, &[profile])?;
        // 切替が効いていないまま続けると別プロファイルを書き換えてしまう
        if self.active_profile()? != profile {
            return Err(Error::Invalid(
                "プロファイルを切り替えられませんでした".into(),
            ));
        }
        Ok(())
    }

    /// メモリには使用中のプロファイルしか見えないので、必要なら一時的に
    /// 切り替える。失敗しても必ず元に戻す。
    fn with_profile<T>(
        &mut self,
        profile: u8,
        f: impl FnOnce(&mut Self) -> Result<T>,
    ) -> Result<T> {
        self.check_profile(profile)?;
        let home = self.active_profile()?;
        if home == profile {
            return f(self);
        }
        let result = self.switch_profile(profile).and_then(|()| f(self));
        let restored = self.switch_profile(home);
        // 元のエラーより、意図しないプロファイルのままになったことの方が重要
        restored.map_err(|_| Error::ProfileNotRestored(home + 1))?;
        result
    }

    fn load(&mut self) -> Result<(Memory, Settings)> {
        let bytes = self.link.read_memory(0, memory::SIZE)?;
        let dpi_table = match memory::dpi_table_range(self.family) {
            Some((at, len)) => self.link.read_memory(at, len)?,
            None => Vec::new(),
        };
        let memory = Memory::new(self.family, bytes, dpi_table);
        let settings = memory.settings(&self.caps, |at| {
            self.link.read_memory(at, memory::SHORTCUT_LEN)
        })?;
        Ok((memory, settings))
    }
}

/// ドングル経由ではマウス本体が寝ていることがある。
fn wait_until_awake(link: &mut Link) -> Result<()> {
    for attempt in 0..4 {
        if attempt > 0 {
            std::thread::sleep(Duration::from_millis(250));
        }
        match link.query(cmd::STATUS) {
            Ok(reply) if reply[6] == 1 => return Ok(()),
            Ok(_) => {}
            Err(Error::Timeout(_)) => break,
            Err(e) => return Err(e),
        }
    }
    Err(Error::Asleep)
}

impl Mouse for PulsarMouse {
    fn info(&self) -> &DeviceInfo {
        &self.info
    }

    fn capabilities(&self) -> &Capabilities {
        &self.caps
    }

    fn battery(&mut self) -> Result<Battery> {
        let r = self.link.query(cmd::POWER)?;
        let millivolts = u16::from_be_bytes([r[8], r[9]]);
        Ok(Battery {
            percent: r[6].min(100),
            charging: r[7] != 0,
            millivolts: (millivolts != 0 && self.family != Family::Areson).then_some(millivolts),
        })
    }

    fn active_profile(&mut self) -> Result<u8> {
        Ok(self.link.query(cmd::PROFILE_GET)?[6])
    }

    fn set_active_profile(&mut self, profile: u8) -> Result<()> {
        if self.info.access != Access::Full {
            return Err(Error::Unverified);
        }
        self.check_profile(profile)?;
        self.switch_profile(profile)
    }

    fn read_settings(&mut self, profile: u8) -> Result<Settings> {
        self.with_profile(profile, |m| Ok(m.load()?.1))
    }

    fn write_settings(&mut self, profile: u8, settings: &Settings) -> Result<()> {
        if self.info.access != Access::Full {
            return Err(Error::Unverified);
        }
        self.with_profile(profile, |m| {
            let (memory, current) = m.load()?;
            let patches = memory.plan(&m.caps, &current, settings)?;
            for patch in &patches {
                m.link.write_memory(patch.addr, &patch.bytes)?;
            }
            for patch in &patches {
                if m.link.read_memory(patch.addr, patch.bytes.len())? != patch.bytes {
                    return Err(Error::Verify(patch.addr));
                }
            }
            Ok(())
        })
    }

    fn dump(&mut self, start: u16, len: u16) -> Result<Vec<u8>> {
        self.link.read_memory(start, len.into())
    }
}

#[cfg(test)]
mod tests {
    use super::protocol::{REPORT_LEN, build, checksum};
    use super::*;
    use crate::model::{Action, Button};
    use std::collections::VecDeque;
    use std::sync::{Arc, Mutex};

    /// プロファイルごとにメモリを持つ擬似マウス。
    struct Fake {
        memory: Vec<Vec<u8>>,
        active: usize,
        model: [u8; 3],
        awake: bool,
        /// 応答のレポート ID
        reply_id: u8,
        /// このアドレスへの書き込みは応答だけして捨てる
        stuck: Option<u16>,
        writes: usize,
        queue: VecDeque<[u8; REPORT_LEN]>,
    }

    #[derive(Clone)]
    struct FakeChannel(Arc<Mutex<Fake>>);

    impl Channel for FakeChannel {
        fn write(&mut self, r: &[u8]) -> Result<()> {
            assert_eq!(r.len(), REPORT_LEN);
            assert_eq!(checksum(&r[..16]), r[16]);
            let mut f = self.0.lock().unwrap();
            let addr = u16::from_be_bytes([r[3], r[4]]);
            let (a, n) = (usize::from(addr), usize::from(r[5]));
            // 無関係な通知が割り込んでも取り違えないこと
            f.queue.push_back(build(0x0a, 0, 10, &[0x40]));
            let mut reply = match r[1] {
                cmd::STATUS => build(cmd::STATUS, 0, 1, &[f.awake.into()]),
                cmd::IDENTIFY => {
                    let [cid, mid, kind] = f.model;
                    build(cmd::IDENTIFY, 0, 8, &[1, 2, 3, 4, cid, mid, kind])
                }
                cmd::FIRMWARE => build(cmd::FIRMWARE, 0, 2, &[0x02, 0x18]),
                cmd::POWER => build(cmd::POWER, 0, 2, &[87, 0, 0x0f, 0xa0]),
                cmd::PROFILE_GET => build(cmd::PROFILE_GET, 0, 1, &[f.active as u8]),
                cmd::PROFILE_SET => {
                    f.active = r[6].into();
                    build(cmd::PROFILE_SET, 0, 1, &[r[6]])
                }
                cmd::MEM_READ => {
                    let data = f.memory[f.active][a..a + n].to_vec();
                    build(cmd::MEM_READ, addr, r[5], &data)
                }
                cmd::MEM_WRITE => {
                    f.writes += 1;
                    if f.stuck != Some(addr) {
                        let active = f.active;
                        f.memory[active][a..a + n].copy_from_slice(&r[6..6 + n]);
                    }
                    build(cmd::MEM_WRITE, addr, r[5], &r[6..6 + n])
                }
                other => panic!("想定外のコマンド {other:02x}"),
            };
            reply[0] = f.reply_id;
            reply[16] = checksum(&reply[..16]);
            f.queue.push_back(reply);
            Ok(())
        }

        fn read(&mut self, buf: &mut [u8], _: Duration) -> Result<Option<usize>> {
            let Some(r) = self.0.lock().unwrap().queue.pop_front() else {
                return Ok(None);
            };
            buf[..REPORT_LEN].copy_from_slice(&r);
            Ok(Some(REPORT_LEN))
        }
    }

    fn put(m: &mut [u8], addr: usize, data: &[u8]) {
        m[addr..addr + data.len()].copy_from_slice(data);
        m[addr + data.len()] = checksum(data);
    }

    /// Xlite V3 相当の工場出荷状態。
    fn xlite_v3() -> FakeChannel {
        let mut m = vec![0xff; 0x300];
        for (addr, value) in [
            (0x00, 1),
            (0x02, 4),
            (0x04, 1),
            (0x0a, 1),
            (0x4c, 1),
            (0x4e, 0x80),
            (0x50, 3),
            (0x52, 1),
            (0xa9, 3),
            (0xab, 1),
            (0xad, 6),
            (0xaf, 0),
            (0xb1, 0),
            (0xb5, 0),
            (0xb7, 6),
        ] {
            put(&mut m, addr, &[value]);
        }
        for (i, low) in [7, 15, 31, 63].into_iter().enumerate() {
            put(&mut m, 0x0c + 4 * i, &[low, low, 0]);
            put(&mut m, 0x2c + 4 * i, &[255, 0, 0]);
        }
        for (i, raw) in [
            [1, 1, 0],
            [1, 2, 0],
            [1, 4, 0],
            [1, 8, 0],
            [1, 16, 0],
            [2, 1, 0],
        ]
        .iter()
        .enumerate()
        {
            put(&mut m, 0x60 + 4 * i, raw);
        }
        FakeChannel(Arc::new(Mutex::new(Fake {
            memory: vec![m; 4],
            active: 0,
            model: [0x06, 0x07, 0x01],
            awake: true,
            reply_id: REPORT_ID,
            stuck: None,
            writes: 0,
            queue: VecDeque::new(),
        })))
    }

    fn connect(fake: &FakeChannel, pid: u16) -> Result<PulsarMouse> {
        PulsarMouse::connect(Box::new(fake.clone()), VID_NORDIC, pid, "2.4G Dongle")
    }

    #[test]
    fn xlite_v3_on_4k_dongle() {
        let mut mouse = connect(&xlite_v3(), 0xf509).unwrap();
        assert_eq!(mouse.info().name, "Pulsar Xlite V3");
        assert_eq!(mouse.info().connection, Connection::Wireless);
        assert_eq!(mouse.info().firmware.as_deref(), Some("2.18"));
        assert_eq!(mouse.capabilities().polling_rates.last(), Some(&4000));
        let battery = mouse.battery().unwrap();
        assert_eq!((battery.percent, battery.millivolts), (87, Some(4000)));
        let s = mouse.read_settings(0).unwrap();
        let dpi: Vec<_> = s.dpi.unwrap().stages.iter().map(|s| s.dpi).collect();
        assert_eq!(dpi, [400, 800, 1600, 3200]);

        let want = Settings {
            polling_hz: Some(4000),
            sleep_secs: Some(120),
            ..Default::default()
        };
        mouse.write_settings(0, &want).unwrap();
        let s = mouse.read_settings(0).unwrap();
        assert_eq!((s.polling_hz, s.sleep_secs), (Some(4000), Some(120)));
    }

    #[test]
    fn editing_another_profile_restores_the_active_one() {
        let fake = xlite_v3();
        let mut mouse = connect(&fake, 0xf508).unwrap();
        let want = Settings {
            buttons: [(Button::Back, "ctrl+c".parse::<Action>().unwrap())].into(),
            ..Default::default()
        };
        mouse.write_settings(2, &want).unwrap();
        assert_eq!(mouse.active_profile().unwrap(), 0);
        assert_eq!(
            mouse.read_settings(2).unwrap().buttons[&Button::Back].to_string(),
            "ctrl+c"
        );
        assert_eq!(
            mouse.read_settings(0).unwrap().buttons[&Button::Back].to_string(),
            "back"
        );
        // 不正な設定で失敗した場合も戻ること
        let bad = Settings {
            debounce_ms: Some(99),
            ..Default::default()
        };
        assert!(mouse.write_settings(3, &bad).is_err());
        assert_eq!(mouse.active_profile().unwrap(), 0);
    }

    #[test]
    fn noctua_uses_its_own_dpi_table() {
        let fake = xlite_v3();
        {
            let mut f = fake.0.lock().unwrap();
            // cid / mid は資料に無いので、知らない番号でも動くこと
            f.model = [0x99, 0x01, 0x05];
            for m in &mut f.memory {
                m.resize(0x1c00, 0xff);
                put(m, 0x02, &[6]);
                put(m, 0x0a, &[6]);
                for (i, v) in [399u16, 799, 1599, 3199, 6399, 12799].iter().enumerate() {
                    let [lo, hi] = v.to_le_bytes();
                    put(m, 0x1b00 + 6 * i, &[lo, hi, lo, hi, 0]);
                }
            }
        }
        let before = fake.0.lock().unwrap().memory.clone();
        let open = |pid| PulsarMouse::connect(Box::new(fake.clone()), VID_PULSAR, pid, "").unwrap();
        assert_eq!(open(0x5504).info().connection, Connection::Wireless);
        let mut mouse = open(0x7507);
        assert_eq!(mouse.info().name, "Pulsar Feinmann F01 Noctua Edition");
        assert_eq!(mouse.info().access, Access::Full);
        assert!(mouse.info().beta);
        assert_eq!(mouse.capabilities().link_max_polling, 8000);

        let s = mouse.read_settings(0).unwrap();
        assert_eq!(s.lift_off.unwrap().to_string(), "1.2");
        assert_eq!(s.led, None);
        let mut dpi = s.dpi.unwrap();
        let values: Vec<_> = dpi.stages.iter().map(|s| s.dpi).collect();
        assert_eq!(values, [400, 800, 1600, 3200, 6400, 12800]);

        dpi.stages[5].dpi = 28393;
        let want = Settings {
            dpi: Some(dpi.clone()),
            sleep_secs: Some(1800),
            ..Default::default()
        };
        mouse.write_settings(1, &want).unwrap();
        assert_eq!(mouse.read_settings(1).unwrap().dpi, Some(dpi));
        // 変えた場所以外は 1 バイトも変わらないこと
        let mut expected = before.clone();
        put(&mut expected[1], 0x1b1e, &[0xe8, 0x6e, 0xe8, 0x6e, 0]);
        put(&mut expected[1], 0xad, &[180]);
        put(&mut expected[1], 0xb7, &[180]);
        assert!(fake.0.lock().unwrap().memory == expected);
    }

    /// 要求だけ、または応答だけを受け持つ口。
    struct HalfChannel {
        inner: FakeChannel,
        replies: bool,
    }

    impl Channel for HalfChannel {
        fn write(&mut self, r: &[u8]) -> Result<()> {
            assert!(!self.replies, "応答用の口には書かない");
            self.inner.write(r)
        }

        fn read(&mut self, buf: &mut [u8], t: Duration) -> Result<Option<usize>> {
            if self.replies {
                self.inner.read(buf, t)
            } else {
                Ok(None)
            }
        }
    }

    #[test]
    fn areson_replies_may_arrive_on_another_collection() {
        let fake = xlite_v3();
        fake.0.lock().unwrap().reply_id = REPORT_ID_ARESON;
        let half = |replies| -> Box<dyn Channel> {
            Box::new(HalfChannel {
                inner: fake.clone(),
                replies,
            })
        };
        let channel = SplitChannel {
            request: half(false),
            replies: vec![half(true)],
        };
        let mouse = PulsarMouse::connect(Box::new(channel), VID_ARESON, 0xfa7c, "").unwrap();
        assert_eq!(mouse.info().name, "Pulsar Xlite V3");

        let collection = |vid, pid, usage_page, path: &str| HidInterface {
            vid,
            pid,
            usage_page,
            usage: 2,
            interface: 1,
            product: String::new(),
            serial: String::new(),
            path: std::ffi::CString::new(path).unwrap(),
        };
        let found = PulsarDriver.detect(&[
            collection(VID_ARESON, 0xfa7c, 0x0001, "mouse"),
            collection(VID_ARESON, 0xfa7c, 0xff02, "main"),
            collection(VID_ARESON, 0xfa7c, 0xff06, "reply"),
            // 資料に無い USB ID の他社製品には触らない
            collection(VID_ARESON, 0x1234, 0xff02, "other"),
            collection(VID_PULSAR, 0x5406, 0xff02, "crazylight"),
            collection(VID_PULSAR, 0x5406, 0xff06, "unused"),
        ]);
        let pages: Vec<Vec<_>> = found
            .iter()
            .map(|d| d.interfaces.iter().map(|i| i.usage_page).collect())
            .collect();
        assert_eq!(pages, [vec![0xff02, 0xff06], vec![0xff02]]);
    }

    #[test]
    fn areson_is_writable_only_when_it_answers_as_pulsar() {
        let fake = xlite_v3();
        fake.0.lock().unwrap().reply_id = REPORT_ID_ARESON;
        let open =
            |pid| PulsarMouse::connect(Box::new(fake.clone()), VID_ARESON, pid, "2.4G Mouse");
        let want = Settings {
            debounce_ms: Some(1),
            ..Default::default()
        };

        // 同じ USB ID の他社製品
        fake.0.lock().unwrap().model = [0x02, 0x04, 0x00];
        let mut other = open(0xfa7c).unwrap();
        assert_eq!(other.info().access, Access::UnknownModel);
        assert!(!other.info().beta);
        assert!(other.write_settings(0, &want).is_err());
        assert_eq!(fake.0.lock().unwrap().writes, 0);

        fake.0.lock().unwrap().model = [0x06, 0x04, 0x02];
        let mut mouse = open(0xfa7b).unwrap();
        assert_eq!(mouse.info().name, "Pulsar X2 Wireless");
        assert_eq!(mouse.info().access, Access::Full);
        assert!(mouse.info().beta);
        assert_eq!(mouse.info().firmware, None);
        assert_eq!(mouse.battery().unwrap().millivolts, None);
        let s = mouse.read_settings(0).unwrap();
        // 資料で確かめられない項目は出さない
        assert_eq!((s.led, s.turbo, s.sleep_secs), (None, None, None));
        assert!(!s.buttons.contains_key(&Button::Dpi));
        assert_eq!(s.dpi.unwrap().stages[3].dpi, 3200);
        mouse.write_settings(0, &want).unwrap();
        assert_eq!(mouse.read_settings(0).unwrap().debounce_ms, Some(1));

        // 他の接続口では 0x09 の応答を受け取らない
        assert!(connect(&fake, 0xf508).is_err());
    }

    #[test]
    fn unknown_model_is_read_only() {
        // 同じ VID を使う他社製品
        let fake = xlite_v3();
        fake.0.lock().unwrap().model = [0x02, 0x20, 0x02];
        let mut mouse = connect(&fake, 0xf58f).unwrap();
        assert!(mouse.battery().is_ok());
        let want = Settings {
            debounce_ms: Some(1),
            ..Default::default()
        };
        assert!(matches!(
            mouse.write_settings(0, &want),
            Err(Error::Unverified)
        ));
        assert_eq!(fake.0.lock().unwrap().writes, 0);
    }

    #[test]
    fn detects_sleep_and_failed_writes() {
        let fake = xlite_v3();
        fake.0.lock().unwrap().awake = false;
        assert!(matches!(connect(&fake, 0xf508), Err(Error::Asleep)));

        fake.0.lock().unwrap().awake = true;
        fake.0.lock().unwrap().stuck = Some(0xa9);
        let mut mouse = connect(&fake, 0xf508).unwrap();
        let want = Settings {
            debounce_ms: Some(1),
            ..Default::default()
        };
        assert!(matches!(
            mouse.write_settings(0, &want),
            Err(Error::Verify(0xa9))
        ));
    }
}
