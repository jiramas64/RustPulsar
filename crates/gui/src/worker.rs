//! 機器との通信を受け持つスレッド。通信中も画面を固まらせない。
//! 接続は操作ごとに開閉し、CLI と同時に使えるようにする。

use eframe::egui;
use rustpulsar_core::keyboard::{
    KeyCap, KeyTrigger, KeyboardDevice, KeyboardSession, TriggerLimits, discover_keyboards,
};
use rustpulsar_core::{
    Battery, Capabilities, Device, DeviceInfo, Error, Result, Session, Settings, discover,
    open_responsive,
};
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Mutex, MutexGuard, PoisonError};

/// 書き込みの間だけ握る。
static WRITING: Mutex<()> = Mutex::new(());

/// 途中の書き込みがあれば終わるまで待つ。戻り値を持っている間は次が始まらない。
pub fn finish_writes() -> MutexGuard<'static, ()> {
    WRITING.lock().unwrap_or_else(PoisonError::into_inner)
}

/// 操作対象。`None` なら応答するものを自動で選ぶ。番号で覚えると、抜き差しで
/// 別のマウスに書き込む恐れがある。
pub type Target = Option<Device>;

pub enum Request {
    /// 全情報を読み直す。`profile` が `None` なら使用中のものを読む。
    Load {
        device: Target,
        profile: Option<u8>,
    },
    Battery {
        device: Target,
    },
    Apply {
        device: Target,
        profile: u8,
        changes: Settings,
    },
    Activate {
        device: Target,
        profile: u8,
    },
    LoadKeys {
        device: Option<KeyboardDevice>,
    },
    ApplyKeys {
        device: Option<KeyboardDevice>,
        keys: Vec<KeyTrigger>,
    },
    EnableBeta {
        device: Option<KeyboardDevice>,
    },
}

pub enum Event {
    Devices(Vec<Device>),
    Opened(Device),
    Loaded(Box<Snapshot>),
    Battery(Battery),
    /// 書き込みが終わり、直後に `Loaded` が続く。
    Applied,
    /// 定期確認や読み込みの時点でスリープしていた。
    Asleep,
    /// 接続できない、または読めない。
    Unavailable(Error),
    /// 接続はできているが、操作が失敗した。
    Failed(Error),
    Keyboard(KeyboardEvent),
}

/// 意味は [`Event`] の同名のものと同じ。
pub enum KeyboardEvent {
    Devices(Vec<KeyboardDevice>),
    Opened(KeyboardDevice),
    Loaded(Box<KeyboardSnapshot>),
    /// 書き込みが有効になり、直後に `Loaded` が続く。元の設定の保存先を持つ。
    Enabled(PathBuf),
    Applied,
    Unavailable(Error),
    Failed(Error),
}

pub struct KeyboardSnapshot {
    pub info: DeviceInfo,
    pub limits: TriggerLimits,
    pub layout: Vec<KeyCap>,
    pub keys: Vec<KeyTrigger>,
}

pub struct Snapshot {
    pub info: DeviceInfo,
    pub caps: Capabilities,
    pub battery: Battery,
    pub active_profile: u8,
    pub profile: u8,
    pub settings: Settings,
}

pub fn spawn(ctx: egui::Context) -> (Sender<Request>, Receiver<Event>) {
    let (request_tx, request_rx) = channel();
    let (event_tx, event_rx) = channel();
    std::thread::spawn(move || {
        for request in request_rx {
            let emit = |event| {
                // 画面が閉じていれば受け手がいないだけなので無視してよい
                let _ = event_tx.send(event);
                ctx.request_repaint();
            };
            let user_action = matches!(
                request,
                Request::Apply { .. } | Request::Activate { .. } | Request::ApplyKeys { .. }
            );
            let keyboard = matches!(
                request,
                Request::LoadKeys { .. } | Request::ApplyKeys { .. } | Request::EnableBeta { .. }
            );
            let _writing = user_action.then(finish_writes);
            match handle(request, &emit) {
                Ok(()) => {}
                Err(e) if keyboard => emit(Event::Keyboard(KeyboardEvent::Unavailable(e))),
                Err(Error::Asleep) if !user_action => emit(Event::Asleep),
                Err(e @ Error::Asleep) => emit(Event::Failed(e)),
                Err(e) => emit(Event::Unavailable(e)),
            }
        }
    });
    (request_tx, event_rx)
}

fn open(target: Target, emit: &impl Fn(Event)) -> Result<Session> {
    let devices = discover()?;
    emit(Event::Devices(devices.clone()));
    match target {
        Some(target) => devices
            .iter()
            .find(|d| d.same_as(&target))
            .ok_or(Error::NotFound)?
            .open(),
        None => {
            let (i, session) = open_responsive(&devices)?;
            emit(Event::Opened(devices[i].clone()));
            Ok(session)
        }
    }
}

fn open_keyboard(
    target: Option<KeyboardDevice>,
    emit: &impl Fn(KeyboardEvent),
) -> Result<KeyboardSession> {
    let devices = discover_keyboards()?;
    emit(KeyboardEvent::Devices(devices.clone()));
    if let Some(target) = target {
        let found = devices
            .iter()
            .find(|d| d.interface.path == target.interface.path);
        return found.ok_or(Error::NotFound)?.open();
    }
    let mut error = Error::NotFound;
    for device in devices {
        match device.open() {
            Ok(session) => {
                emit(KeyboardEvent::Opened(device));
                return Ok(session);
            }
            Err(e) => error = e,
        }
    }
    Err(error)
}

fn load_keys(keyboard: &mut KeyboardSession, emit: &impl Fn(KeyboardEvent)) -> Result<()> {
    let keys = keyboard.read_triggers()?;
    let snapshot = KeyboardSnapshot {
        layout: keyboard.layout(&keys),
        keys,
        info: keyboard.info().clone(),
        limits: keyboard.limits(),
    };
    emit(KeyboardEvent::Loaded(Box::new(snapshot)));
    Ok(())
}

fn handle(request: Request, emit: &impl Fn(Event)) -> Result<()> {
    match request {
        Request::Load { device, profile } => {
            let mut mouse = open(device, emit)?;
            load(&mut mouse, profile, emit)
        }
        Request::Battery { device } => {
            let battery = open(device, emit)?.battery()?;
            emit(Event::Battery(battery));
            Ok(())
        }
        Request::Apply {
            device,
            profile,
            changes,
        } => {
            let mut mouse = open(device, emit)?;
            match mouse.write_settings(profile, &changes) {
                Ok(()) => {
                    emit(Event::Applied);
                    load(&mut mouse, Some(profile), emit)
                }
                Err(e) => {
                    emit(Event::Failed(e));
                    Ok(())
                }
            }
        }
        Request::Activate { device, profile } => {
            let mut mouse = open(device, emit)?;
            if let Err(e) = mouse.set_active_profile(profile) {
                emit(Event::Failed(e));
            }
            load(&mut mouse, Some(profile), emit)
        }
        Request::LoadKeys { device } => {
            let emit = |e| emit(Event::Keyboard(e));
            load_keys(&mut open_keyboard(device, &emit)?, &emit)
        }
        Request::EnableBeta { device } => {
            let emit = |e| emit(Event::Keyboard(e));
            let mut keyboard = open_keyboard(device, &emit)?;
            match keyboard.enable_beta() {
                Ok(path) => {
                    emit(KeyboardEvent::Enabled(path));
                    load_keys(&mut keyboard, &emit)
                }
                Err(e) => {
                    emit(KeyboardEvent::Failed(e));
                    Ok(())
                }
            }
        }
        Request::ApplyKeys { device, keys } => {
            let emit = |e| emit(Event::Keyboard(e));
            let mut keyboard = open_keyboard(device, &emit)?;
            match keyboard.write_triggers(&keys) {
                Ok(()) => {
                    emit(KeyboardEvent::Applied);
                    load_keys(&mut keyboard, &emit)
                }
                // 書く前に拒否されたので、編集中の内容を残す
                Err(e @ Error::Invalid(_)) => {
                    emit(KeyboardEvent::Failed(e));
                    Ok(())
                }
                // 一部だけ書けているかもしれないので、実際の状態を見せる
                Err(e) => {
                    load_keys(&mut keyboard, &emit)?;
                    emit(KeyboardEvent::Failed(e));
                    Ok(())
                }
            }
        }
    }
}

fn load(mouse: &mut Session, profile: Option<u8>, emit: &impl Fn(Event)) -> Result<()> {
    let active_profile = mouse.active_profile()?;
    let profile = profile.unwrap_or(active_profile);
    let snapshot = Snapshot {
        battery: mouse.battery()?,
        settings: mouse.read_settings(profile)?,
        info: mouse.info().clone(),
        caps: mouse.capabilities().clone(),
        active_profile,
        profile,
    };
    emit(Event::Loaded(Box::new(snapshot)));
    Ok(())
}
