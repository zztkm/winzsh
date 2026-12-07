# winzsh の開発メモ

## プルリクエスト

- 変更は原則として `gh stack`（`github/gh-stack`）で stacked PR として提出する。レビューできる変更単位ごとに 1 ブランチ・1 PR とし、その変更に必要なテストとドキュメントは同じ PR に含める。
- 新しいスタックは `gh stack init --base main <ブランチ>` で始める。続く変更は `gh stack add <ブランチ>` で積み、各 PR の base は直前のブランチにする。無関係な作業を同じスタックに積んだり、単独で完結する変更を無理に分割したりしない。
- 検証後に `gh stack submit` で GitHub に提出する。既存の PR は下の段から順に `gh stack link <PR番号> <PR番号> ...` で登録し、`gh stack checkout <PR番号>` で手元に取り込める。base を手動でつなぐだけで済ませず、`gh stack view --short` でスタック URL と PR の順序を確認する。
- ローカル作業のみ・push 禁止の明示指示がある場合は、その指示を優先し、GitHub への提出は行わない。

## リリース

採番規則と公開手順は [RELEASING.md](RELEASING.md) を参照。

- 正式版は、ユーザーが「正式版として公開して」と明示した場合にのみ公開する。「リリースして」だけでは正式版の許可と解釈せず、開発版の接尾辞を維持する。意図が不明なら公開前に確認する。
- 同じ正式版に向けた開発版は `-dev` → `-dev.1` → `-dev.2` の順で採番し、`MICRO` は変えない。`-dev.N` も必ず Pre-release として扱う。
- この許可なしに開発版の接尾辞を外したり、正式版のタグを作成・push したり、GitHub の Pre-release を正式版に変更したりしない。`main` へのマージ、ローカルの `cargo build --release`、端末へのインストールは正式版公開の許可ではない。
- プレリリース・正式版ともに、バージョン更新 PR が `main` にマージされるまでタグを作成・push しない。スタックでは途中の PR ブランチへのマージだけでは足りない。マージ後に `git fetch origin main` し、`origin/main` 上で `Cargo.toml` のバージョンを確認したコミットに `v<バージョン>` タグを付けて push する。

## 検証

- Windows x64 で作業する。クローン後に [prek](https://prek.j178.dev/) を用意し、リポジトリのルートで `prek install` を一度実行する。
- Rust・Cargo 設定などの変更時は、コミット前に Clippy が全 Cargo ターゲットを検査する。警告も失敗として扱う。Clippy だけを手動で実行するには `prek run cargo-clippy --all-files`。
- CI と同じフックを全件実行するには `prek run --all-files`。その後 `cargo test --locked --all-targets` で Windows 統合テストまで実行する。フックの定義は [prek.toml](prek.toml)、CI の手順は [.github/workflows/ci.yml](.github/workflows/ci.yml) を参照する。
- 性能のゴールデンファイルは `benchmarks/windows-x64.json`。更新は `python tools/bench.py --update` → `git diff -- benchmarks/windows-x64.json`。手順と計時範囲は [DEVELOPMENT.md](DEVELOPMENT.md) を参照。
- 性能・対話の任意検証: `cargo build --locked --release` 後に `python tools/bench_ls.py`、`python tools/check_console.py`。Windows の Python 3 を使い、専用ディレクトリと専用コンソールで測る。測定条件・比較値・次の課題は [DEVELOPMENT.md](DEVELOPMENT.md) に記録している。
- 絵文字を含む確定行の再描画はコンソールホストによって異なる。Rex で再現する場合は、上記ビルド後に `python tools/check_console.py --console-host "<Rex 同梱の OpenConsole.exe のパス>"` で同じホストの出力を検査できる。
- Rust を更新するときは `Cargo.toml` の `rust-version` と `rust-toolchain.toml` の `channel` を同じバージョンにする。

## 変更時の注意

- [SPEC.md](SPEC.md) は現行仕様と次期仕様を区別して読む。バックスラッシュはエスケープ文字ではない。引数渡しを変更したら、空白を含むパスと末尾のバックスラッシュをテストする。
- カレントディレクトリを暗黙にコマンド検索の対象にしない。検索規則を変えるときは、起動・`which`・Tab 補完が一致するかを確認する。
- 対話操作の変更は、自動テストに加え Windows Terminal 上で矢印キー、Tab、編集中および外部コマンド実行中の Ctrl+C を確認する。
- マニュアルの英語版は `docs/` 直下、日本語版は `docs/ja/` に置く。対応する章はファイル名と `post_slug`（拡張子なしのファイル名）をそろえ、内容は両方を更新する。CSS と画像は `docs/static/` で共有する。
- `docs/` で `vss serve` を実行して両言語をプレビューし、`vss build` でまとめてビルドする。`docs/dist/` は生成物なので編集しない。
- README とマニュアルでは、利用できる機能と使い方を説明する。「非対応」と書くのは設計上対応しないと決めたものに限り、未実装の機能は列挙しない。
