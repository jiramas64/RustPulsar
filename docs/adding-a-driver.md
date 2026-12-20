# 他社製マウスに対応する

CLI と GUI は `Driver` と `Mouse` の 2 つのトレイトだけを使っている。
これを実装して登録すれば、どちらの画面にも変更なしで現れる。

## 手順

1. `crates/core/src/<メーカー>/` を作り、[`Driver` と `Mouse`](../crates/core/src/driver.rs) を実装する
2. `driver.rs` の `drivers()` に 1 行足す

```rust
pub fn drivers() -> &'static [&'static dyn Driver] {
    &[&pulsar::PulsarDriver, &logitech::HidppDriver, &vendor::VendorDriver]
}
```

### `Driver`

- `detect` には全 HID コレクションの一覧が渡る。VID、PID、usage page で選んで `Device` を返す。ここでは通信しない
- `open` で通信を始め、機種を識別して `Mouse` を返す

### `Mouse`

- 対応していない設定は `Settings` の該当項目を `None` にし、`Capabilities` も空にする。画面からその項目が消える
- `write_settings` では、`Some` の項目のうち変わったものだけを書き、読み戻して照合する
- 識別できない機種では `DeviceInfo::access` を `UnknownModel` に、読み取りしか実装しないなら `ReadOnly` にする。どちらも画面での編集が無効になる
- 実機で確かめていない機種では `DeviceInfo::beta` を `true` にする。画面に「ベータ」と表示される

テストでは `hid::Channel` を擬似マウスに差し替えられる。
例は [pulsar/mod.rs](../crates/core/src/pulsar/mod.rs) の `FakeChannel`。

## 例: Logitech

[logitech/mod.rs](../crates/core/src/logitech/mod.rs) は、1 台が 2 つのコレクションに
またがり、レシーバー経由でもつながる方式の例になっている。
プロトコルは [protocol-logitech.md](protocol-logitech.md) を参照。

`Button` と `Action` に足りない種類があれば、`model.rs` の列挙型に追加する。
