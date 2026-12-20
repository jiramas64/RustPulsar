#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod keyboard;
mod worker;

use eframe::egui::{self, RichText};
use keyboard::KeyboardPane;
use rustpulsar_core::keys::NAMED_ACTIONS;
use rustpulsar_core::{
    Access, Action, Battery, Button, Capabilities, Connection, Device, DeviceInfo, DpiSettings,
    DpiStage, Error, LedMode, Rgb, Settings,
};
use std::collections::BTreeMap;
use std::sync::mpsc::{Receiver, Sender, TryRecvError};
use std::time::{Duration, Instant};
use worker::{Event, Request, Snapshot};

const BATTERY_INTERVAL: Duration = Duration::from_secs(60);
/// スリープ中の確認間隔。ドングルが答えるだけで、マウスは起こさない。
const ASLEEP_INTERVAL: Duration = Duration::from_secs(5);
const RETRY_INTERVAL: Duration = Duration::from_secs(3);

fn main() -> eframe::Result {
    let icon = eframe::icon_data::from_png_bytes(include_bytes!("../../../assets/rustpulsar.png"))
        .expect("同梱のアイコン");
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([820.0, 790.0])
            .with_min_inner_size([680.0, 420.0])
            // Wayland では、この名前で .desktop ファイルのアイコンと結び付く
            .with_app_id("rustpulsar")
            .with_icon(icon),
        ..Default::default()
    };
    let result = eframe::run_native(
        "RustPulsar",
        options,
        Box::new(|cc| {
            install_japanese_font(&cc.egui_ctx);
            cc.egui_ctx.all_styles_mut(|style| {
                style.spacing.item_spacing = egui::vec2(8.0, 8.0);
                style.spacing.button_padding = egui::vec2(10.0, 5.0);
                // ボタンと同じ高さにして、行の先頭のラベルを縦中央にそろえる
                style.spacing.interact_size.y = 29.0;
                for font in style.text_styles.values_mut() {
                    font.size *= 1.1;
                }
            });
            Ok(Box::new(App::new(cc.egui_ctx.clone())))
        }),
    );
    // 書き込みの途中で画面を閉じても、最後まで書き終える
    let _finished = worker::finish_writes();
    result
}

/// egui の内蔵フォントには日本語が無いので OS のものを使う。
fn install_japanese_font(ctx: &egui::Context) {
    // (ファイル, コレクション内の番号)。UI 用の詰まった字形を優先する
    const CANDIDATES: [(&str, u32); 5] = [
        (r"C:\Windows\Fonts\YuGothM.ttc", 1),
        (r"C:\Windows\Fonts\meiryo.ttc", 2),
        (r"C:\Windows\Fonts\msgothic.ttc", 1),
        ("/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc", 0),
        ("/usr/share/fonts/noto-cjk/NotoSansCJK-Regular.ttc", 0),
    ];
    let candidate = CANDIDATES
        .iter()
        .find_map(|(path, index)| Some((std::fs::read(path).ok()?, *index)));
    let Some((bytes, index)) = candidate.or_else(other_japanese_font) else {
        return;
    };
    let mut fonts = egui::FontDefinitions::default();
    let mut data = egui::FontData::from_owned(bytes);
    data.index = index;
    fonts.font_data.insert("japanese".into(), data.into());
    if let Some(family) = fonts.families.get_mut(&egui::FontFamily::Proportional) {
        family.insert(0, "japanese".into());
    }
    if let Some(family) = fonts.families.get_mut(&egui::FontFamily::Monospace) {
        family.push("japanese".into());
    }
    ctx.set_fonts(fonts);
}

/// 決まった場所に無いときは、fontconfig に尋ねるか、AppImage に同梱したものを使う。
#[cfg(not(windows))]
fn other_japanese_font() -> Option<(Vec<u8>, u32)> {
    let installed = || {
        let output = std::process::Command::new("fc-match")
            .args(["-f", "%{lang}\n%{index}\n%{file}", "sans-serif:lang=ja"])
            .output()
            .ok()?;
        let text = String::from_utf8(output.stdout).ok()?;
        let mut lines = text.lines();
        // 日本語のフォントが無いと、関係のないフォントが返ってくる
        lines.next()?.split('|').find(|lang| *lang == "ja")?;
        // 上位 16 ビットはバリアブルフォントの番号
        let index = lines.next()?.parse::<u32>().ok()? & 0xffff;
        Some((std::fs::read(lines.next()?).ok()?, index))
    };
    let bundled = || {
        let root = std::path::PathBuf::from(std::env::var_os("APPDIR")?);
        let path = root.join("usr/share/fonts/NotoSansCJK-Regular.ttc");
        Some((std::fs::read(path).ok()?, 0))
    };
    installed().or_else(bundled)
}

#[cfg(windows)]
fn other_japanese_font() -> Option<(Vec<u8>, u32)> {
    None
}

#[derive(Clone, Copy, PartialEq)]
enum Page {
    Mouse,
    Keyboard,
}

struct App {
    page: Page,
    /// 起動直後、マウスが無ければキーボードの画面に切り替える。
    auto_page: bool,
    /// 画面を切り替えた直後。内容を読み直す。
    page_changed: bool,
    keyboard: KeyboardPane,
    requests: Sender<Request>,
    events: Receiver<Event>,
    devices: Vec<Device>,
    /// 選択中のデバイス。`None` なら自動。
    device: Option<Device>,
    /// スリープ中は最後に読んだ内容を表示し続ける。
    asleep: bool,
    snapshot: Option<Box<Snapshot>>,
    /// 編集中の設定。`snapshot.settings` との差分が未適用の変更。
    draft: Settings,
    /// キー割り当ての入力欄。解釈できない途中の文字列も保持する。
    key_inputs: BTreeMap<Button, String>,
    busy: bool,
    notice: Option<Notice>,
    last_poll: Instant,
    was_focused: bool,
}

enum Notice {
    Done(String),
    Error(String),
}

impl App {
    fn new(ctx: egui::Context) -> Self {
        let (requests, events) = worker::spawn(ctx);
        let mut app = Self {
            page: Page::Mouse,
            auto_page: true,
            page_changed: false,
            keyboard: KeyboardPane::new(requests.clone()),
            requests,
            events,
            devices: Vec::new(),
            device: None,
            asleep: false,
            snapshot: None,
            draft: Settings::default(),
            key_inputs: BTreeMap::new(),
            busy: false,
            notice: None,
            last_poll: Instant::now(),
            was_focused: true,
        };
        app.load(None);
        app
    }

    fn send(&mut self, request: Request) {
        self.busy = true;
        self.last_poll = Instant::now();
        if self.requests.send(request).is_err() {
            self.notice = Some(Notice::Error(
                "通信スレッドが停止しました。再起動してください".into(),
            ));
        }
    }

    fn load(&mut self, profile: Option<u8>) {
        self.send(Request::Load {
            device: self.device.clone(),
            profile,
        });
    }

    fn receive(&mut self) {
        loop {
            let event = match self.events.try_recv() {
                Ok(event) => event,
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    let text = "内部エラーで通信が停止しました。RustPulsar を再起動してください";
                    self.notice = Some(Notice::Error(text.into()));
                    self.keyboard.notice = Some(Notice::Error(text.into()));
                    break;
                }
            };
            match event {
                Event::Keyboard(event) => self.keyboard.receive(event),
                Event::Devices(devices) => {
                    self.devices = devices;
                }
                Event::Opened(device) => self.device = Some(device),
                Event::Asleep => {
                    self.busy = false;
                    self.asleep = true;
                }
                Event::Loaded(snapshot) => {
                    self.busy = false;
                    self.asleep = false;
                    self.auto_page = false;
                    self.draft = snapshot.settings.clone();
                    self.key_inputs.clear();
                    self.snapshot = Some(snapshot);
                    if matches!(self.notice, Some(Notice::Error(_))) {
                        self.notice = None;
                    }
                }
                Event::Battery(battery) => {
                    self.busy = false;
                    self.asleep = false;
                    if let Some(s) = &mut self.snapshot {
                        s.battery = battery;
                    }
                }
                Event::Applied => self.notice = Some(Notice::Done("マウスに保存しました".into())),
                Event::Unavailable(error) => {
                    self.busy = false;
                    // ワイヤレスの一時的な無応答では、編集中の内容を消さない
                    if matches!(error, Error::NotFound | Error::Hid(_)) {
                        self.snapshot = None;
                        self.device = None;
                        self.asleep = false;
                    }
                    self.notice = Some(Notice::Error(error.to_string()));
                }
                Event::Failed(error) => {
                    self.busy = false;
                    self.notice = Some(Notice::Error(error.to_string()));
                }
            }
        }
    }

    /// マウスが無いと分かってから、キーボードがあればその画面に移る。
    fn choose_page(&mut self) {
        let no_mouse = !self.busy && self.snapshot.is_none() && !self.asleep;
        if self.auto_page && no_mouse && self.keyboard.is_connected() {
            self.page = Page::Keyboard;
            self.auto_page = false;
        }
    }

    fn changes(&self) -> Settings {
        match &self.snapshot {
            Some(s) => self.draft.changes_from(&s.settings),
            None => Settings::default(),
        }
    }

    fn dirty(&self) -> bool {
        self.changes() != Settings::default() || self.has_bad_key_input()
    }

    fn has_bad_key_input(&self) -> bool {
        self.key_inputs.values().any(|s| parse_key(s).is_none())
    }

    /// 電池の定期確認と、未接続時の再検出。
    fn poll(&mut self, ctx: &egui::Context) {
        let focused = ctx.input(|i| i.focused);
        let regained = focused && !self.was_focused || std::mem::take(&mut self.page_changed);
        self.was_focused = focused;
        if self.page == Page::Keyboard {
            self.keyboard.poll(ctx, regained);
            return;
        }
        let interval = if self.asleep {
            ASLEEP_INTERVAL
        } else if self.snapshot.is_some() {
            BATTERY_INTERVAL
        } else {
            RETRY_INTERVAL
        };
        if !self.busy {
            if let Some(s) = &self.snapshot {
                let profile = s.profile;
                if regained && !self.dirty() {
                    // 裏にいる間に DPI ボタンや CLI で変わったかもしれない
                    self.load(Some(profile));
                } else if self.last_poll.elapsed() >= interval
                    && self.asleep
                    && self.devices.len() > 1
                    && !self.dirty()
                {
                    // 充電ケーブルをつなぐとドングル側は応答しなくなる。選び直す
                    self.device = None;
                    self.load(None);
                } else if self.last_poll.elapsed() >= interval {
                    self.send(Request::Battery {
                        device: self.device.clone(),
                    });
                }
            } else if self.last_poll.elapsed() >= interval {
                self.load(None);
            }
        }
        ctx.request_repaint_after(interval.saturating_sub(self.last_poll.elapsed()));
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _: &mut eframe::Frame) {
        self.receive();
        self.choose_page();
        self.poll(&ui.ctx().clone());

        egui::Panel::top("header").show(ui, |ui| {
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                let before = self.page;
                ui.selectable_value(&mut self.page, Page::Mouse, "マウス");
                ui.selectable_value(&mut self.page, Page::Keyboard, "キーボード");
                if self.page != before {
                    self.page_changed = true;
                    self.auto_page = false;
                }
                if self.page == Page::Keyboard {
                    ui.separator();
                    self.keyboard.header(ui);
                }
            });
            if self.page == Page::Mouse {
                ui.horizontal(|ui| self.header(ui));
                self.profile_bar(ui);
            }
            ui.add_space(6.0);
        });
        egui::Panel::bottom("footer").show(ui, |ui| {
            ui.add_space(6.0);
            match self.page {
                Page::Mouse => self.footer(ui),
                Page::Keyboard => self.keyboard.footer(ui),
            }
            ui.add_space(6.0);
        });
        egui::CentralPanel::default().show(ui, |ui| {
            if self.page == Page::Keyboard {
                self.keyboard.body(ui);
                return;
            }
            let Some(snapshot) = &self.snapshot else {
                ui.centered_and_justified(|ui| {
                    ui.label(if self.asleep {
                        "マウスがスリープ中です。動かしてください"
                    } else if self.notice.is_some() {
                        "マウスを待っています…"
                    } else {
                        "マウスを探しています…"
                    });
                });
                return;
            };
            let caps = &snapshot.caps;
            let notice = snapshot.info.access.notice();
            let draft = &mut self.draft;
            let key_inputs = &mut self.key_inputs;
            egui::ScrollArea::vertical().show(ui, |ui| {
                if let Some(notice) = notice {
                    ui.colored_label(ui.visuals().warn_fg_color, notice);
                }
                ui.add_enabled_ui(notice.is_none(), |ui| {
                    ui.columns(2, |columns| {
                        dpi_section(&mut columns[0], draft, caps);
                        polling_section(&mut columns[0], draft, caps);
                        power_section(&mut columns[0], draft, caps);
                        sensor_section(&mut columns[1], draft, caps);
                        button_section(&mut columns[1], draft, key_inputs);
                    });
                });
            });
        });
    }
}

impl App {
    fn header(&mut self, ui: &mut egui::Ui) {
        let mut selected = self
            .devices
            .iter()
            .position(|d| self.device.as_ref().is_some_and(|s| s.same_as(d)))
            .unwrap_or(usize::MAX);
        let before = selected;
        match &self.snapshot {
            Some(s) => {
                ui.label(RichText::new(&s.info.name).heading().strong());
                ui.weak(match s.info.connection {
                    Connection::Wired => "有線",
                    Connection::Wireless => "ワイヤレス",
                });
                beta_mark(ui, &s.info);
            }
            None => {
                ui.label(RichText::new("未接続").heading().strong());
            }
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if let Some(s) = &self.snapshot {
                battery_view(ui, &s.battery);
                if self.asleep {
                    ui.weak("スリープ中")
                        .on_hover_text("最後に読み取った内容を表示しています");
                }
            }
            if self.devices.len() > 1 {
                egui::ComboBox::from_id_salt("device").show_index(
                    ui,
                    &mut selected,
                    self.devices.len(),
                    |i| self.devices.get(i).map_or("自動", |d| &d.name).to_owned(),
                );
            }
        });
        if selected != before {
            self.device = self.devices.get(selected).cloned();
            self.asleep = false;
            self.snapshot = None;
            self.load(None);
        }
    }

    fn profile_bar(&mut self, ui: &mut egui::Ui) {
        let mut open_profile = None;
        let mut activate = None;
        let dirty = self.dirty();

        if let Some(s) = &self.snapshot {
            ui.horizontal(|ui| {
                ui.label("プロファイル");
                // 未適用の変更があるまま切り替えると失われるので止める
                ui.add_enabled_ui(!dirty && !self.busy, |ui| {
                    for p in 0..s.caps.profiles {
                        let mark = if p == s.active_profile { " ●" } else { "" };
                        let label = format!("{}{mark}", p + 1);
                        if ui.selectable_label(p == s.profile, label).clicked() {
                            open_profile = Some(p);
                        }
                    }
                    if s.profile != s.active_profile
                        && s.info.access == Access::Full
                        && ui.button("このプロファイルを使う").clicked()
                    {
                        activate = Some(s.profile);
                    }
                });
                if dirty {
                    ui.weak("切り替えるには、先に変更を適用するか取り消してください");
                } else {
                    ui.weak("● は使用中");
                }
                if let Some(firmware) = &s.info.firmware {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.weak(format!("ファームウェア {firmware}"));
                    });
                }
            });
        }

        if let Some(profile) = activate {
            self.notice = None;
            self.send(Request::Activate {
                device: self.device.clone(),
                profile,
            });
        } else if let Some(profile) = open_profile {
            self.notice = None;
            self.load(Some(profile));
        }
    }

    fn footer(&mut self, ui: &mut egui::Ui) {
        let dirty = self.dirty();
        let ready = self.snapshot.is_some() && !self.busy;
        let status = if self.busy {
            Some("マウスと通信中…".into())
        } else if dirty {
            Some("未適用の変更があります".into())
        } else {
            None
        };
        let can_revert = ready && dirty;
        let can_apply = can_revert && !self.has_bad_key_input();
        match footer_bar(ui, self.notice.as_ref(), status, can_apply, can_revert) {
            Some(FooterAction::Apply) => {
                self.notice = None;
                let request = Request::Apply {
                    device: self.device.clone(),
                    profile: self.snapshot.as_ref().map_or(0, |s| s.profile),
                    changes: self.changes(),
                };
                self.send(request);
            }
            Some(FooterAction::Revert) => {
                if let Some(s) = &self.snapshot {
                    self.draft = s.settings.clone();
                }
                self.key_inputs.clear();
                self.notice = None;
            }
            None => {}
        }
    }
}

enum FooterAction {
    Apply,
    Revert,
}

/// 画面下部の、状態の表示と適用ボタン。エラー、`status`、完了の順に優先する。
fn footer_bar(
    ui: &mut egui::Ui,
    notice: Option<&Notice>,
    status: Option<String>,
    can_apply: bool,
    can_revert: bool,
) -> Option<FooterAction> {
    let mut action = None;
    ui.horizontal(|ui| {
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let apply = egui::Button::new(RichText::new("適用").strong());
            if ui.add_enabled(can_apply, apply).clicked() {
                action = Some(FooterAction::Apply);
            }
            let revert = egui::Button::new("取り消す");
            if ui.add_enabled(can_revert, revert).clicked() {
                action = Some(FooterAction::Revert);
            }
            ui.with_layout(
                egui::Layout::left_to_right(egui::Align::Center),
                |ui| match (notice, status) {
                    (Some(Notice::Error(text)), _) => {
                        let color = ui.visuals().error_fg_color;
                        ui.add(egui::Label::new(RichText::new(text).color(color)).wrap());
                    }
                    (_, Some(status)) => {
                        ui.label(status);
                    }
                    (Some(Notice::Done(text)), None) => {
                        ui.add(egui::Label::new(text).wrap());
                    }
                    (None, None) => {}
                },
            );
        });
    });
    action
}

/// 実機で確かめていない機種の印。
fn beta_mark(ui: &mut egui::Ui, info: &DeviceInfo) {
    if let Some(notice) = info.beta_notice() {
        ui.colored_label(ui.visuals().warn_fg_color, "ベータ")
            .on_hover_text(notice);
    }
}

fn battery_view(ui: &mut egui::Ui, battery: &Battery) {
    let mut text = format!("{}%", battery.percent);
    if battery.charging {
        text.push_str(" 充電中");
    }
    let mut bar = egui::ProgressBar::new(f32::from(battery.percent) / 100.0)
        .desired_width(130.0)
        .text(text);
    if battery.percent <= 20 && !battery.charging {
        bar = bar.fill(ui.visuals().error_fg_color);
    }
    let response = ui.add(bar);
    if let Some(mv) = battery.millivolts {
        response.on_hover_text(format!("{:.2} V", f32::from(mv) / 1000.0));
    }
    ui.label("電池");
}

fn section(ui: &mut egui::Ui, title: &str, contents: impl FnOnce(&mut egui::Ui)) {
    ui.group(|ui| {
        ui.set_width(ui.available_width());
        ui.label(RichText::new(title).strong());
        contents(ui);
    });
}

fn dpi_section(ui: &mut egui::Ui, draft: &mut Settings, caps: &Capabilities) {
    let Some(DpiSettings { stages, active }) = &mut draft.dpi else {
        return;
    };
    section(ui, "DPI", |ui| {
        let mut remove = None;
        let count = stages.len();
        for (i, stage) in stages.iter_mut().enumerate() {
            ui.horizontal(|ui| {
                ui.radio_value(active, i, format!("{}", i + 1))
                    .on_hover_text("この段を使う");
                ui.add(
                    egui::DragValue::new(&mut stage.dpi)
                        .range(caps.dpi_min..=caps.dpi_max)
                        .speed(caps.dpi_step),
                );
                if let Some(Rgb(r, g, b)) = &mut stage.color {
                    let mut rgb = [*r, *g, *b];
                    if ui.color_edit_button_srgb(&mut rgb).changed() {
                        [*r, *g, *b] = rgb;
                    }
                }
                if count > 1 && ui.is_enabled() && ui.small_button("削除").clicked() {
                    remove = Some(i);
                }
            });
            // ドラッグ中の端数を刻みにそろえる
            if ui.is_enabled() {
                stage.dpi = (stage.dpi / caps.dpi_step).max(1) * caps.dpi_step;
            }
        }
        if let Some(i) = remove {
            stages.remove(i);
            if *active > i || *active == stages.len() {
                *active -= 1;
            }
        }
        if ui.is_enabled()
            && stages.len() < caps.max_dpi_stages
            && ui.horizontal(|ui| ui.button("段を追加").clicked()).inner
        {
            let last = stages[stages.len() - 1];
            stages.push(DpiStage {
                dpi: (last.dpi * 2).min(caps.dpi_max),
                // 同じ色だと見分けがつかないので白にしておく
                color: last.color.map(|_| Rgb(255, 255, 255)),
            });
        }
    });
}

fn polling_section(ui: &mut egui::Ui, draft: &mut Settings, caps: &Capabilities) {
    let Some(hz) = &mut draft.polling_hz else {
        return;
    };
    section(ui, "ポーリングレート (Hz)", |ui| {
        ui.horizontal_wrapped(|ui| {
            for &rate in &caps.polling_rates {
                ui.selectable_value(hz, rate, format!("{rate}"));
            }
        });
        if *hz > caps.link_max_polling {
            ui.weak(format!(
                "今の接続では {} Hz が上限です。対応ドングルにつなぐと {hz} Hz で動きます。",
                caps.link_max_polling
            ));
        }
    });
}

fn sensor_section(ui: &mut egui::Ui, draft: &mut Settings, caps: &Capabilities) {
    if draft.lift_off.is_none()
        && draft.debounce_ms.is_none()
        && [
            draft.motion_sync,
            draft.angle_snap,
            draft.ripple_control,
            draft.turbo,
        ]
        .iter()
        .all(Option::is_none)
    {
        return;
    }
    section(ui, "センサーとクリック", |ui| {
        if let Some(lod) = &mut draft.lift_off {
            ui.horizontal_wrapped(|ui| {
                ui.label("リフトオフ");
                for &value in &caps.lift_off {
                    ui.selectable_value(lod, value, format!("{value} mm"));
                }
            });
        }
        if let (Some(ms), Some(max)) = (&mut draft.debounce_ms, caps.debounce_max_ms) {
            ui.horizontal(|ui| {
                ui.label("デバウンス");
                ui.add(egui::Slider::new(ms, 0..=max).suffix(" ms"));
            });
        }
        for (value, label) in [
            (&mut draft.motion_sync, "モーションシンク"),
            (&mut draft.angle_snap, "直線補正"),
            (&mut draft.ripple_control, "リップルコントロール"),
            (&mut draft.turbo, "ターボモード"),
        ] {
            if let Some(on) = value {
                ui.checkbox(on, label);
            }
        }
    });
}

fn power_section(ui: &mut egui::Ui, draft: &mut Settings, caps: &Capabilities) {
    if draft.sleep_secs.is_none() && draft.led.is_none() {
        return;
    }
    section(ui, "電源と LED", |ui| {
        if let (Some(secs), Some(max)) = (&mut draft.sleep_secs, caps.sleep_max_secs) {
            ui.horizontal(|ui| {
                ui.label("スリープまで");
                ui.add(
                    egui::Slider::new(secs, 10..=max)
                        .step_by(10.0)
                        .logarithmic(true)
                        .suffix(" 秒"),
                );
            });
        }
        if let Some(led) = &mut draft.led {
            ui.horizontal(|ui| {
                ui.label("LED");
                ui.selectable_value(&mut led.mode, LedMode::Off, "消灯");
                ui.selectable_value(&mut led.mode, LedMode::Steady, "点灯");
                ui.selectable_value(&mut led.mode, LedMode::Breathing, "明滅");
            });
            if led.mode == LedMode::Steady {
                ui.add(egui::Slider::new(&mut led.brightness, 16..=255).text("明るさ"));
            }
            if led.mode == LedMode::Breathing {
                ui.add(egui::Slider::new(&mut led.speed, 1..=5).text("速さ"));
            }
        }
    });
}

fn parse_key(text: &str) -> Option<Action> {
    text.parse()
        .ok()
        .filter(|a| matches!(a, Action::Key { .. }))
}

fn button_section(
    ui: &mut egui::Ui,
    draft: &mut Settings,
    key_inputs: &mut BTreeMap<Button, String>,
) {
    if draft.buttons.is_empty() {
        return;
    }
    section(ui, "ボタン割り当て", |ui| {
        egui::Grid::new("buttons").num_columns(2).show(ui, |ui| {
            for (&button, action) in &mut draft.buttons {
                ui.label(button.label());
                ui.vertical(|ui| button_editor(ui, button, action, key_inputs));
                ui.end_row();
            }
        });
    });
}

fn button_editor(
    ui: &mut egui::Ui,
    button: Button,
    action: &mut Action,
    key_inputs: &mut BTreeMap<Button, String>,
) {
    let is_key = key_inputs.contains_key(&button) || matches!(action, Action::Key { .. });
    let selected = if is_key {
        "キー入力".to_owned()
    } else {
        NAMED_ACTIONS
            .iter()
            .find(|(.., a)| a == action)
            .map_or_else(
                || format!("その他 ({action})"),
                |(_, label, _)| (*label).into(),
            )
    };
    egui::ComboBox::from_id_salt(button.id())
        .width(170.0)
        .selected_text(selected)
        .show_ui(ui, |ui| {
            for (_, label, named) in NAMED_ACTIONS {
                if ui
                    .selectable_label(!is_key && action == named, *label)
                    .clicked()
                {
                    *action = *named;
                    key_inputs.remove(&button);
                }
            }
            if ui.selectable_label(is_key, "キー入力").clicked() && !is_key {
                key_inputs.insert(button, String::new());
            }
        });
    // コンボで別の動作を選んだ直後に入力欄が残らないよう、ここで判定し直す
    let text = match (key_inputs.get(&button), &*action) {
        (Some(text), _) => text.clone(),
        (None, Action::Key { .. }) => action.to_string(),
        _ => return,
    };
    let mut edited = text.clone();
    let mut field = egui::TextEdit::singleline(&mut edited)
        .desired_width(170.0)
        .hint_text("例: ctrl+shift+f13");
    if parse_key(&text).is_none() && !text.is_empty() {
        field = field.text_color(ui.visuals().error_fg_color);
    }
    ui.add(field).on_hover_text(
        "ctrl / shift / alt / win と、a〜z、0〜9、f1〜f24、enter、space、arrowup などを + でつなぎます",
    );
    if edited != text {
        if let Some(parsed) = parse_key(&edited) {
            *action = parsed;
        }
        key_inputs.insert(button, edited);
    }
}
