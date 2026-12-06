---
title: ソースからビルドする
post_slug: build
og_image: og/build.png
description: Windows 11 x64 で winzsh のソースを取得し、Rust と MSVC でビルドして起動する手順。
---

# ソースからビルドする

winzsh の変更を手元で試すための手順です。使い始めるだけならビルド環境は必要ありません。[はじめに](index.html) の手順で配布版をダウンロードしてください。

## 準備

Windows 11 x64 に Git、[rustup](https://rustup.rs/)、MSVC のビルド環境を用意します。MSVC と Windows SDK は、Visual Studio Build Tools の「C++ によるデスクトップ開発」からインストールできます。

## ビルドと起動

PowerShell で次のコマンドを実行します。すでにクローンしている場合は、リポジトリのルートで `cargo build` の行から始めてください。rustup は `rust-toolchain.toml` で指定された Rust を使用します。

```powershell
git clone https://github.com/zztkm/winzsh.git
cd winzsh
cargo build --locked --release
.\target\release\winzsh.exe
```

winzsh のプロンプトで `version` を入力すると、ビルドしたバージョンを確認できます。`exit` で PowerShell に戻ります。
