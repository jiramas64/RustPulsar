//! Windows の exe にアイコンとバージョン情報を付ける。CLI と GUI で共用するビルドスクリプト。

fn main() {
    println!("cargo::rerun-if-changed=../../packaging/windows/resource.rs");
    println!("cargo::rerun-if-changed=../../assets/rustpulsar.ico");
    #[cfg(windows)]
    if std::env::var_os("CARGO_CFG_WINDOWS").is_some() {
        let mut resource = winresource::WindowsResource::new();
        resource
            .set_icon("../../assets/rustpulsar.ico")
            .set("ProductName", "RustPulsar")
            .set("FileDescription", "RustPulsar")
            .set("LegalCopyright", "MIT License");
        // 見た目だけの情報なので、リソースコンパイラが無くてもビルドは続ける
        if let Err(e) = resource.compile() {
            println!("cargo::warning=アイコンを付けられませんでした: {e}");
        }
    }
}
