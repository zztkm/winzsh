# winzsh

Windows のパスとネイティブコマンドをそのまま扱える、Windows 11 x64 向けの対話シェルです。

![winzsh の実行画面](assets/winzsh-screenshot.png)

## バージョニング

winzsh は [CalVer](https://calver.org/) の `YYYY.MM.MICRO` 形式を使います。`YYYY.MM` はリリース年月（UTC）で、月はゼロ埋めしません。`MICRO` は毎月 `0` から始まるリリース番号です。開発版には `-dev` を付けます。たとえば、最初の開発版は `2026.11.0-dev`、その正式版は `2026.11.0`、同じ月の次の正式版は `2026.11.1` です。

## ビルドと起動

Windows x64 に rustup と MSVC のビルド環境を用意してください。リポジトリのルートで次のコマンドを実行すると、rustup が `rust-toolchain.toml` で指定した Rust を使用します。

```text
cargo build --release
target\release\winzsh.exe
```

- `winzsh` — 標準入力・標準出力の両方がコンソールなら対話モード。それ以外は標準入力からコマンドを読む。
- `winzsh --no-rc` — 起動設定を読まずに起動。
- `winzsh -c "pwd"` — 渡されたコマンドを実行。
- `winzsh .\example.wz` — UTF-8 のスクリプトを実行。拡張子は自由です。

`-c`、スクリプト、リダイレクトされた標準入出力での起動では、起動設定もプロンプトも使いません。標準入力をコマンドの読み取りに使う場合、子コマンドへの入力は `<` またはパイプで別途指定してください。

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

組み込み: `cd [DIR]`、`pwd`、`ls [PATH...]`、`which COMMAND...`、`echo [ARG...]`、`alias [NAME=VALUE...]`、`export [NAME=VALUE...]`、`source FILE`、`clear`、`exit [STATUS]`。

## 対話操作と設定

長いコマンドは端末の右端で折り返して表示します。日本語の全角文字や絵文字は表示幅に合わせて配置し、結合文字は途中で分けません。折り返しは表示だけで、履歴にも実行するコマンドにも改行は入りません。

| キー | 操作 |
| --- | --- |
| ← / → / Home / End | カーソル移動 |
| ↑ / ↓ | セッション内の履歴を移動 |
| Tab | コマンド名またはパスの補完。候補が複数あれば Tab を繰り返して切り替え |
| Ctrl+C | 編集中の行を取り消し。外部コマンドの実行中はコンソールの Ctrl+C イベントに任せ、終了後にプロンプトへ戻る |
| 空行で Ctrl+D または Ctrl+Z | シェルを終了 |

対話起動時にだけ `%USERPROFILE%\.winzshrc` を読み込みます。作業ディレクトリの設定は自動では読み込みません。設定ファイルは通常のコマンドと同じ構文を使います。編集後は `source "$USERPROFILE\.winzshrc"` で、シェルを終了せずに再読み込みできます。

```sh
# %USERPROFILE%\.winzshrc
export EDITOR=notepad.exe
alias ll='ls'
export PROMPT="winzsh> "
```

`PROMPT` 未設定時は作業ディレクトリを表示し、ホーム配下は `~\dev` のように省略します。`cd ~` や `cd ~\Documents` も使えます。ホームは空でない `$HOME`、なければ `%USERPROFILE%` です。シェルスクリプトの完全互換、ワイルドカード展開、ジョブ制御、Lua 拡張は初期版の対象外です。

### zprompt.exe を使う

`zprompt.exe` を `PATH` 上に置き、`.winzshrc` に次の行を追加します。

```sh
export PROMPT_COMMAND=zprompt.exe
```

`PATH` の検索には絶対ディレクトリだけを使います。実行ファイルの絶対パスも指定できます。対話入力の直前に、現在の作業ディレクトリと環境変数で引数なしの exe を一度だけ実行し、UTF-8 の標準出力を表示します。キー入力による再描画や非対話実行では起動しません。起動失敗、非ゼロ終了、空出力の場合は固定の `PROMPT`、未設定なら既定の表示に戻ります。

### プロンプトの色

既定のプロンプトでは、作業ディレクトリを Soft Teal（`#7FD6D2`）、末尾の `>` を Amber（`#F2B84B`）で表示します。どちらも [ブランド配色](docs/brand-guidelines.md) を文字色にだけ使い、背景色、入力欄、コマンド出力の配色は変更しません。明るい背景で見づらい場合など、既定の色を無効にするには `.winzshrc` に `export NO_COLOR=1` を追加してください。

`PROMPT` を設定すると、既定のプロンプトが置き換わります。ANSI SGR（色や装飾を指定する `ESC[...m`）も記述でき、明示した装飾には `NO_COLOR` の影響はありません。`.winzshrc` では ESC の代わりに `\e` が使えます。

```sh
export PROMPT='\e[1;32mwinzsh> \e[0m'
```

この例ではプロンプトを太字の緑にします。色指定は表示幅に含まれず、プロンプトの描画後は自動でリセットされるため、入力行に色は引き継がれません。カーソル移動など SGR 以外の制御シーケンスは実行しません。Windows コンソールで ANSI 処理を有効にできない場合は、色なしで表示します。

## ドキュメントサイト

[はじめに](docs/index.md)・[コマンドと構文](docs/commands.md)・[対話操作と設定](docs/interactive.md) を、`docs/` から vss で静的サイトに生成できます。vss CLI をインストールした環境で、リポジトリのルートから実行してください。

```text
cd docs
vss serve
```

`http://localhost:8080` でプレビューできます。公開用には `docs/vss.toml` の `base_url` を公開先に合わせ、`docs/` で `vss build` を実行して `docs/dist/` の中身を配信してください。`dist/` は毎回再生成されるため、原稿や手書きのファイルは置かないでください。

## 検証

クローン後にリポジトリのルートで次を実行すると、コミット前のチェックが有効になります。すでに [prek](https://prek.j178.dev/) があれば、最初の行は不要です。

```text
cargo install --locked prek --version 0.5.12
prek install
```

コミット時はステージしたテキストの末尾空白・末尾改行、YAML / TOML の構文をチェックします。Rust の変更時は rustfmt も実行します。空白などが自動修正されたら差分を確認して再ステージしてください。Rust の整形差分は `cargo fmt --all` で修正できます（独立したテスト用プログラムは `rustfmt --edition 2024 tests/fixtures/probe.rs`）。

PR と `main` への push では、GitHub Actions の **Windows checks** が次の検証を行います。ローカルでも Windows x64 上で同じチェックを実行できます。

```text
prek run --all-files
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked --all-targets
```

開発と CI は同じ stable リリースに固定します。Rust を更新する際は `Cargo.toml` の `rust-version` と `rust-toolchain.toml` の `channel` を同じバージョンに変更してください。CI は実際に使用した Rust が `rust-version` と一致することも確認します。

テストには Windows ネイティブの引数渡し・バイナリパイプ・リダイレクト・非対話起動の統合テストが含まれます。対話操作を変更したときは、Windows Terminal 上でも矢印キー、Tab、編集中および外部コマンド実行中の Ctrl+C を確認してください。
