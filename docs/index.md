---
title: はじめに
post_slug: index
og_image: og/index.png
description: Windows 11 x64 で winzsh をビルドし、最初のコマンドを実行するまでのガイド。
---

# はじめての winzsh

winzsh は、Windows のパスとネイティブコマンドをそのまま使える対話シェルです。Windows Terminal 上で、履歴・Tab 補完・パイプを使って作業できます。WSL や MSYS は必要ありません。

## 1. ビルドして起動する

Windows 11 x64 に rustup と MSVC のビルド環境を用意します。Rust のバージョンはリポジトリの `rust-toolchain.toml` で指定しています。ソースを取得したら、リポジトリのルートで次のコマンドを実行してください。

```text
cargo build --release
.\target\release\winzsh.exe
```

作業ディレクトリと `>` が表示されたら起動完了です。Windows Terminal に登録する場合は、プロファイルの「コマンド ライン」に、ビルドした `winzsh.exe` の絶対パスを指定します。

## 2. ディレクトリを移動する

次は **winzsh のプロンプト**に入力します。空白を含むパスは引用符で囲みます。バックスラッシュを重ねてエスケープする必要はありません。

```text
cd "C:\Program Files"
pwd
ls
cd ~
```

`pwd` は現在地のフルパス、`ls` はディレクトリの内容を表示します。最後の `cd ~` でホームに移動します。終了するには `exit` を入力してください。

## 用途に合わせて起動する

以下は `winzsh.exe` のあるディレクトリからの起動例です。

| 目的 | コマンド |
| --- | --- |
| バージョンを確認する | `.\winzsh.exe --version`（winzsh のプロンプトでは `version`） |
| 起動設定を読み込まずに試す | `.\winzsh.exe --no-rc` |
| コマンドを一つ実行して終了する | `.\winzsh.exe -c "pwd"` |
| UTF-8 のスクリプトを実行する | `.\winzsh.exe .\example.wz` |

`-c`、スクリプト、標準入出力をリダイレクトした起動では、起動設定を読み込まず、プロンプトも表示しません。

## 次に読む

- [コマンドと構文](commands.html) — コマンドの探し方、変数の展開、パイプとリダイレクト。
- [対話操作と設定](interactive.html) — Tab 補完や履歴の使い方と、`.winzshrc` による設定。
