# winzsh のリリース手順

## バージョニング

winzsh は [CalVer](https://calver.org/) の `YYYY.MM.MICRO` 形式を使います。`YYYY.MM` はリリース年月（UTC）で、月はゼロ埋めしません。`MICRO` はその月の正式版の番号で、`0` から始まります。

同じ正式版に向けた最初の開発版は `-dev`、2 回目以降は `-dev.1`、`-dev.2`、… とします。たとえば `2026.12.0-dev` → `2026.12.0-dev.1` → `2026.12.0-dev.2` はすべて `2026.12.0` に向けた開発版です。開発版を出すだけでは `MICRO` を上げません。同じ月に次の正式版の開発を始めるときは、`2026.12.1-dev` から始めます。

## 公開手順

接尾辞のない正式版は、ユーザーが「正式版として公開して」と明示した場合にのみ公開します。「リリースして」だけなら開発版の接尾辞を維持します。

プレリリースも正式版も、次の順序で公開します。

1. [Cargo.toml](Cargo.toml) と [Cargo.lock](Cargo.lock) のバージョンを更新する PR を `main` にマージします。未マージの PR や、スタックの途中のブランチにマージしただけの変更にはタグを付けません。
2. `git fetch origin main` でマージ結果を取得し、`origin/main` 上のリリース対象コミットで `Cargo.toml` のバージョンを確認します。
3. そのコミットにバージョンと一致するタグ（例: `v2026.12.0-dev.1`）を付け、そのタグを push します。

タグの [Windows CI](.github/workflows/ci.yml) が成功すると、`winzsh.exe`、README、LICENSE を `winzsh-windows-x64.zip` にまとめ、GitHub Release に添付します。`-dev` と `-dev.N` はどちらも Pre-release です。規則外のタグやバージョン不一致では公開しません。PR や `main` への通常の push でも公開しません。
