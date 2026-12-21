//! 保存。何も変えない保存は ppew-ooxml の `save_unchanged_to_vec`（全部品を元のまま写す）。
use ppew_core::package::{Limits, Package, open_package_bytes};
use ppew_ooxml::{SaveError, save_unchanged_to_vec};

/// 開いたパッケージを何も変えずに zip のバイト列にする。
pub fn save_unchanged(pkg: &Package) -> Result<Vec<u8>, SaveError> {
    save_unchanged_to_vec(pkg)
}

/// バイト列を開いて何も変えずに保存する（往復の検査用）。
pub fn roundtrip_bytes(bytes: Vec<u8>) -> Result<Vec<u8>, String> {
    let pkg = open_package_bytes(bytes, &Limits::default()).map_err(|e| e.to_string())?;
    save_unchanged(&pkg).map_err(|e| e.to_string())
}
