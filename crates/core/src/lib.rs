//! マウス設定ライブラリ。
//!
//! - [`driver`][]: メーカー非依存の抽象 (`Driver` が検出、`Mouse` が操作)
//! - [`model`][]: 設定値・電池残量などの共通データ型
//! - [`hid`][]: HID の列挙と送受信
//! - [`pulsar`][]: Pulsar (Nordic 系 17 バイトプロトコル) の実装
//! - [`logitech`][]: Logitech (HID++ 2.0) の実装
//! - [`keyboard`][]: キーボードの抽象
//! - [`rongyuan`][]: 磁気スイッチキーボード (RongYuan 製ファームウェア) の実装
//!
//! 他社製マウスは `Driver` / `Mouse` を実装し、[`driver::drivers`] に 1 行
//! 足せば CLI / GUI の両方から使える。手順は docs/adding-a-driver.md を参照。

mod beta;
pub mod driver;
mod error;
pub mod hid;
pub mod keyboard;
pub mod keys;
mod lock;
pub mod logitech;
pub mod model;
pub mod pulsar;
pub mod rongyuan;

pub use driver::{Device, Driver, Mouse, Session, discover, open_responsive};
pub use error::{Error, Result};
pub use model::*;
