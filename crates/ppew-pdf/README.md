# PPEW PDF

自分専用の軽い PDF アプリ（Rust＋GPUI）。仕様と計画は `docs/pdf/`、開発の決まりは `CLAUDE.md`。

```sh
cargo run -p ppew-pdf -- 資料.pdf
```

## 既定アプリに登録する（AC-023）

署名・配置・既定アプリの登録は人間（るりあ）が行う。Claude は実行しない（`CLAUDE.md` 6章）。

### Mac

1. `.app` を作る（リポジトリのルートで）: `bash scripts/bundle-macos.sh pdf` → `target/release/bundle/PPEW PDF.app`
2. アドホック署名: `codesign --force --deep -s - "target/release/bundle/PPEW PDF.app"`
3. 配置: `PPEW PDF.app` を `/Applications` にコピーし、一度ダブルクリックで起動する（初回に止められたら、右クリック →「開く」）。
4. 既定にする: Finder で .pdf を選び ⌘I →「このアプリケーションで開く」で PPEW PDF →「すべてを変更…」。
5. 確かめる: .pdf をダブルクリックして PPEW PDF で開くこと。

### Windows

1. ビルド: `cargo build --release -p ppew-pdf` → `target\release\ppew-pdf.exe`
2. 配置: `C:\Program Files\PPEW PDF\ppew-pdf.exe` に置く（別の場所に置くときは `register.reg` の2か所のパスを書き換える）。
3. 登録: `crates\ppew-pdf\bundle\windows\register.reg` をダブルクリックして取り込む（現在のユーザーだけ）。
4. 既定にする: .pdf を右クリック →「プログラムから開く」→「別のプログラムを選択」→ PPEW PDF →「常にこのアプリを使う」。
5. 確かめる: .pdf をダブルクリックして PPEW PDF で開くこと。
