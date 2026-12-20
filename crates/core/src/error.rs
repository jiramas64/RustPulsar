pub type Result<T> = std::result::Result<T, Error>;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("HID エラー: {0}")]
    Hid(#[from] hidapi::HidError),
    #[error("対応マウスが見つかりません。ケーブルまたはドングルの接続を確認してください")]
    NotFound,
    #[error(
        "マウスが応答しません。スリープ中か電源オフの可能性があります。マウスを動かしてから再試行してください"
    )]
    Asleep,
    #[error("コマンド 0x{0:02x} への応答がありませんでした")]
    Timeout(u8),
    #[error("マウスがコマンド 0x{command:02x} を拒否しました (status 0x{status:02x})")]
    Rejected { command: u8, status: u8 },
    #[error("機種を識別できないため書き込みを中止しました。読み取りは可能です")]
    Unverified,
    #[error("この機器は表示のみの対応で、設定は変更できません")]
    ReadOnly,
    #[error("ベータ対応の機種です。変更するには、先に書き込みを有効にしてください")]
    Locked,
    #[error("書き込み後の読み戻しが一致しませんでした (キー: {0})")]
    VerifyKeys(String),
    #[error("まだ対応していない機種です ({0})")]
    UnknownModel(String),
    #[error("この機種では未対応の設定です: {0}")]
    Unsupported(&'static str),
    #[error("設定値が不正です: {0}")]
    Invalid(String),
    #[error("書き込み後の読み戻しが一致しませんでした (アドレス 0x{0:04x})")]
    Verify(u16),
    #[error(
        "操作の途中でマウスが応答しなくなり、プロファイル {0} に戻せませんでした。マウスを動かしてからプロファイルを選び直してください"
    )]
    ProfileNotRestored(u8),
    #[error(
        "書き込みが途中で途切れました。プロファイル {0} が工場出荷時の設定に戻っている可能性があります。マウスを動かしてから、もう一度設定してください"
    )]
    WriteInterrupted(u16),
    #[error(
        "設定は保存しましたが、いまの動作への反映を確認できませんでした。マウスの電源を入れ直してください"
    )]
    NotApplied,
    #[error("G HUB などのソフトがマウスを制御しているため、設定を変更できません")]
    SoftwareControlled,
    #[error("別の RustPulsar がマウスを使用中です")]
    Busy,
    #[error("I/O エラー: {0}")]
    Io(#[from] std::io::Error),
}
