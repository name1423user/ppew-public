---
name: cloud-container
description: クラウドの Linux コンテナで作業するときの環境の知見（ディスク不足・Xvfb での画面確認・系パッケージ・fuzz の回し方）。Mac での作業では使わない。
---

# 環境の知見（クラウドのコンテナ）
- ディスクが少ない（250GB 中、残り10GB 前後）。`target/` が30GB を超えやすい。`CARGO_PROFILE_DEV_DEBUG=0` を使い、足りなければ `target/debug/incremental` と `target/release` を消す（作り直せる）。担当に自分用の target を作らせない。cargo mutants は `--jobs 1`・範囲を絞る・残り2GB で止める。
- 画面の確認は Xvfb（`Xvfb :99 -screen 0 1600x1000x24 &`、`DISPLAY=:99`）と `import -window root` で撮る。クリックを送る道具（xdotool）は無いので、クリック後の状態は撮れない → 状態の決まりをウィンドウなしでテストできる形に分けて書く。
- 要る系パッケージ: `libxkbcommon-dev libxkbcommon-x11-dev mesa-vulkan-drivers xvfb`、Windows 向けの確かめに `binutils-mingw-w64-x86-64 gcc-mingw-w64-x86-64-posix`（`x86_64-pc-windows-gnu` で cargo check / build が通る）。
- fuzz は stable に入らないので、回すときはこのコンテナに `rustup toolchain install nightly --profile minimal` と `cargo install cargo-fuzz` を入れて `cargo +nightly fuzz run <入口>`（入口: open_package・load_pptx・open_ppt。open_ppt は ASan なし・`-fork=3` で。詳しくは `crates/ppew-core/fuzz/Cargo.toml` の先頭）。2026-11-21 に3つとも問題なし。
