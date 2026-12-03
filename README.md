# PPEW

自分専用の軽いオフィスアプリ群（Rust＋GPUI）。**PPEW Slides**（.pptx エディタ）は 1.5.0 まで済み、いまは **PPEW Sheets**（.xlsx エディタ。使い方と既定アプリの登録は `crates/ppew-sheets/README.md`）を作っている。

自分用に作っているもの。Issue や PR への対応は約束しない。

## 名前の由来

**PPEW（ぺう）** は **P**ages・**P**resentations・**E**quations・**W**ords の頭文字。PDF（ページ）・スライド・表計算（式）・文書の4つを1つの workspace で作っているので、その4つを表す一般的な英単語から取った。読みは「ぺう」。

.pdf・.pptx・.xlsx・.docx を開いて編集するが、Microsoft・Adobe とは関係のない個人の制作物。最初は「Forma」という名前だったが、同じ名前のアプリが多いので 2026-12-03 に変えた。

- 仕様と計画: `docs/slides/`（Sheets・Writer・PDF は `docs/sheets/` `docs/writer/` `docs/pdf/`）
- 開発の決まり: `CLAUDE.md`

## ビルド

```sh
cargo run -p ppew-slides     # Rust 1.98.1 は rust-toolchain.toml で自動選択
bash scripts/check.sh         # fmt・clippy・test・規約チェック
```

Linux では `libxkbcommon-dev` と `libxkbcommon-x11-dev` が要る。GPU の無い環境では `mesa-vulkan-drivers`（ソフトウェア描画）を入れると動く。

## 既定アプリに登録する（AC-022）

署名・配置・既定アプリの登録は人間（るりあ）が行う。Claude は実行しない（`CLAUDE.md` 6章）。

### Mac

1. `.app` を作る: `bash scripts/bundle-macos.sh` → `target/release/bundle/PPEW Slides.app`
   （Info.plist は `crates/ppew-slides/bundle/macos/Info.plist`。.pptx / .ppt を登録している。`assets/icon/AppIcon.icns` があればアイコンに使う）
2. アドホック署名: `codesign --force --deep -s - "target/release/bundle/PPEW Slides.app"`
3. 配置: `PPEW Slides.app` を `/Applications` にコピーし、一度ダブルクリックで起動する（初回に止められたら、右クリック →「開く」）。
4. 既定にする: Finder で .pptx を選び ⌘I →「このアプリケーションで開く」で PPEW Slides →「すべてを変更…」。.ppt も同じ。
5. 確かめる: .pptx と .ppt をダブルクリックして PPEW Slides で開くこと。起動中にもう1つダブルクリックしても新しいウィンドウで開くこと。

### Windows

1. ビルド: `cargo build --release -p ppew-slides` → `target\release\ppew-slides.exe`
2. 配置: `C:\Program Files\PPEW Slides\ppew-slides.exe` に置く（別の場所に置くときは、次の .reg の中の2か所のパスを書き換える）。
3. 登録: `crates\ppew-slides\bundle\windows\register.reg` をダブルクリックして取り込む（現在のユーザーだけ。管理者権限は要らない）。
4. 既定にする: .pptx を右クリック →「プログラムから開く」→「別のプログラムを選択」→ PPEW Slides →「常にこのアプリを使う」。.ppt も同じ。
5. 確かめる: .pptx と .ppt をダブルクリックして PPEW Slides で開くこと。コマンドラインからは `ppew-slides.exe 資料.pptx` で開ける（`--show` を付けるとすぐ発表を始める）。
