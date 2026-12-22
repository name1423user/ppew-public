# PPEW Writer

自分専用の軽い .docx エディタ（Rust＋GPUI）。仕様と計画は `docs/writer/`、開発の決まりは `CLAUDE.md`。

```sh
cargo run -p ppew-writer -- 文書.docx   # 引数なしなら起動画面
```

## 保存（AC-025・AC-028）

- 編集して2秒手を止めると、開いたファイルに自動で保存する（⌘S / Ctrl+S でもすぐ保存。⇧付きは別名で保存）。一時ファイルに書いてから差し替えるので、書いている途中で落ちても元のファイルは壊れない。
- 開いた時点のファイルを控えに残す（最新10個、30日で削除）。控えを作れないときは上書きしない。場所は macOS `~/Library/Application Support/PPEWWriter/backups/`、Windows `%APPDATA%\PPEWWriter\backups\`。
- 別のアプリがファイルを書き換えたら1〜2秒で知らせ、「読み直す / このまま上書き / 別名で保存」を選ぶまで保存しない。
- .doc・.rtf・.txt・.md は上書きしない（「別名で保存」で .docx にする）。
- 保存していない変更があるまま別の文書を開こうとしたら、先に聞く。

## PDF に書き出す

- 画面と同じページ割りで書き出す。文字は PDF の文字として入る（検索・コピーできる）。

## 既定アプリに登録する（AC-025）

署名・配置・既定アプリの登録は人間（るりあ）が行う。Claude は実行しない（`CLAUDE.md` 6章）。受け口（Finder・エクスプローラーから渡されたファイルを開く）は実装済み。登録する拡張子は .docx・.docm・.doc・.rtf・.md。画面で開けるのは .docx・.docm・.doc・.rtf・.txt・.md（.doc・.rtf・.txt・.md は上書きせず、「別名で保存」で .docx にする）。

### Mac

1. `.app` を作る: `bash scripts/bundle-macos.sh writer`（WR-M5-2d で対応予定。それまでは `cargo build --release -p ppew-writer` の実行ファイルを直接起動する）
2. アドホック署名・`/Applications` への配置・Finder の「このアプリケーションで開く」→「すべてを変更…」は Sheets と同じ手順（`crates/ppew-sheets/README.md`）。

### Windows

1. ビルド: `cargo build --release -p ppew-writer` → `target\release\ppew-writer.exe`
2. 配置: `C:\Program Files\PPEW Writer\ppew-writer.exe`。
3. 既定にする: .docx を右クリック →「プログラムから開く」→「別のプログラムを選択」→ PPEW Writer →「常にこのアプリを使う」。.docm・.doc・.rtf・.md も同じ。コマンドラインからは `ppew-writer.exe 文書.docx` で開ける。
