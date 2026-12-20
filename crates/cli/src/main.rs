mod keyboard;

use clap::{Args, Parser, Subcommand, ValueEnum};
use rustpulsar_core::keyboard::{KeyboardDevice, discover_keyboards};
use rustpulsar_core::{
    Action, Button, Capabilities, Connection, Device, DpiStage, Led, LedMode, LiftOff, Rgb,
    Session, Settings, discover, open_responsive,
};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::process::ExitCode;
use std::time::{Duration, Instant};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

const WAKE_TIMEOUT: Duration = Duration::from_secs(15);

/// ゲーミングマウスの設定・電池確認ツール
#[derive(Parser)]
#[command(name = "rpulsar", version)]
struct Cli {
    /// 使うデバイスの番号 (list で確認)。省略時は応答するものを自動で選ぶ
    #[arg(short, long, global = true, value_name = "番号")]
    device: Option<usize>,
    /// JSON で出力する
    #[arg(long, global = true)]
    json: bool,
    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Subcommand)]
enum Command {
    /// 接続中のマウスとキーボードを一覧表示する
    List,
    /// 電池残量を表示する
    Battery,
    /// 機種・電池・設定を表示する (サブコマンド省略時の動作)
    Get {
        /// プロファイル番号。省略時は使用中のもの
        #[arg(short, long)]
        profile: Option<u8>,
    },
    /// 設定を変更する。指定した項目だけが変わる
    Set(SetArgs),
    /// 使用するプロファイルを切り替える
    Profile {
        /// プロファイル番号
        number: u8,
    },
    /// 全プロファイルの設定をファイルに保存する
    Export { file: PathBuf },
    /// 保存したファイルから設定を復元する
    Import { file: PathBuf },
    /// キーボードのスイッチ設定 (作動点、ラピッドトリガーなど) を表示・変更する
    Keyboard(keyboard::KeyboardArgs),
    /// 設定メモリを 16 進で表示する (解析用)
    Dump {
        #[arg(long, default_value_t = 512)]
        len: u16,
    },
}

#[derive(Args)]
#[command(arg_required_else_help = true)]
struct SetArgs {
    /// プロファイル番号。省略時は使用中のもの
    #[arg(short, long)]
    profile: Option<u8>,
    /// DPI の各段。例: 400,800,1600
    #[arg(long, value_delimiter = ',', value_name = "DPI,...")]
    dpi: Vec<u32>,
    /// 使用する DPI の段 (1 から)
    #[arg(long, value_name = "段")]
    stage: Option<usize>,
    /// DPI 段の色。例: 1=#ff0000 (複数指定可)
    #[arg(long, value_parser = parse_color, value_name = "段=#RRGGBB")]
    color: Vec<(usize, Rgb)>,
    /// ポーリングレート (Hz)
    #[arg(long, value_name = "HZ")]
    polling: Option<u32>,
    /// リフトオフディスタンス (mm)
    #[arg(long, value_name = "MM")]
    lod: Option<LiftOff>,
    /// デバウンス時間 (ms)
    #[arg(long, value_name = "MS")]
    debounce: Option<u8>,
    /// モーションシンク
    #[arg(long)]
    motion_sync: Option<Switch>,
    /// 直線補正
    #[arg(long)]
    angle_snap: Option<Switch>,
    /// リップルコントロール
    #[arg(long)]
    ripple: Option<Switch>,
    /// ターボモード
    #[arg(long)]
    turbo: Option<Switch>,
    /// スリープまでの秒数 (10 秒単位)
    #[arg(long, value_name = "秒")]
    sleep: Option<u32>,
    /// LED の点灯方法
    #[arg(long)]
    led: Option<LedArg>,
    /// LED の明るさ (0-255)
    #[arg(long)]
    brightness: Option<u8>,
    /// LED の明滅の速さ (1-5)
    #[arg(long)]
    led_speed: Option<u8>,
    /// ボタン割り当て。例: back=ctrl+c, dpi=volume-up (複数指定可)
    #[arg(long, value_parser = parse_button, value_name = "ボタン=動作")]
    button: Vec<(Button, Action)>,
}

#[derive(Clone, Copy, ValueEnum)]
enum Switch {
    On,
    Off,
}

impl From<Switch> for bool {
    fn from(s: Switch) -> bool {
        matches!(s, Switch::On)
    }
}

#[derive(Clone, Copy, ValueEnum)]
enum LedArg {
    Off,
    Steady,
    Breathing,
}

fn parse_color(s: &str) -> std::result::Result<(usize, Rgb), String> {
    let (stage, color) = s
        .split_once('=')
        .ok_or("段=#RRGGBB の形で指定してください")?;
    match stage.parse() {
        Ok(n) if n >= 1 => Ok((n, color.parse()?)),
        _ => Err("段は 1 以上の数字です".into()),
    }
}

fn parse_button(s: &str) -> std::result::Result<(Button, Action), String> {
    let (button, action) = s
        .split_once('=')
        .ok_or("ボタン=動作 の形で指定してください")?;
    Ok((button.parse()?, action.parse()?))
}

#[derive(Serialize, Deserialize)]
struct Backup {
    model: String,
    model_id: Option<String>,
    profiles: Vec<Settings>,
}

fn main() -> ExitCode {
    match run(Cli::parse()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("エラー: {e}");
            ExitCode::FAILURE
        }
    }
}

fn run(cli: Cli) -> Result<()> {
    let devices = discover()?;
    let command = cli.command.unwrap_or(Command::Get { profile: None });
    if let Command::List = command {
        return list(&devices, &discover_keyboards()?, cli.json);
    }
    if let Command::Keyboard(args) = &command {
        // 番号は list と同じく、マウスに続けて数える
        let number = cli.device.map(|n| n.saturating_sub(devices.len()));
        return keyboard::run(number, args, cli.json);
    }
    if devices.is_empty() {
        return Err(rustpulsar_core::Error::NotFound.into());
    }
    let targets = match cli.device {
        None => &devices[..],
        Some(n) if (1..=devices.len()).contains(&n) => &devices[n - 1..n],
        Some(n) => {
            return Err(format!("マウス {n} はありません (1〜{})", devices.len()).into());
        }
    };
    // 片方が寝ていると、もう片方に書き込んでしまう。同じメーカーの接続口が
    // 並ぶのは 1 台を充電しながら使っているときなので、止めない
    let writes = matches!(
        command,
        Command::Set(_) | Command::Profile { .. } | Command::Import { .. }
    );
    if writes
        && targets
            .iter()
            .any(|d| d.driver.id() != targets[0].driver.id())
    {
        return Err(
            "複数のマウスがつながっています。list で番号を確認し、-d で指定してください".into(),
        );
    }
    let mut mouse = open_when_awake(targets)?;

    match command {
        Command::List | Command::Keyboard(_) => unreachable!("処理済み"),
        Command::Battery => {
            let b = mouse.battery()?;
            if cli.json {
                #[derive(Serialize)]
                struct Output<'a> {
                    device: &'a str,
                    #[serde(flatten)]
                    battery: rustpulsar_core::Battery,
                }
                let out = Output {
                    device: &mouse.info().name,
                    battery: b,
                };
                println!("{}", serde_json::to_string(&out)?);
            } else {
                // 自動で選んだときは、どのマウスの残量か分かるようにする
                if targets.len() > 1 {
                    print!("{}: ", mouse.info().name);
                }
                println!(
                    "{}%{}",
                    b.percent,
                    if b.charging { " (充電中)" } else { "" }
                );
            }
        }
        Command::Get { profile } => get(&mut mouse, profile, cli.json)?,
        Command::Set(args) => {
            let profile = target_profile(&mut mouse, args.profile)?;
            let current = mouse.read_settings(profile)?;
            let desired = args.apply(&current, mouse.capabilities())?;
            mouse.write_settings(profile, &desired)?;
            let after = mouse.read_settings(profile)?;
            if cli.json {
                println!("{}", serde_json::to_string_pretty(&after)?);
            } else {
                println!("プロファイル {} を更新しました", profile + 1);
                print_settings(&after, mouse.capabilities());
            }
        }
        Command::Profile { number } => {
            mouse.set_active_profile(to_index(number)?)?;
            println!("プロファイル {number} に切り替えました");
        }
        Command::Export { file } => {
            let profiles = (0..mouse.capabilities().profiles)
                .map(|p| mouse.read_settings(p))
                .collect::<std::result::Result<_, _>>()?;
            let backup = Backup {
                model: mouse.info().name.clone(),
                model_id: mouse.info().model_id.clone(),
                profiles,
            };
            std::fs::write(&file, serde_json::to_string_pretty(&backup)?)?;
            println!("{} に保存しました", file.display());
        }
        Command::Import { file } => {
            let backup: Backup = serde_json::from_str(&std::fs::read_to_string(&file)?)?;
            if backup.model_id != mouse.info().model_id {
                return Err(format!(
                    "別の機種の設定です (ファイル: {}、接続中: {})",
                    backup.model,
                    mouse.info().name
                )
                .into());
            }
            for (i, settings) in backup.profiles.iter().enumerate() {
                mouse
                    .write_settings(i as u8, settings)
                    .map_err(|e| format!("プロファイル {}: {e}", i + 1))?;
            }
            println!("{} 個のプロファイルを復元しました", backup.profiles.len());
        }
        Command::Dump { len } => {
            for (n, row) in mouse.dump(0, len)?.chunks(16).enumerate() {
                let hex: Vec<_> = row.iter().map(|b| format!("{b:02x}")).collect();
                println!("{:04x}: {}", n * 16, hex.join(" "));
            }
        }
    }
    Ok(())
}

/// ワイヤレスのマウスはすぐ寝るので、動かしてもらうまで少し待つ。
fn open_when_awake(devices: &[Device]) -> Result<Session> {
    let deadline = Instant::now() + WAKE_TIMEOUT;
    let mut prompted = false;
    loop {
        match open_responsive(devices) {
            Ok((_, session)) => return Ok(session),
            Err(rustpulsar_core::Error::Asleep) if Instant::now() < deadline => {
                if !prompted {
                    eprintln!("マウスがスリープ中です。動かしてください…");
                    prompted = true;
                }
            }
            Err(e) => return Err(e.into()),
        }
    }
}

fn list(devices: &[Device], keyboards: &[KeyboardDevice], json: bool) -> Result<()> {
    let names: Vec<_> = devices
        .iter()
        .map(|d| d.name.clone())
        .chain(keyboards.iter().map(|k| format!("{} (キーボード)", k.name)))
        .collect();
    if json {
        println!("{}", serde_json::to_string(&names)?);
    } else if names.is_empty() {
        println!("対応機器は見つかりませんでした");
    } else {
        for (i, name) in names.iter().enumerate() {
            println!("{}: {name}", i + 1);
        }
    }
    Ok(())
}

fn to_index(number: u8) -> Result<u8> {
    Ok(number
        .checked_sub(1)
        .ok_or("プロファイルは 1 から数えます")?)
}

fn target_profile(mouse: &mut Session, number: Option<u8>) -> Result<u8> {
    match number {
        Some(n) => to_index(n),
        None => Ok(mouse.active_profile()?),
    }
}

fn get(mouse: &mut Session, profile: Option<u8>, json: bool) -> Result<()> {
    let active = mouse.active_profile()?;
    let profile = target_profile(mouse, profile)?;
    let battery = mouse.battery()?;
    let settings = mouse.read_settings(profile)?;
    let info = mouse.info();
    if json {
        #[derive(Serialize)]
        struct Output<'a> {
            device: &'a rustpulsar_core::DeviceInfo,
            battery: rustpulsar_core::Battery,
            active_profile: u8,
            profile: u8,
            settings: Settings,
        }
        let out = Output {
            device: info,
            battery,
            active_profile: active + 1,
            profile: profile + 1,
            settings,
        };
        println!("{}", serde_json::to_string_pretty(&out)?);
        return Ok(());
    }
    let connection = match info.connection {
        Connection::Wired => "有線",
        Connection::Wireless => "ワイヤレス",
    };
    let firmware = info.firmware.as_deref().unwrap_or("不明");
    println!("{} ({connection}, ファームウェア {firmware})", info.name);
    for notice in [info.beta_notice(), info.access.notice()].iter().flatten() {
        println!("  ※ {notice}");
    }
    let charging = if battery.charging { "、充電中" } else { "" };
    let volts = battery
        .millivolts
        .map(|mv| format!("、{:.2} V", f32::from(mv) / 1000.0))
        .unwrap_or_default();
    println!("電池: {}%{charging}{volts}", battery.percent);
    let mark = if profile == active {
        " (使用中)"
    } else {
        ""
    };
    println!("プロファイル {}{mark}", profile + 1);
    print_settings(&settings, mouse.capabilities());
    Ok(())
}

fn print_settings(s: &Settings, caps: &Capabilities) {
    let on_off = |b: &bool| if *b { "オン" } else { "オフ" }.to_owned();
    let row = |name: &str, value: Option<String>| {
        if let Some(value) = value {
            println!("  {name}: {value}");
        }
    };
    if let Some(dpi) = &s.dpi {
        for (i, stage) in dpi.stages.iter().enumerate() {
            let mark = if i == dpi.active { " ←使用中" } else { "" };
            let color = stage.color.map(|c| format!(" {c}")).unwrap_or_default();
            row(
                &format!("DPI {}", i + 1),
                Some(format!("{}{color}{mark}", stage.dpi)),
            );
        }
    }
    row(
        "ポーリングレート",
        s.polling_hz.map(|hz| {
            if hz > caps.link_max_polling {
                format!("{hz} Hz (この接続では最大 {} Hz)", caps.link_max_polling)
            } else {
                format!("{hz} Hz")
            }
        }),
    );
    row("LOD", s.lift_off.map(|l| format!("{l} mm")));
    row("デバウンス", s.debounce_ms.map(|ms| format!("{ms} ms")));
    row("モーションシンク", s.motion_sync.as_ref().map(on_off));
    row("直線補正", s.angle_snap.as_ref().map(on_off));
    row(
        "リップルコントロール",
        s.ripple_control.as_ref().map(on_off),
    );
    row("ターボモード", s.turbo.as_ref().map(on_off));
    row("スリープ", s.sleep_secs.map(|v| format!("{v} 秒")));
    row(
        "LED",
        s.led.map(|led| match led.mode {
            LedMode::Off => "消灯".to_owned(),
            LedMode::Steady => format!("点灯 (明るさ {})", led.brightness),
            LedMode::Breathing => format!("明滅 (速さ {})", led.speed),
        }),
    );
    for (button, action) in &s.buttons {
        row(button.label(), Some(action.to_string()));
    }
}

impl SetArgs {
    /// 段数の変更や LED の一部変更は現在値と合成する必要がある。
    fn apply(&self, current: &Settings, caps: &Capabilities) -> Result<Settings> {
        let mut dpi = None;
        if !self.dpi.is_empty() || self.stage.is_some() || !self.color.is_empty() {
            let mut d = current
                .dpi
                .clone()
                .ok_or("この機種の DPI 設定は読み取れません")?;
            if !self.dpi.is_empty() {
                d.stages = self
                    .dpi
                    .iter()
                    .map(|&dpi| DpiStage { dpi, color: None })
                    .collect();
                d.active = d.active.min(d.stages.len() - 1);
            }
            if let Some(stage) = self.stage {
                d.active = stage.checked_sub(1).ok_or("段は 1 から数えます")?;
            }
            for &(stage, color) in &self.color {
                let count = d.stages.len();
                d.stages
                    .get_mut(stage - 1)
                    .ok_or_else(|| format!("DPI は {count} 段までしかありません"))?
                    .color = Some(color);
            }
            dpi = Some(d);
        }
        let mut led = None;
        if self.led.is_some() || self.brightness.is_some() || self.led_speed.is_some() {
            let now = current.led.ok_or("この機種の LED 設定は読み取れません")?;
            led = Some(Led {
                mode: match self.led {
                    Some(LedArg::Off) => LedMode::Off,
                    Some(LedArg::Steady) => LedMode::Steady,
                    Some(LedArg::Breathing) => LedMode::Breathing,
                    None => now.mode,
                },
                brightness: self.brightness.unwrap_or(now.brightness),
                speed: self.led_speed.unwrap_or(now.speed),
            });
        }
        if let Some((b, _)) = self.button.iter().find(|(b, _)| !caps.buttons.contains(b)) {
            return Err(format!("この機種に {} はありません", b.label()).into());
        }
        Ok(Settings {
            polling_hz: self.polling,
            dpi,
            lift_off: self.lod,
            debounce_ms: self.debounce,
            motion_sync: self.motion_sync.map(Into::into),
            angle_snap: self.angle_snap.map(Into::into),
            ripple_control: self.ripple.map(Into::into),
            turbo: self.turbo.map(Into::into),
            sleep_secs: self.sleep,
            led,
            buttons: self.button.iter().copied().collect(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::CommandFactory;

    #[test]
    fn cli_definition_is_valid() {
        Cli::command().debug_assert();
    }
}
