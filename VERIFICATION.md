# winzsh 検証レポート

基準は `ff59d8a`（`main`、作業差分なし）。Windows 11 x64 / MSVC、Rust・Cargo 1.100.1、prek 0.5.12 で、変更前の `cargo build --locked`、`cargo test --locked --all-targets`（単体 35・Windows 統合 45）、`prek run --all-files` はすべて成功した。Linux 側は WSL Ubuntu 24.04 x86_64。公開、push、ユーザーのシェル設定や実行ファイルの差し替えは行っていない。

## 責務・契約と優先順位

```text
CLI / スクリプト / stdin → main::run_reader ───┐
Win32 キー → Editor (履歴・Tab・描画) ─────────┤
                                             └→ Shell::run_line → syntax::parse → パイプライン評価
                                                                                    └→ 組み込み / 子プロセス
別経路: self update → update → 埋め込み PowerShell
```

外部公開面は Windows の CLI とシェル文法（標準入出力・終了コードを含む）。公開 Rust ライブラリ API はない。[SPEC.md](SPEC.md) の現行部分と [コマンドマニュアル](docs/commands.md) を基準とし、次期の関数・コマンド置換は対象外とした。配布バイナリの依存関係は従来どおり標準ライブラリと OS API。今回追加したクレートは開発時のみ。

| 優先 | 境界と根拠 | 検証した契約／従来の不足 |
| --- | --- | --- |
| 高 | [`syntax`](src/syntax.rs) → [`exec`](src/exec.rs)、[`complete`](src/complete.rs) | 引用された空語・空白・日本語・末尾 `\` を維持。展開値は再解析しない。行を解析し終えてから実行。リダイレクトの種類・順序、演算子、異常な変数名、語中 Tab の置換範囲を追加検証。手書き例だけでは補完と構文の差を見逃していた。 |
| 高 | [`state::Shell`](src/state.rs)、[`exec/dirs`](src/exec/dirs.rs) | cwd・直前・保存スタックはシェル内で保持し、プロセス全体の cwd/env を変更しない。成功移動のみ直前を更新し、不在の移動先では状態を維持。保存先の末尾が次の復帰先。単発の成功・失敗に加え長い混合操作列を検証。 |
| 高 | [`exec::Streams`・`pipeline`](src/exec.rs)、[`filters`](src/exec/filters.rs) | パイプを全段起動後に待ち、外部段は子プロセス、組み込み段は `Shell` のコピーを持つスレッド。`Arc<File>` と複製ハンドルでストリームを所有し、`source` は継承。stdin スクリプトが入力を所有する場合は子に既定で EOF。フィルターは LF/CRLF・最終改行のない行をバイト単位で保持。既存統合テストにバイト列参照モデル・EOF・書き込みエラーを追加。 |
| 高 | [`console`](src/console.rs)、[`layout`](src/console/layout.rs)、[`view`](src/console/view.rs) | カーソルは UTF-8 の書記素境界。実測幅を使って行を分割し、幅ぴったりなら挿入位置には次の行が必要。表示範囲にカーソルを収める。Unicode とリサイズは既存ネイティブテスト、行計算は Kani/Miri、キー操作は専用コンソールで検証。 |
| 高・今回の変更外 | [`state::resolve`](src/state.rs)、[`batch`](src/batch.rs)、[`files`](src/exec/files.rs)、[`prompt_process`](src/console/prompt_process.rs)、[`update`](src/update.rs) | PATH/PATHEXT の順序・暗黙の cwd 検索禁止、バッチ引数の字義どおりの引き渡しまたは拒否、転送時の上書き拒否、プロンプトの出力・時間制限と子孫の回収は Windows テストを再実行。自己更新は fixture のみ。ネットワーク／実ユーザー環境・全 Win32 失敗経路は対象外。 |

Win32 境界の読み取り確認: `Editor::event` は成功かつ読み取り件数 1 でのみ `MaybeUninit` を読み、イベント種別を確認してから union のキーを読む。`ModeGuard` はモードを復元する。`Glyphs::new` の ICU には生存中の UTF-16 バッファと検査済み `i32` 長を渡し、イテレータを先に破棄する。ファイル操作の UTF-16 パスは NUL を検査して終端を付ける。自動プロンプトの Job Object は `OwnedHandle` で所有し、割当後に子を再開する。これらの確認と Windows テストは、FFI の ABI・全ハンドル寿命・ホスト固有のタイミングが正しいことの証明ではない。

## 再現した問題と修正

1. **先頭の `2>` / `2>>` の後でコマンドを補完できない。** 例: `2>NUL ech<Tab>`。パーサーでは `2>` 全体が演算子だが、補完用の不完全入力スキャナーは `2` をコマンド位置の語として消費していた。トークン境界で直後が `>` の `2` だけを演算子の一部とした。引用された `'2'`、独立した `2`、語の途中の `2` は従来どおり語。修正前の単体テストは候補なしで失敗し、修正後は単体と `tools/check_console.py` で実際の Tab を確認。
2. **書記素幅を無条件に足すと折り返し判定前にオーバーフローする。** 幅 2 の行に 1 セルを置いた後、幅計測が `usize::MAX` を返すよう注入すると、デバッグビルドで `col + cells` が panic した。現行 Win32 計測でこの値に達したわけではない。残容量との比較に変え、正の幅と `col <= width` のもとで容量を超えない計算とした。行計算だけを `src/console/layout/rows.rs` に分離し、単体・Kani・Miri で同じ実装を使用。
3. **共有パイプから `head` が未読行まで消費する（追補で修正）。** 一時ディレクトリで `data` を `one\ntwo\n`、`read.wz` を `head -n 1\ncat\n` とする。修正前の `winzsh -c 'source read.wz < data'` は両行、`winzsh -c 'cat data | source read.wz'` は `one` のみを出力し、両方とも終了 0 を実測した。ディスクでは `BufReader` の先読みを seek で戻せるが、パイプでは戻せない。対策と再検証は「共有パイプの追補」を参照。

## 初回の検証結果

以下は共有パイプ修正前の集計。

- **Windows:** 全フック、全 Cargo ターゲット、単体 45・統合 46、別マニフェストの行計算テストと Clippy。専用の headless conhost で Unicode 確定行、矢印、履歴・Tab、編集中・外部コマンドおよびフィルター実行中の Ctrl+C を確認。GUI の Windows Terminal は未実施。
- **proptest 1.12.0:** (1) 構造を先に生成したコマンド列と AST・展開の一致、(2) 補完で引用した任意の非空 Unicode 文字列がちょうど一つのリテラルに戻ること、(3) LF・CR・NUL・任意バイトを含む入力の `cat` / `head` / `tail` とスライス参照モデルの一致・`head` 後の未読位置、(4) 存在しない移動先を含む最大 99 操作と「現在地を先頭に持つ配列」モデルの一致。フィルターでは `0` と `usize::MAX` も探索し、2 度目の EOF 読み取りはテスト用入力がエラーにするため、誤ったループがテスト全体を止めない。既定の CI 件数に加え、seed 101 で各 1,024 ケースも実施。未変異の実装で生成した失敗シードはなく、再現した欠陥は決定的回帰テストにした。
- **Kani 0.68.0（同梱 nightly-2026-08-21）:** 2 ハーネス成功、到達性カバー 4/4。`cell_step_preserves_row_budget` はループなし。`width > 0` / `col <= width` のすべての x64 `usize` と任意の書記素幅で、容量・折り返しと次の列を検証。比較は独立に `u128` で計算する。`viewport_keeps_caret_visible_with_minimal_scroll` は 1–5 行、既存行のキャレット、任意の正の画面高・以前のオフセット（unwind 6、展開検査成功）。キャレットが可視で、任意の可視な別候補よりスクロール距離が大きくないことを検証した。`Vec` を含む行分割全体を直接検査する試行は CBMC の資源使用により打ち切った。全行数・全グラフェム列・割当失敗・FFI の証明ではない。
- **Kani の負例:** 隔離コピーで旧 `col + cells` は加算オーバーフロー、`col == width` → `col > width` は折り返し判定の反例をそれぞれ出した。スクリプトは所定の失敗チェックまで照合し、ビルド失敗・タイムアウトを検出成功に数えない。
- **Miri 0.1.0 (`c7d5ba59d8`, nightly-2026-11-21):** Linux の別マニフェストで行分割の代表ケース（空、ゼロ幅、極端な幅、ぴったり、表示高変更）を実行し、報告なし。Win32 と ICU に依存する全体のテストは Miri の対象外。今回の対象自体は安全な Rust で、UB 不在の証明ではない。
- **Fuzz (`cargo-fuzz` 0.13.2、libfuzzer-sys 0.4.13、同じ Linux nightly):** 実装のパーサー・alias の字句解析・展開を ASan 付きで 100,000 回（seed 101、上限 4096 バイト）、クラッシュ・panic・不変条件違反なし。Fuzzer が選んだ終了時の生成長制限は 89 バイトであり、4096 バイトまで網羅したわけではない。不正 UTF-8 は置換付き UTF-8 に変換し、入力を実行せず AST の構造と展開経路のみを検査した。

### Mutation Testing

`cargo-mutants` 27.1.0 が検出した変更前の全 855 候補のうち、構文・補完・ディレクトリ状態・フィルターを中心に選択した（あわせて抽出されたストリーム初期化の変異も含む）。下表は **テスト失敗** と **タイムアウト** を区別する。別プロセスの Win32 挙動もあるので全プロジェクトの検出率とはみなさない。

| 実行 | 総数 | 検出 | 生存 | タイムアウト | ビルド不能 |
| --- | ---: | ---: | ---: | ---: | ---: |
| 変更前 | 125 | 108 | 15 | 2 | 0 |
| 初回追加テスト後 | 128 | 118 | 7 | 3 | 0 |
| 語中補完テスト改善後（EOF 対策前の全選択範囲） | 128 | 119 | 5 | 4 | 0 |
| EOF 対策後の `Filter::process` 再検証（対象内 8 件） | 8 | 8 | 0 | 0 | 0 |

追加の stderr トークン判定により候補が 3 件増えた。変更前の生存例のうち、不正な変数名、末尾の `||`、ホームなし `cd`・空の `cd`、フィルターの usage、補完のリダイレクト分岐に対し、意味のある入出力または状態を追加した。最初の語中補完テストはカーソルが引用開始の後ろにあり、開始記号を無視する変異を検出できなかった。開始記号の手前と引用なしの語中にもカーソルを置き、置換範囲と残りの行を照合した。`tail` の EOF 条件反転はプロパティテストでハングしたため、上記の入力と空入力回帰で有限時間の失敗に変えた。

- `Streams::interactive` の `foreground_filters` 省略: Cargo テストだけでは対話経路に到達しない。隔離コピーで同じ変異を入れた `check_console.py` は Ctrl+C 後の `cat-stopped` が出ず失敗した。
- 継承 stdin の `Head && !is_terminal()` に関する 4 変異: 常に真、常に偽、`||`、`!` の削除。既存 fixture では子側のハンドル複製と標準入力ロックの使い分けが同じ出力になる。端末・通常ファイル・非 seek パイプでの連続読み取りと中断に差があり得るため、等価と断定しない。共有パイプの契約整理と併せてストリーム種別ごとに検証する。
- `Streams::for_stdin_script` や `Shell::pipeline` の input 更新を省く 2 変異: タイムアウト。入力所有・EOF が失われるクラスであり、通常のアサーションによる検出には算入しない。`Filter::process` の EOF 比較のタイムアウトは、別行の単体テスト再検証でテスト失敗として検出した。ハングする Windows 統合テストには次にプロセスツリー単位の監視を検討する。

## 再現と運用

通常の Windows CI はプロパティテストを含む全 Cargo ターゲットと小さなポータブルテストを実行する。重い検証は構文・レイアウト・入出力変更時またはリリース前に任意実行する。

```powershell
prek run --all-files
cargo test --locked --all-targets
powershell.exe -NoProfile -File tests/release-tag.ps1
cargo test --locked --manifest-path tools/verification/Cargo.toml --target-dir target/verification/portable
cargo build --locked --release
python tools/check_console.py

# 個別のプロパティテストも同じ環境変数と test 名のフィルターで再実行できる。
$env:PROPTEST_RNG_SEED = '101'
$env:PROPTEST_CASES = '1024'
cargo test --locked --bin winzsh
Remove-Item Env:PROPTEST_CASES, Env:PROPTEST_RNG_SEED

# ローカルのインストール先。比較時は基準コミットを別の作業ディレクトリに用意する。
$root = Join-Path $PWD 'target/verification'
New-Item -ItemType Directory -Force "$root/sweep" | Out-Null
cargo binstall cargo-mutants@27.1.0 --root "$root/mutants-tool" --strategies crate-meta-data --no-confirm
$scope = '(in (lex|parse|variable|Word::expand|alias_words|quote_word|history_variants|target|Shell::change_directory|Shell::cd|Shell::directory_stack|Filter::process)|src/exec/filters\.rs.* in run)$'
& "$root/mutants-tool/bin/cargo-mutants.exe" mutants -F $scope -j 6 --no-shuffle -t 40 --build-timeout 90 -C=--locked -o "$root/sweep"
# EOF 対策の再検証
& "$root/mutants-tool/bin/cargo-mutants.exe" mutants -f src/exec/filters.rs -F 'in Filter::process$' -j 2 --no-shuffle -t 120 --build-timeout 120 -C=--locked -- exec::filters::tests
```

WSL/Linux x86_64 では Kani/Miri は `tools/verification/`、ファズは `tools/verification/fuzz/` の別マニフェストを使用する。Linux 版 winzsh のビルドではない。Rustup のユーザーツールチェーンとローカルツールを使う。ファズのビルドには C++ コンパイラも必要。

```bash
tools_dir="$HOME/.cache/winzsh-verification"
cargo +1.100.1 install --locked --root "$tools_dir/kani-0.68.0" kani-verifier --version 0.68.0
cargo +1.100.1 install --locked --root "$tools_dir/fuzz-0.13.2" cargo-fuzz --version 0.13.2
export PATH="$tools_dir/kani-0.68.0/bin:$tools_dir/fuzz-0.13.2/bin:$PATH"
export KANI_HOME="$tools_dir/kani-0.68.0/home"
cargo kani setup
CARGO_TARGET_DIR="$tools_dir/kani-build" cargo kani --manifest-path tools/verification/Cargo.toml
bash tools/verification/check-kani-mutations.sh

rustup toolchain install nightly-2026-11-21 --profile minimal --component miri,rust-src
CARGO_TARGET_DIR="$tools_dir/miri" cargo +nightly-2026-11-21 miri test --locked --manifest-path tools/verification/Cargo.toml
cargo +nightly-2026-11-21 fetch --locked --manifest-path tools/verification/fuzz/Cargo.toml
corpus=$(mktemp -d)
cp tools/verification/fuzz/seeds/* "$corpus/"
CARGO_TARGET_DIR="$tools_dir/fuzz-build" cargo +nightly-2026-11-21 fuzz run \
  --fuzz-dir tools/verification/fuzz syntax "$corpus" -- -seed=101 -runs=100000 -max_len=4096
```

Cargo-mutants の集計・差分はローカルの `target/verification/{before,after,final,filter-followup}/mutants.out/`、ほかの確認ログも `target/verification/` に置いた（追跡対象外）。残る優先課題は、Windows Terminal 上の手動操作・複数ホストでのリサイズ、異常なコンソール情報や OS API 失敗の注入、I/O エラー後や並行変更時のファイル操作の事後条件。今回のテストは任意のスケジューリング、巨大入力の資源上限、競合時のファイルシステム安全性を保証しない。

## 共有パイプの追補

[`Input`](src/exec.rs) で、1 コマンドが使い切る入力と後続に引き継ぐ入力を区別する。パイプライン段に新設した入力とその段の `<` は通常は使い切りだが、`source` が同じハンドルを複数コマンドに渡す際は共有入力に切り替える。対話時にフィルターを子プロセスで動かす場合にも区別を引き継ぐ。

[`filters::run`](src/exec/filters.rs) は `head` が共有パイプを読むときだけ読み取りバッファを 1 バイトに絞る。指定行より後ろは OS のパイプに残るため、次の読者が外部プロセスでもそのまま読める。ディスクの seek による復元と、通常の `producer | head` のバッファ読み取りは維持。Windows 固有の peek や先読みを転送する中継プロセスは追加しない。

- 変更前は、入れ子の `source` と `-c` に継承したパイプの両回帰テストで未読データ欠落を再現。変更後は両方成功し、後続が `cat` / 外部プロセスのどちらでもバイト列（CRLF、空行、NUL、末尾改行なし）を維持。`head -n 0` と、書き込み側が開いたままでも指定行を受け取ったら終了することも確認。
- Windows の全フック、単体 45・統合 49、専用コンソールチェックが成功。専用コンソールでは共有パイプと通常の `cat | head` を両方検査。`cargo test --locked --test windows head_` で関連統合テストだけを再現できる。
- `head_` に絞った追加 Mutation Testing は 13 件中 7 件を検出、6 件生存。共有入力の指定を省く・パイプ判定を反転するなど、データを失う変異は検出した。残りは使い切り読み取りの性能差、対話・stdin スクリプトの初期化（このテストフィルターの対象外）、フィルター専用モードから `source` に到達しない分岐。ログは `target/verification/head-pipe/mutants.out/`。
- 1 MiB の先頭行を使い、release バイナリのプロセス起動を含めて前後を交互に実行した簡易計測（各 2 回予熱、6 回の中央値）では、単独段 `cat data | head -n 1 > NUL` は 6.40 → 6.47 ms。共有入力の `cat data | source read.wz`（`head -n 1 > NUL` の後に `cat`）は 6.98 → 164.68 ms。共有入力で非常に長い行を読むと細粒度 I/O のコストがある。変更前は未読データを欠落させるため、共有の前後は同じ仕事量の比較ではない。

## Windows パス表現の固定ケース

`cargo test --locked --test windows windows_path_` で再現できる。相対・`.\` 付き・絶対パスと、ASCII・空白・日本語・アポストロフィを含む名前の全 12 通りで、`cat` が返すバイト列と `cd` 後の `pwd` を照合する。別の固定ケースでは、同じドライブと接尾部を持つ `C:foo` と `C:\foo` が異なる内容のファイルを読むことを確認する。ドライブ文字は一時ディレクトリから取り、UNC 上ではドライブ相対パスのケースを実行しない。

通常のテストには `\\?\` 付きの短い絶対パスと、接頭辞を除いても UTF-16 で 260 コード単位を超えるパスを含める。どちらも絶対パスの `cat`、`cd` 後の `pwd`、移動後の相対 `cat` を照合する。接頭辞なしの長いパスや外部コマンドへの引数渡しは、この検証には含めない。

UNC と別ドライブは、必要な環境がない場合に成功と数えないよう既定では `ignored` とする。実行する場合は、書き込み可能なテスト専用ディレクトリを指定する。各テストはその中の固有の一時ディレクトリだけを使う。UNC では `cd` / `pwd` / `cat` と、UNC を現在地とした `.cmd` の明示的拒否を確認する。別ドライブではドライブ文字を切り替えた後、元のドライブにある同名ファイルを読まないことを確認する。

```powershell
$env:WINZSH_TEST_UNC_ROOT = '\\server\share\winzsh-tests'
cargo test --locked --test windows windows_path_unc -- --ignored

$env:WINZSH_TEST_OTHER_DRIVE_ROOT = 'D:\winzsh-tests'
cargo test --locked --test windows windows_path_changes_drive -- --ignored
```
