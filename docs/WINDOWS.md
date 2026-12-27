# PPEW を Windows 11 で使う

ビルド済みの zip をもらった人は、中の `はじめに.txt` のとおりにするだけでよい（下の手順は要らない）。

速さは **未計測**（2026-12-23、るりあの決定で計測を省いた）。最初に試すのは「起動」と「日本語入力」の2つ。

用意するもの: Windows 11 のパソコン、インターネット、空き容量 30GB くらい。

## 1. 道具を入れる（最初の1回だけ）

1. スタートボタンを右クリックして「ターミナル」を開く。
2. 次の3行を1行ずつ貼って Enter。途中で「許可しますか」と出たら「はい」。「同意しますか」と聞かれたら `y` と Enter。

```
winget install --id Git.Git -e
winget install --id Microsoft.VisualStudio.2022.BuildTools -e --override "--passive --add Microsoft.VisualStudio.Workload.VCTools --includeRecommended"
winget install --id Rustlang.Rustup -e
```

3. 終わったら **ターミナルを閉じて、開き直す**。

## 2. 取ってきて入れる

```
git clone https://github.com/name1423user/ppew-public.git $HOME\ppew
```

エクスプローラーで `ppew` フォルダ（自分の名前のフォルダの中）→ `scripts` → `windows` を開き、`install` （`install.cmd`）をダブルクリック。青い「Windows によって PC が保護されました」が出たら「詳細情報」→「実行」。

初回のビルドは数十分かかる。「入りました」と出たら終わり。

## 3. 試す

1. スタートボタンを押して `PPEW` と打ち、「PPEW Writer」を開く。
2. 「新しく作る」で文書を作り、日本語で何か打って変換し、Enter で確定する。
3. 見るのは次の2つ。おかしければ画面の写真を撮って知らせる。
   - 窓が開いて、文字がふつうに読める大きさで出る。
   - 変換中の文字と候補の一覧が、打っている場所のそばに出る。

Sheets・Slides・PDF も同じようにスタートメニューから開ける。

## ファイルをダブルクリックで開きたいとき

開きたいファイルを右クリック →「プログラムから開く」→「別のプログラムを選択」→ PPEW を選ぶ。

## 新しくする

```
cd $HOME\ppew
git pull
```

の後、`install.cmd` をもう一度ダブルクリック（アプリは閉じておく）。
