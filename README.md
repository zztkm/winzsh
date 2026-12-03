<img src="docs/static/mark.svg" alt="winzsh のロゴ" width="80" height="80">

# winzsh

Windows zztkm shell.

Windows のパスとネイティブコマンドをそのまま扱える、Windows 11 x64 向けの対話シェルです。

![winzsh の実行画面](docs/static/winzsh-screenshot.png)

## バージョニング

winzsh は [CalVer](https://calver.org/) の `YYYY.MM.MICRO` 形式を使います。`YYYY.MM` はリリース年月（UTC）で、月はゼロ埋めしません。`MICRO` はその月の正式版の番号で、`0` から始まります。

同じ正式版に向けた最初の開発版は `-dev`、2回目以降は `-dev.1`、`-dev.2`、… とします。たとえば `2026.12.0-dev` → `2026.12.0-dev.1` → `2026.12.0-dev.2` はすべて `2026.12.0` に向けた開発版です。開発版を出すだけでは `MICRO` を上げません。同じ月に次の正式版 `2026.12.1` の開発を始めるときは、`2026.12.1-dev` から始めます。

## 配布とリリース

[GitHub Releases](https://github.com/zztkm/winzsh/releases) から `winzsh-windows-x64.zip` をダウンロードし、展開して `winzsh.exe` を起動できます。

インストール後は `winzsh self update --check` で更新を確認し、`winzsh self update` で起動した実行ファイルを更新できます。正式版からは正式版のみ、開発版からは開発版と正式版が対象です。更新後は winzsh を起動し直してください。バックアップから戻す手順は[マニュアル](https://zztkm.github.io/winzsh/)を参照してください。

プレリリースも正式版も、次の順序で公開します。

1. `Cargo.toml` と `Cargo.lock` のバージョンを更新する PR を `main` にマージします。未マージの PR の先端にはタグを付けません。
2. `git fetch origin main` でマージ結果を取得し、`origin/main` 上のリリース対象コミットで `Cargo.toml` のバージョンを確認します。
3. そのコミットにバージョンと一致するタグ（例: `v2026.12.0-dev.1`）を付け、そのタグを push します。

タグの Windows CI が成功すると、`winzsh.exe`、README、LICENSE を ZIP にまとめて GitHub Release に添付します。`-dev` と `-dev.N` はどちらも Pre-release です。接尾辞のないタグは正式版公開の明示的な指示がある場合にのみ使います。規則外のタグやバージョンの不一致では公開しません。PR や `main` への通常の push でも公開しません。

## ビルドと起動

Windows x64 に rustup と MSVC のビルド環境を用意してください。リポジトリのルートで次のコマンドを実行すると、rustup が `rust-toolchain.toml` で指定した Rust を使用します。

```text
cargo build --release
target\release\winzsh.exe
```

- `winzsh` — 標準入力・標準出力の両方がコンソールなら対話モード。それ以外は標準入力からコマンドを読む。
- `winzsh --version` — バージョンを表示して終了。winzsh のプロンプトでは `version` で同じ表示を確認できます。
- `winzsh --no-rc` — 起動設定を読まずに起動。
- `winzsh -c "pwd"` — 渡されたコマンドを実行。
- `winzsh .\example.wz` — UTF-8 のスクリプトを実行。拡張子は自由です。

`-c`、スクリプト、リダイレクトされた標準入出力での起動では、起動設定もプロンプトも使いません。標準入力をコマンドの読み取りに使う場合、子コマンドの入力は既定で EOF になります。データを渡すには `<` またはパイプを使ってください。`-c` とスクリプトファイル実行では子コマンドが標準入力を引き継ぎます。

## 構文

以下は **winzsh のプロンプト内**で入力する例です。

```sh
cd "C:\Program Files\"
cd "\\server\share"
cd D:\work
.\tool.exe "日本語の引数\"
export LABEL="空白 を含む値"
echo "$LABEL ${USERPROFILE}"
producer.exe | consumer.exe > "result.bin"
consumer.exe < "result.bin" >> log.txt 2> errors.txt
tool.exe && echo success || echo failed
pwd; ls
```

- バックスラッシュはエスケープ文字ではありません。単一引用符の中は変数も展開せず、二重引用符の中では `$NAME` と `${NAME}` を展開します。変数の値は空白で分割せず、構文として再解釈しません。引用符を文字として渡すには、もう一方の引用符で囲みます。
- パイプは外部コマンドの出力をバイト列のまま渡します。パイプラインの終了コードは最後のコマンドのものです。パイプライン内の `cd`、`export` などは後続の行に状態を残しません。
- リダイレクトは `<`、`>`、`>>`、`2>`、`2>>` に対応します。通常のスクリプトは行単位で実行し、語の開始位置にある `#` から先はコメントです。
- コマンド名は `PATH` と `PATHEXT` で検索します。カレントディレクトリを暗黙に検索しません。そこで実行するファイルは `.\tool.exe` のように指定します。`PATH` の空要素とカレントディレクトリを指す相対要素は検索しません。
- `.cmd` と `.bat` は、解決したパスを Windows の `cmd.exe` に渡して実行します。たとえば `PATH` 上の `pi.cmd` は、`PATHEXT` に `.CMD` があれば `pi` で起動でき、`which pi` や Tab 補完でも見つかります。`PATHEXT` 未設定時は `.COM;.EXE;.BAT;.CMD` を使います。拡張子を明示した名前は `PATHEXT` に依存しません。
- バッチのパスや引数に `%`、二重引用符そのもの、制御文字が含まれる場合は、`cmd.exe` の再解釈を避けるため起動せずエラーにします。バッチは UNC の作業ディレクトリからは実行できません。
- `.ps1` は検索・起動の対象外です。`powershell.exe -File .\build.ps1` のようにインタープリターを指定します。

組み込み: `cd [DIR]`、`pushd [DIR]`、`popd`、`dirs [-p|-c]`、`pwd`、`ls [PATH...]`、`cat`、`head`、`tail`、`cp [-r] [--] SRC... DEST`、`mv [--] SRC... DEST`、`mkdir [-p] [--] DIR...`、`touch [-c] [--] PATH...`、`rm [-rf] [--] PATH...`、`rmdir [--] DIR...`、`which COMMAND...`、`echo [ARG...]`、`alias [NAME=VALUE...]`、`unalias [--] NAME...` / `unalias -a`、`export [NAME=VALUE...]`、`unset [--] [NAME...]`、`source FILE`、`clear`、`version`、`exit [STATUS]`。

## 対話操作と設定

作業ディレクトリなどのプロンプトも、入力中のコマンドも、端末の右端で折り返して表示します。プロンプトが右端まで埋まると、入力は次の行の先頭から始まります。日本語の全角文字や絵文字は表示幅に合わせて配置し、結合文字は途中で分けません。折り返しは表示だけで、履歴にも実行するコマンドにも改行は入りません。

| キー | 操作 |
| --- | --- |
| ← / → / Home / End | カーソル移動 |
| ↑ / ↓ | セッション内の履歴を移動 |
| Tab | コマンド名・パスを補完し、行末では入力に一致する履歴も候補に追加。Tab を繰り返して候補を切り替え |
| Ctrl+C | 編集中の行を取り消し。外部コマンドの実行中はコンソールの Ctrl+C イベントに任せ、終了後にプロンプトへ戻る |
| 空行で Ctrl+D または Ctrl+Z | シェルを終了 |

対話起動時にだけ `%USERPROFILE%\.winzshrc` を読み込みます。`USERPROFILE` が未設定・空・相対パスなら読み込みをスキップし、作業ディレクトリの設定を代わりに使うことはありません。設定ファイルは通常のコマンドと同じ構文を使います。編集後は `source "$USERPROFILE\.winzshrc"` で、シェルを終了せずに再読み込みできます。

```sh
# %USERPROFILE%\.winzshrc
export EDITOR=notepad.exe
alias ll='ls'
export PROMPT="winzsh> "
```

`PROMPT` 未設定時は作業ディレクトリを表示し、ホーム配下は `~\dev` のように省略します。`cd -` で直前の作業ディレクトリに戻れます。`cd ~` や `cd ~\Documents` も使えます。ホームは空でない `$HOME`、なければ `%USERPROFILE%` です。

### zprompt.exe を使う

`zprompt.exe` を `PATH` 上に置き、`.winzshrc` に次の行を追加します。

```sh
export PROMPT_COMMAND=zprompt.exe
```

`PATH` の検索には絶対ディレクトリだけを使います。実行ファイルの絶対パスも指定できます。対話入力の直前に、現在の作業ディレクトリと環境変数で引数なしの exe を一度だけ実行し、UTF-8 の標準出力を表示します。キー入力による再描画や非対話実行では起動しません。失敗、空出力、起動後 1 秒の待機上限または 16 KiB の出力上限を超えた場合は固定の `PROMPT`、未設定なら既定の表示に戻ります。プロンプトの子孫プロセスを常駐させることはできません。

### プロンプトの色

既定のプロンプトでは、作業ディレクトリを Soft Teal（`#7FD6D2`）、末尾の `>` を Amber（`#F2B84B`）で表示します。どちらも [ブランド配色](docs/brand-guidelines.md) を文字色にだけ使い、背景色、入力欄、コマンド出力の配色は変更しません。明るい背景で見づらい場合など、既定の色を無効にするには `.winzshrc` に `export NO_COLOR=1` を追加してください。

`PROMPT` を設定すると、既定のプロンプトが置き換わります。ANSI SGR（色や装飾を指定する `ESC[...m`）も記述でき、明示した装飾には `NO_COLOR` の影響はありません。`.winzshrc` では ESC の代わりに `\e` が使えます。

```sh
export PROMPT='\e[1;32mwinzsh> \e[0m'
```

この例ではプロンプトを太字の緑にします。色指定は表示幅に含まれず、プロンプトの描画後は自動でリセットされるため、入力行に色は引き継がれません。カーソル移動など SGR 以外の制御シーケンスは実行しません。Windows コンソールで ANSI 処理を有効にできない場合は、色なしで表示します。

## ドキュメント

[はじめに](https://zztkm.github.io/winzsh/)・[コマンドと構文](https://zztkm.github.io/winzsh/commands.html)・[対話操作と設定](https://zztkm.github.io/winzsh/interactive.html)
