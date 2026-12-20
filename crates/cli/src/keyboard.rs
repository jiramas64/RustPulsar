//! `rpulsar keyboard` 以下のコマンド。

use crate::{Result, Switch};
use clap::{Args, Subcommand};
use rustpulsar_core::Access;
use rustpulsar_core::keyboard::{
    Backup, KeyTrigger, KeyboardSession, Travel, TriggerSettings, discover_keyboards,
};
use serde::Serialize;
use std::path::PathBuf;

#[derive(Args)]
#[command(args_conflicts_with_subcommands = true)]
pub struct KeyboardArgs {
    #[command(subcommand)]
    command: Option<Command>,
    /// 表示するキー。例: w,a,s,d
    #[arg(short, long, value_delimiter = ',', value_name = "キー,...")]
    key: Vec<String>,
    /// 同じ設定のキーをまとめず、1 キーずつ表示する
    #[arg(short, long)]
    all: bool,
}

#[derive(Subcommand)]
enum Command {
    /// スイッチ設定を変更する。指定した項目だけが変わる
    Set(SetArgs),
    /// 全キーのスイッチ設定をファイルに保存する
    Export { file: PathBuf },
    /// 保存したファイルからスイッチ設定を復元する
    Import { file: PathBuf },
    /// ベータ対応の機種で、元の設定を保存してから書き込みを有効にする
    EnableBeta,
}

#[derive(Args)]
struct SetArgs {
    /// 変更するキー。例: w,a,s,d
    #[arg(
        short,
        long,
        value_delimiter = ',',
        value_name = "キー,...",
        required_unless_present = "all"
    )]
    key: Vec<String>,
    /// 全キーを変更する
    #[arg(short, long, conflicts_with = "key")]
    all: bool,
    #[command(flatten)]
    change: Change,
}

#[derive(Args, Default)]
#[group(required = true, multiple = true)]
struct Change {
    /// 作動点 (mm)。リリース点を分けていないキーでは、リリース点も同じになる
    #[arg(long, value_name = "MM")]
    actuation: Option<Travel>,
    /// リリース点 (mm)
    #[arg(long, value_name = "MM")]
    release: Option<Travel>,
    /// ラピッドトリガー
    #[arg(long)]
    rapid_trigger: Option<Switch>,
    /// ラピッドトリガーの感度 (mm)。押しと戻しの両方
    #[arg(long, value_name = "MM", conflicts_with_all = ["rapid_press", "rapid_release"])]
    rapid: Option<Travel>,
    /// ラピッドトリガーの押し込み感度 (mm)
    #[arg(long, value_name = "MM")]
    rapid_press: Option<Travel>,
    /// ラピッドトリガーの戻り感度 (mm)
    #[arg(long, value_name = "MM")]
    rapid_release: Option<Travel>,
    /// 下のデッドゾーン (mm)
    #[arg(long, value_name = "MM")]
    bottom_deadzone: Option<Travel>,
}

impl Change {
    fn apply(&self, s: &mut TriggerSettings) {
        if let Some(v) = self.actuation {
            if s.release == s.actuation {
                s.release = v;
            }
            s.actuation = v;
        }
        if let Some(v) = self.release {
            s.release = v;
        }
        if let Some(v) = self.rapid_trigger {
            s.rapid_trigger = v.into();
        }
        if let Some(v) = self.rapid_press.or(self.rapid) {
            s.rapid_press = v;
        }
        if let Some(v) = self.rapid_release.or(self.rapid) {
            s.rapid_release = v;
        }
        if let Some(v) = self.bottom_deadzone {
            s.bottom_deadzone = v;
        }
    }
}

/// `number` はキーボードだけで数えた番号。1 から。
pub fn run(number: Option<usize>, args: &KeyboardArgs, json: bool) -> Result<()> {
    let mut session = open(number)?;
    match &args.command {
        None => {
            let mut keys = session.read_triggers()?;
            if !args.key.is_empty() {
                keys = select(&keys, &args.key)?;
            }
            show(&session, &keys, args.all || !args.key.is_empty(), json)
        }
        Some(Command::Set(set)) => {
            let current = session.read_triggers()?;
            let mut keys = if set.all {
                current
            } else {
                select(&current, &set.key)?
            };
            for key in &mut keys {
                set.change.apply(&mut key.settings);
            }
            write(&mut session, &keys)?;
            let positions: Vec<_> = keys.iter().map(|k| k.position).collect();
            let mut after = session.read_triggers()?;
            after.retain(|k| positions.contains(&k.position));
            if !json {
                println!("{} キーを設定しました", after.len());
            }
            show(&session, &after, false, json)
        }
        Some(Command::Export { file }) => {
            let keys = session.read_triggers()?;
            let backup = Backup::new(session.info(), keys);
            std::fs::write(file, serde_json::to_string_pretty(&backup)?)?;
            println!("{} に保存しました", file.display());
            Ok(())
        }
        Some(Command::Import { file }) => {
            let backup: Backup = serde_json::from_str(&std::fs::read_to_string(file)?)?;
            if backup.model_id != session.info().model_id {
                return Err(format!(
                    "別の機種の設定です (ファイル: {}、接続中: {})",
                    backup.model,
                    session.info().name
                )
                .into());
            }
            write(&mut session, &backup.keys)?;
            println!("{} キーの設定を復元しました", backup.keys.len());
            Ok(())
        }
        Some(Command::EnableBeta) => {
            if !session.info().beta {
                println!("この機種では必要ありません");
                return Ok(());
            }
            let path = session.enable_beta()?;
            println!("{} への書き込みを有効にしました", session.info().name);
            println!("元の設定: {}", path.display());
            println!("戻すには、keyboard import でこのファイルを指定してください。");
            println!("まず 1 キーだけ変えて、動作を確かめることをお勧めします。");
            Ok(())
        }
    }
}

fn open(number: Option<usize>) -> Result<KeyboardSession> {
    let devices = discover_keyboards()?;
    let device = match (number, &devices[..]) {
        (_, []) => return Err("対応キーボードが見つかりません".into()),
        (None, [only]) => only,
        (None, _) => {
            return Err(
                "複数のキーボードがつながっています。list で番号を確認し、-d で指定してください"
                    .into(),
            );
        }
        (Some(n), _) => n
            .checked_sub(1)
            .and_then(|i| devices.get(i))
            .ok_or("その番号はキーボードではありません。list で確認してください")?,
    };
    Ok(device.open()?)
}

const ENABLE_HINT: &str = "ベータ対応の機種です。表示が公式ドライバーと同じ値かを確かめてから、\
     rpulsar keyboard enable-beta で書き込みを有効にしてください";

/// キー数に比例して時間がかかるので、多いときは先に知らせる。
fn write(session: &mut KeyboardSession, keys: &[KeyTrigger]) -> Result<()> {
    if session.info().access == Access::Locked {
        return Err(format!("{ENABLE_HINT}\n変更は行っていません").into());
    }
    if keys.len() > 10 {
        eprintln!("書き込み中です。終わるまでケーブルを抜かないでください…");
    }
    Ok(session.write_triggers(keys)?)
}

fn select(keys: &[KeyTrigger], names: &[String]) -> Result<Vec<KeyTrigger>> {
    for name in names {
        if !keys.iter().any(|k| k.name.eq_ignore_ascii_case(name)) {
            return Err(format!("キー {name} はありません").into());
        }
    }
    Ok(keys
        .iter()
        .filter(|k| names.iter().any(|n| k.name.eq_ignore_ascii_case(n)))
        .cloned()
        .collect())
}

fn show(session: &KeyboardSession, keys: &[KeyTrigger], each: bool, json: bool) -> Result<()> {
    let info = session.info();
    if json {
        #[derive(Serialize)]
        struct Output<'a> {
            device: &'a rustpulsar_core::DeviceInfo,
            keys: &'a [KeyTrigger],
        }
        let out = Output { device: info, keys };
        println!("{}", serde_json::to_string_pretty(&out)?);
        return Ok(());
    }
    let firmware = info.firmware.as_deref().unwrap_or("不明");
    println!("{} (ファームウェア {firmware})", info.name);
    if info.access == Access::Locked {
        println!("  ※ {ENABLE_HINT}");
    } else {
        for notice in [info.beta_notice(), info.access.notice()].iter().flatten() {
            println!("  ※ {notice}");
        }
    }
    if each {
        for key in keys {
            println!("{:12} {}", key.name, describe(&key.settings));
        }
        return Ok(());
    }
    for (settings, names) in group_keys(keys) {
        println!("{} キー: {}", names.len(), names.join(" "));
        println!("  {}", describe(&settings));
    }
    Ok(())
}

/// 同じ設定のキーをまとめる。多い順。
fn group_keys(keys: &[KeyTrigger]) -> Vec<(TriggerSettings, Vec<&str>)> {
    let mut groups: Vec<(TriggerSettings, Vec<&str>)> = Vec::new();
    for key in keys {
        match groups.iter_mut().find(|(s, _)| *s == key.settings) {
            Some((_, names)) => names.push(&key.name),
            None => groups.push((key.settings, vec![&key.name])),
        }
    }
    groups.sort_by_key(|(_, names)| std::cmp::Reverse(names.len()));
    groups
}

fn describe(s: &TriggerSettings) -> String {
    let rapid = if s.rapid_trigger {
        format!("オン (押し {} / 戻し {})", s.rapid_press, s.rapid_release)
    } else {
        "オフ".into()
    };
    format!(
        "作動点 {}  リリース点 {}  ラピッドトリガー {rapid}  下デッドゾーン {}  [mm]  モード {}",
        s.actuation,
        s.release,
        s.bottom_deadzone,
        s.mode.label()
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustpulsar_core::keyboard::KeyMode;

    #[test]
    fn release_follows_actuation_unless_separated() {
        let mut s = TriggerSettings {
            mode: KeyMode::Normal,
            actuation: Travel(500),
            release: Travel(500),
            rapid_trigger: true,
            rapid_press: Travel(125),
            rapid_release: Travel(125),
            bottom_deadzone: Travel(100),
        };
        let change = Change {
            actuation: Some(Travel(800)),
            rapid: Some(Travel(50)),
            ..Default::default()
        };
        change.apply(&mut s);
        assert_eq!((s.actuation, s.release), (Travel(800), Travel(800)));
        assert_eq!((s.rapid_press, s.rapid_release), (Travel(50), Travel(50)));
        // 分けてあれば、浅くても深くても残す
        for release in [Travel(600), Travel(2800)] {
            s.release = release;
            change.apply(&mut s);
            assert_eq!(s.release, release);
        }
    }
}
