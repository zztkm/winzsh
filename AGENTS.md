# winzsh の開発メモ

## 検証

- Windows x64 で作業する。クローン後に [prek](https://prek.j178.dev/) を用意し、リポジトリのルートで `prek install` を一度実行する。
- Rust・Cargo 設定などの変更時は、コミット前に Clippy が全 Cargo ターゲットを検査する。警告も失敗として扱う。Clippy だけを手動で実行するには `prek run cargo-clippy --all-files`。
- CI と同じフックを全件実行するには `prek run --all-files`。その後 `cargo test --locked --all-targets` で Windows 統合テストまで実行する。フックの定義は [prek.toml](prek.toml)、CI の手順は [.github/workflows/ci.yml](.github/workflows/ci.yml) を参照する。
- 性能・対話の任意検証: `cargo build --locked --release` 後に `python tools/bench_ls.py`、`python tools/check_console.py`。Windows の Python 3 を使い、専用ディレクトリと専用コンソールで測る。測定条件・比較値・次の課題は [DEVELOPMENT.md](DEVELOPMENT.md) に記録している。
- Rust を更新するときは `Cargo.toml` の `rust-version` と `rust-toolchain.toml` の `channel` を同じバージョンにする。

## 変更時の注意

- [SPEC.md](SPEC.md) は現行仕様と次期仕様を区別して読む。バックスラッシュはエスケープ文字ではない。引数渡しを変更したら、空白を含むパスと末尾のバックスラッシュをテストする。
- カレントディレクトリを暗黙にコマンド検索の対象にしない。検索規則を変えるときは、起動・`which`・Tab 補完が一致するかを確認する。
- 対話操作の変更は、自動テストに加え Windows Terminal 上で矢印キー、Tab、編集中および外部コマンド実行中の Ctrl+C を確認する。
- マニュアルは `docs/` の原稿を編集し、同ディレクトリで `vss serve` でプレビュー、`vss build` でビルドする。`docs/dist/` は生成物なので編集しない。
