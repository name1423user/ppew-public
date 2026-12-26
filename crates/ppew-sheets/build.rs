// Windows の exe にアイコンを埋める（資源ファイルは scripts/make_icons.py が作る。依存は足さない）。
fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
        let res = concat!(env!("CARGO_MANIFEST_DIR"), "/../../assets/icon/sheets.res");
        println!("cargo:rerun-if-changed={res}");
        println!("cargo:rustc-link-arg-bins={res}");
    }
}
