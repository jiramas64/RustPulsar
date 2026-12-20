//! キーボードの画面。図でキーを選び、スイッチ設定をまとめて変える。

use crate::worker::{KeyboardEvent, KeyboardSnapshot, Request};
use crate::{FooterAction, Notice, RETRY_INTERVAL, beta_mark, footer_bar, section};
use eframe::egui::{self, Align2, FontId, Pos2, Rect, RichText, Sense, StrokeKind, vec2};
use rustpulsar_core::keyboard::{KeyTrigger, KeyboardDevice, Travel, TriggerSettings};
use rustpulsar_core::{Access, Error};
use std::collections::BTreeSet;
use std::sync::mpsc::Sender;
use std::time::Instant;

pub struct KeyboardPane {
    requests: Sender<Request>,
    devices: Vec<KeyboardDevice>,
    /// 選択中のデバイス。`None` なら自動。
    device: Option<KeyboardDevice>,
    snapshot: Option<Box<KeyboardSnapshot>>,
    /// 編集中の設定。`snapshot.keys` と同じ並び。
    draft: Vec<KeyTrigger>,
    /// 選択中のキーの位置。
    selected: BTreeSet<u8>,
    drag_from: Option<Pos2>,
    /// 作動点とリリース点を別々に動かす。
    split_release: bool,
    /// ラピッドトリガーの押しと戻しを別々に動かす。
    split_rapid: bool,
    /// 書き込みを有効にする前の、値を確かめたというチェック。
    confirmed: bool,
    busy: bool,
    writing: bool,
    pub notice: Option<Notice>,
    last_poll: Instant,
}

impl KeyboardPane {
    pub fn new(requests: Sender<Request>) -> Self {
        let mut pane = Self {
            requests,
            devices: Vec::new(),
            device: None,
            snapshot: None,
            draft: Vec::new(),
            selected: BTreeSet::new(),
            drag_from: None,
            split_release: false,
            split_rapid: false,
            confirmed: false,
            busy: false,
            writing: false,
            notice: None,
            last_poll: Instant::now(),
        };
        pane.load();
        pane
    }

    pub fn is_connected(&self) -> bool {
        self.snapshot.is_some()
    }

    fn load(&mut self) {
        self.send(Request::LoadKeys {
            device: self.device.clone(),
        });
    }

    fn send(&mut self, request: Request) {
        self.busy = true;
        self.last_poll = Instant::now();
        // 失敗は受信側で「通信が停止した」として表示される
        let _ = self.requests.send(request);
    }

    pub fn receive(&mut self, event: KeyboardEvent) {
        match event {
            KeyboardEvent::Devices(devices) => {
                self.devices = devices;
                return;
            }
            KeyboardEvent::Opened(device) => {
                self.device = Some(device);
                return;
            }
            KeyboardEvent::Loaded(snapshot) => {
                self.draft.clone_from(&snapshot.keys);
                self.snapshot = Some(snapshot);
                self.update_split();
                if matches!(self.notice, Some(Notice::Error(_))) {
                    self.notice = None;
                }
            }
            KeyboardEvent::Applied => {
                self.notice = Some(Notice::Done("キーボードに保存しました".into()));
                // 続けて読み直した内容が届く
                return;
            }
            KeyboardEvent::Enabled(path) => {
                self.confirmed = false;
                self.notice = Some(Notice::Done(format!(
                    "書き込みを有効にしました。元の設定の保存先: {}",
                    path.display()
                )));
                return;
            }
            KeyboardEvent::Unavailable(error) => {
                if matches!(error, Error::NotFound | Error::Hid(_)) {
                    self.snapshot = None;
                    self.device = None;
                    self.draft.clear();
                }
                self.notice = Some(Notice::Error(match error {
                    Error::NotFound => "対応キーボードが見つかりません".into(),
                    error => error.to_string(),
                }));
            }
            KeyboardEvent::Failed(error) => self.notice = Some(Notice::Error(error.to_string())),
        }
        self.busy = false;
        self.writing = false;
    }

    /// `refresh` は、裏にいる間に CLI などで変わったかもしれないとき。
    pub fn poll(&mut self, ctx: &egui::Context, refresh: bool) {
        if self.busy {
            return;
        }
        if self.snapshot.is_some() {
            if refresh && self.changes().is_empty() {
                self.load();
            }
        } else if refresh || self.last_poll.elapsed() >= RETRY_INTERVAL {
            self.load();
        } else {
            ctx.request_repaint_after(RETRY_INTERVAL.saturating_sub(self.last_poll.elapsed()));
        }
    }

    fn changes(&self) -> Vec<KeyTrigger> {
        let Some(snapshot) = &self.snapshot else {
            return Vec::new();
        };
        self.draft
            .iter()
            .zip(&snapshot.keys)
            .filter(|(new, old)| new != old)
            .map(|(new, _)| new.clone())
            .collect()
    }

    fn selected_settings(&self) -> Vec<TriggerSettings> {
        self.draft
            .iter()
            .filter(|k| self.selected.contains(&k.position))
            .map(|k| k.settings)
            .collect()
    }

    /// 選択や内容が変わったら、すでに分かれているかどうかに合わせる。
    fn update_split(&mut self) {
        let keys = self.selected_settings();
        self.split_release = keys.iter().any(|s| s.release != s.actuation);
        self.split_rapid = keys.iter().any(|s| s.rapid_press != s.rapid_release);
    }

    pub fn header(&mut self, ui: &mut egui::Ui) {
        match &self.snapshot {
            Some(s) => {
                ui.label(RichText::new(&s.info.name).heading().strong());
                ui.weak("有線");
                beta_mark(ui, &s.info);
            }
            None => {
                ui.label(RichText::new("未接続").heading().strong());
            }
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if let Some(firmware) = self
                .snapshot
                .as_ref()
                .and_then(|s| s.info.firmware.as_ref())
            {
                ui.weak(format!("ファームウェア {firmware}"));
            }
            if self.devices.len() < 2 {
                return;
            }
            let path = |d: &KeyboardDevice| d.interface.path.clone();
            let before = self
                .devices
                .iter()
                .position(|d| self.device.as_ref().is_some_and(|s| path(s) == path(d)))
                .unwrap_or(usize::MAX);
            let mut index = before;
            let locked = self.busy || !self.changes().is_empty();
            ui.add_enabled_ui(!locked, |ui| {
                egui::ComboBox::from_id_salt("keyboard").show_index(
                    ui,
                    &mut index,
                    self.devices.len(),
                    |i| self.devices.get(i).map_or("自動", |d| &d.name).to_owned(),
                );
            });
            if index != before {
                self.device = self.devices.get(index).cloned();
                self.snapshot = None;
                self.draft.clear();
                self.notice = None;
                self.load();
            }
        });
    }

    pub fn footer(&mut self, ui: &mut egui::Ui) {
        let changes = self.changes();
        let ready = self.snapshot.is_some() && !self.busy && !changes.is_empty();
        let status = if self.writing {
            Some("書き込み中です。終わるまでケーブルを抜かないでください…".into())
        } else if self.busy {
            Some("キーボードと通信中…".into())
        } else if !changes.is_empty() {
            Some(format!("{} キーに未適用の変更があります", changes.len()))
        } else {
            None
        };
        match footer_bar(ui, self.notice.as_ref(), status, ready, ready) {
            Some(FooterAction::Apply) => {
                self.notice = None;
                self.writing = true;
                self.send(Request::ApplyKeys {
                    device: self.device.clone(),
                    keys: changes,
                });
            }
            Some(FooterAction::Revert) => {
                if let Some(s) = &self.snapshot {
                    self.draft.clone_from(&s.keys);
                }
                self.update_split();
                self.notice = None;
            }
            None => {}
        }
    }

    pub fn body(&mut self, ui: &mut egui::Ui) {
        let Some(snapshot) = &self.snapshot else {
            ui.centered_and_justified(|ui| {
                ui.label(if self.notice.is_some() {
                    "キーボードを待っています…"
                } else {
                    "キーボードを探しています…"
                });
            });
            return;
        };
        let access = snapshot.info.access;
        let notice = access.notice();
        egui::ScrollArea::vertical().show(ui, |ui| {
            if access == Access::Locked {
                self.unlock_section(ui);
            } else if let Some(notice) = notice {
                ui.colored_label(ui.visuals().warn_fg_color, notice);
            }
            self.selection_bar(ui);
            self.key_map(ui);
            ui.weak("キーの数字は、上が作動点、下がラピッドトリガーの押し込み感度 (mm)。「-」はオフです");
            ui.add_enabled_ui(notice.is_none() && !self.busy, |ui| self.editor(ui));
        });
    }

    fn unlock_section(&mut self, ui: &mut egui::Ui) {
        section(ui, "ベータ対応の機種です", |ui| {
            ui.label(
                "この機種は実機で確かめていません。変更する前に、下に表示された値が公式ドライバーの表示と同じか確かめてください。有効にすると、先に元の設定をファイルに保存します。",
            );
            ui.horizontal(|ui| {
                ui.checkbox(&mut self.confirmed, "公式ドライバーと同じ値だった");
                let button = egui::Button::new("書き込みを有効にする");
                if ui
                    .add_enabled(self.confirmed && !self.busy, button)
                    .clicked()
                {
                    self.notice = None;
                    self.send(Request::EnableBeta {
                        device: self.device.clone(),
                    });
                }
            });
        });
    }

    fn selection_bar(&mut self, ui: &mut egui::Ui) {
        let before = self.selected.clone();
        ui.horizontal(|ui| {
            let Some(snapshot) = &self.snapshot else {
                return;
            };
            if ui.button("すべて選択").clicked() {
                self.selected = snapshot.layout.iter().map(|c| c.position).collect();
            }
            if ui.button("WASD").clicked() {
                self.selected = snapshot
                    .layout
                    .iter()
                    .filter(|c| ["W", "A", "S", "D"].contains(&c.label.as_str()))
                    .map(|c| c.position)
                    .collect();
            }
            let any = !self.selected.is_empty();
            if ui
                .add_enabled(any, egui::Button::new("選択を解除"))
                .clicked()
            {
                self.selected.clear();
            }
            if any {
                ui.label(format!("{} キーを選択中", self.selected.len()));
            } else {
                ui.weak("クリックまたはドラッグでキーを選んでください");
            }
        });
        if self.selected != before {
            self.update_split();
        }
    }

    fn key_map(&mut self, ui: &mut egui::Ui) {
        let Some(snapshot) = &self.snapshot else {
            return;
        };
        let extent = |f: fn(&rustpulsar_core::keyboard::KeyCap) -> f32| {
            snapshot.layout.iter().map(f).fold(1.0, f32::max)
        };
        let (columns, rows) = (extent(|c| c.x + c.width), extent(|c| c.y + 1.0));
        let unit = (ui.available_width() / columns).min(64.0);
        let (area, background) = ui.allocate_exact_size(vec2(columns, rows) * unit, Sense::drag());

        if background.drag_started() {
            self.drag_from = ui.input(|i| i.pointer.press_origin());
        }
        // 背景はクリックでもドラッグ扱いになるので、動かしたときだけ枠とみなす
        let dragging = ui.input(|i| i.pointer.is_decidedly_dragging());
        let frame = self
            .drag_from
            .filter(|_| dragging)
            .zip(background.interact_pointer_pos())
            .map(|(a, b)| Rect::from_two_pos(a, b));
        let before = self.selected.clone();
        let visuals = ui.visuals().clone();
        let small = FontId::proportional((unit * 0.22).clamp(8.5, 12.0));
        let large = FontId::proportional((unit * 0.28).clamp(11.0, 15.0));

        for cap in &snapshot.layout {
            let Some(i) = self.draft.iter().position(|k| k.position == cap.position) else {
                continue;
            };
            let key = &self.draft[i];
            let s = &key.settings;
            let rect = Rect::from_min_size(
                area.min + vec2(cap.x, cap.y) * unit,
                vec2(cap.width, 1.0) * unit,
            )
            .shrink(unit * 0.035);
            let framed = frame.is_some_and(|f| f.intersects(rect));
            if framed && background.drag_stopped() {
                self.selected.insert(cap.position);
            }

            let id = ui.scope_id().with(("key", cap.position));
            let response = ui.interact(rect, id, Sense::click());
            if response.clicked() && !self.selected.remove(&cap.position) {
                self.selected.insert(cap.position);
            }
            let selected = framed || self.selected.contains(&cap.position);
            response.widget_info(|| {
                let label = format!("キー {}", cap.label);
                egui::WidgetInfo::selected(egui::Role::Button, true, selected, label)
            });

            let (fill, text) = if selected {
                (visuals.selection.bg_fill, visuals.selection.stroke.color)
            } else if response.hovered() {
                (visuals.widgets.hovered.bg_fill, visuals.strong_text_color())
            } else {
                (visuals.widgets.inactive.bg_fill, visuals.text_color())
            };
            let border = if response.has_focus() {
                visuals.widgets.active.fg_stroke
            } else {
                visuals.widgets.noninteractive.bg_stroke
            };
            let painter = ui.painter();
            painter.rect(rect, unit * 0.1, fill, border, StrokeKind::Inside);
            let line = |y: f32, text: String, font: &FontId, color| {
                let at = egui::pos2(rect.center().x, rect.top() + rect.height() * y);
                painter.text(at, Align2::CENTER_CENTER, text, font.clone(), color);
            };
            line(0.25, cap.label.clone(), &large, text);
            line(0.57, s.actuation.to_string(), &small, text);
            let rapid = if s.rapid_trigger {
                s.rapid_press.to_string()
            } else {
                "-".into()
            };
            line(0.82, rapid, &small, text);
            if *key != snapshot.keys[i] {
                let at = rect.right_top() + vec2(-0.13, 0.13) * unit;
                painter.circle_filled(at, unit * 0.07, visuals.warn_fg_color);
            }
            response.on_hover_text(describe(key));
        }

        if let Some(frame) = frame {
            let stroke = visuals.selection.stroke;
            ui.painter()
                .rect_stroke(frame.intersect(area), 0.0, stroke, StrokeKind::Inside);
        }
        if background.drag_stopped() {
            self.drag_from = None;
        }
        if self.selected != before {
            self.update_split();
        }
    }

    fn editor(&mut self, ui: &mut egui::Ui) {
        let keys = self.selected_settings();
        let (Some(first), Some(snapshot)) = (keys.first().copied(), &self.snapshot) else {
            return;
        };
        let limits = snapshot.limits;
        let same = |get: fn(&TriggerSettings) -> Travel| keys.iter().all(|k| get(k) == get(&first));
        let mut edit: Option<Edit> = None;
        let all_rapid = keys.iter().all(|k| k.rapid_trigger);
        let any_rapid = keys.iter().any(|k| k.rapid_trigger);
        let (mut split_release, mut split_rapid) = (self.split_release, self.split_rapid);

        ui.columns(2, |columns| {
            section(&mut columns[0], "作動点", |ui| {
                let value = (first.actuation, same(|s| s.actuation));
                let label = if split_release {
                    "オンになる深さ"
                } else {
                    "オン・オフが切り替わる深さ"
                };
                if let Some(v) = travel_slider(ui, label, value, limits.actuation, limits.step) {
                    edit = Some(Edit::Actuation(v));
                }
                // ラピッドトリガーが有効なキーでは、リリース点は使われない
                ui.add_enabled_ui(!any_rapid, |ui| {
                    let toggled = ui
                        .checkbox(&mut split_release, "オフになる深さを別に設定")
                        .on_disabled_hover_text("ラピッドトリガーがオンのキーでは使えません")
                        .changed();
                    if toggled && !split_release {
                        edit = Some(Edit::JoinRelease);
                    }
                    if split_release {
                        let value = (first.release, same(|s| s.release));
                        let range = limits.actuation;
                        if let Some(v) =
                            travel_slider(ui, "オフになる深さ", value, range, limits.step)
                        {
                            edit = Some(Edit::Release(v));
                        }
                    }
                });
            });
            section(&mut columns[0], "下のデッドゾーン", |ui| {
                let value = (first.bottom_deadzone, same(|s| s.bottom_deadzone));
                let label = "底付近で動きを無視する範囲";
                if let Some(v) =
                    travel_slider(ui, label, value, limits.bottom_deadzone, limits.step)
                {
                    edit = Some(Edit::BottomDeadzone(v));
                }
            });
            section(&mut columns[1], "ラピッドトリガー", |ui| {
                let mut on = all_rapid;
                let mixed = any_rapid && !all_rapid;
                let checkbox = egui::Checkbox::new(&mut on, "有効にする").indeterminate(mixed);
                if ui.add(checkbox).changed() {
                    edit = Some(Edit::RapidTrigger(on));
                }
                if mixed {
                    ui.weak("オンのキーとオフのキーがあります");
                }
                ui.add_enabled_ui(any_rapid, |ui| {
                    let value = (first.rapid_press, same(|s| s.rapid_press));
                    let label = if split_rapid {
                        "押し込み感度"
                    } else {
                        "感度 (小さいほど敏感)"
                    };
                    if let Some(v) = travel_slider(ui, label, value, limits.rapid, limits.step) {
                        edit = Some(Edit::RapidPress(v));
                    }
                    if split_rapid {
                        let value = (first.rapid_release, same(|s| s.rapid_release));
                        if let Some(v) =
                            travel_slider(ui, "戻り感度", value, limits.rapid, limits.step)
                        {
                            edit = Some(Edit::RapidRelease(v));
                        }
                    }
                    let toggled = ui
                        .checkbox(&mut split_rapid, "押しと戻しを別に設定")
                        .changed();
                    if toggled && !split_rapid {
                        edit = Some(Edit::JoinRapid);
                    }
                });
            });
        });

        if let Some(edit) = edit {
            for key in &mut self.draft {
                if self.selected.contains(&key.position) {
                    edit.apply(&mut key.settings, split_release, split_rapid);
                }
            }
            self.notice = None;
        }
        self.split_release = split_release;
        self.split_rapid = split_rapid;
    }
}

/// 選択中のキーすべてに対する 1 回の操作。
#[derive(Clone, Copy)]
enum Edit {
    Actuation(Travel),
    Release(Travel),
    JoinRelease,
    RapidTrigger(bool),
    RapidPress(Travel),
    RapidRelease(Travel),
    JoinRapid,
    BottomDeadzone(Travel),
}

impl Edit {
    fn apply(self, s: &mut TriggerSettings, split_release: bool, split_rapid: bool) {
        match self {
            Edit::Actuation(v) => {
                s.actuation = v;
                if !split_release {
                    s.release = v;
                }
            }
            Edit::Release(v) => s.release = v,
            Edit::JoinRelease => s.release = s.actuation,
            Edit::RapidTrigger(on) => s.rapid_trigger = on,
            Edit::RapidPress(v) => {
                s.rapid_press = v;
                if !split_rapid {
                    s.rapid_release = v;
                }
            }
            Edit::RapidRelease(v) => s.rapid_release = v,
            Edit::JoinRapid => s.rapid_release = s.rapid_press,
            Edit::BottomDeadzone(v) => s.bottom_deadzone = v,
        }
    }
}

/// `value` は先頭のキーの値と、全キーで同じかどうか。操作されたら新しい値を返す。
fn travel_slider(
    ui: &mut egui::Ui,
    label: &str,
    (value, same): (Travel, bool),
    (min, max): (Travel, Travel),
    step: Travel,
) -> Option<Travel> {
    let to_mm = |t: Travel| f64::from(t.0) / 1000.0;
    let mut result = None;
    let label = ui
        .horizontal(|ui| {
            let label = ui.label(label);
            if !same {
                ui.colored_label(ui.visuals().warn_fg_color, "キーごとに違います");
                if ui
                    .small_button("そろえる")
                    .on_hover_text(format!("選択中の全キーを {value} mm にします"))
                    .clicked()
                {
                    result = Some(value);
                }
            }
            label
        })
        .inner;
    let mut mm = to_mm(value);
    ui.spacing_mut().slider_width = (ui.available_width() - 100.0).max(80.0);
    let slider = egui::Slider::new(&mut mm, to_mm(min)..=to_mm(max))
        .step_by(to_mm(step))
        .clamping(egui::SliderClamping::Edits)
        .fixed_decimals(3)
        .suffix(" mm");
    if ui.add(slider).labelled_by(label.id).changed() {
        let steps = (mm * 1000.0 / f64::from(step.0)).round() as u32;
        result = Some(Travel(steps * step.0));
    }
    result
}

fn describe(key: &KeyTrigger) -> String {
    let s = &key.settings;
    let rapid = if s.rapid_trigger {
        format!(
            "オン (押し {} / 戻し {} mm)",
            s.rapid_press, s.rapid_release
        )
    } else {
        "オフ".into()
    };
    format!(
        "割り当て: {}\n作動点: {} mm\nリリース点: {} mm\nラピッドトリガー: {rapid}\n下のデッドゾーン: {} mm\nモード: {}",
        key.name,
        s.actuation,
        s.release,
        s.bottom_deadzone,
        s.mode.label()
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustpulsar_core::keyboard::{KeyCap, KeyMode, TriggerLimits};
    use rustpulsar_core::{Connection, DeviceInfo};

    /// 横に 4 つ並んだキー。
    fn pane() -> KeyboardPane {
        let (requests, _) = std::sync::mpsc::channel();
        let mut pane = KeyboardPane::new(requests);
        let settings = TriggerSettings {
            mode: KeyMode::Normal,
            actuation: Travel(500),
            release: Travel(500),
            rapid_trigger: true,
            rapid_press: Travel(125),
            rapid_release: Travel(125),
            bottom_deadzone: Travel(100),
        };
        let range = (Travel(5), Travel(2000));
        pane.receive(KeyboardEvent::Loaded(Box::new(KeyboardSnapshot {
            info: DeviceInfo {
                name: "test".into(),
                vid: 0,
                pid: 0,
                connection: Connection::Wired,
                firmware: None,
                model_id: None,
                access: Access::Full,
                beta: false,
            },
            limits: TriggerLimits {
                actuation: range,
                rapid: range,
                bottom_deadzone: range,
                step: Travel(5),
            },
            layout: (0..4)
                .map(|position| KeyCap {
                    position,
                    label: "x".into(),
                    x: f32::from(position),
                    y: 0.0,
                    width: 1.0,
                })
                .collect(),
            keys: (0..4)
                .map(|position| KeyTrigger {
                    position,
                    name: "x".into(),
                    settings,
                })
                .collect(),
        })));
        pane
    }

    #[test]
    fn keys_are_selected_by_click_and_drag() {
        let ctx = egui::Context::default();
        let mut pane = pane();
        let mut origin = Pos2::ZERO;
        let mut frame = |pane: &mut KeyboardPane, events| {
            let input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(800.0, 600.0))),
                events,
                ..Default::default()
            };
            let mut output = ctx.run_ui(input, |ui| {
                origin = ui.cursor().min;
                pane.key_map(ui);
            });
            // 描画しないので、明示的に捨てる
            output.textures_delta.clear();
            origin
        };
        let origin = frame(&mut pane, vec![]);
        // 1u = 64 で描かれる
        let center = |key: f32| origin + vec2(key + 0.5, 0.5) * 64.0;
        let button = |pos, pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        let moved = egui::Event::PointerMoved;
        let selected = |pane: &KeyboardPane| pane.selected.iter().copied().collect::<Vec<_>>();

        // クリックで切り替わる
        for expected in [vec![3], vec![]] {
            frame(&mut pane, vec![moved(center(3.0))]);
            frame(&mut pane, vec![button(center(3.0), true)]);
            frame(&mut pane, vec![button(center(3.0), false)]);
            assert_eq!(selected(&pane), expected);
        }

        // キーの上から始めたドラッグで、囲んだキーが加わる
        frame(&mut pane, vec![moved(center(0.0))]);
        frame(&mut pane, vec![button(center(0.0), true)]);
        frame(&mut pane, vec![moved(center(1.0))]);
        frame(&mut pane, vec![moved(center(2.0))]);
        frame(&mut pane, vec![button(center(2.0), false)]);
        assert_eq!(selected(&pane), [0, 1, 2]);
        assert!(pane.drag_from.is_none());
    }

    #[test]
    fn linked_values_move_together() {
        let start = TriggerSettings {
            mode: KeyMode::Normal,
            actuation: Travel(500),
            release: Travel(400),
            rapid_trigger: false,
            rapid_press: Travel(125),
            rapid_release: Travel(200),
            bottom_deadzone: Travel(100),
        };
        let after = |edit: Edit, split: bool| {
            let mut s = start;
            edit.apply(&mut s, split, split);
            (
                [s.actuation.0, s.release.0],
                [s.rapid_press.0, s.rapid_release.0],
            )
        };
        let rapid = [125, 200];
        assert_eq!(
            after(Edit::Actuation(Travel(800)), false),
            ([800, 800], rapid)
        );
        assert_eq!(
            after(Edit::Actuation(Travel(800)), true),
            ([800, 400], rapid)
        );
        // 別々なら、リリース点は作動点より深くてもよい
        assert_eq!(
            after(Edit::Actuation(Travel(300)), true),
            ([300, 400], rapid)
        );
        assert_eq!(after(Edit::Release(Travel(900)), true), ([500, 900], rapid));
        assert_eq!(after(Edit::RapidPress(Travel(50)), false).1, [50, 50]);
        assert_eq!(after(Edit::RapidPress(Travel(50)), true).1, [50, 200]);
        assert_eq!(after(Edit::JoinRapid, false).1, [125, 125]);
    }
}
