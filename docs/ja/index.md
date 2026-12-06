---
title: はじめに
post_slug: index
og_image: og/index.png
description: winzsh の特徴と、Windows 11 x64 で GitHub Releases の配布版を起動し、最初のコマンドを試す手順。
---

# はじめに

winzsh は、Windows のパスとコマンドを bash や zsh に似た操作感で使える、Windows 11 x64 向けの対話シェルです。WSL や MSYS は必要ありません。

![winzsh で ls と git status を実行した画面](../winzsh-screenshot.png)

## winzsh の操作例

**Windows のパスで移動する。** 次は `C:\` から始めたときの画面です。空白を含むパスは引用符で囲み、バックスラッシュはそのまま書きます。`cd -` で一つ前の場所に戻ると、プロンプトの現在地も変わります。

```text
C:\> cd "C:\Program Files"
C:\Program Files> pwd
C:\Program Files
C:\Program Files> cd -
C:\
C:\>
```

**Windows のコマンドをパイプでつなぐ。** `tasklist.exe` が表示するプロセスのうち、`findstr.exe` でエクスプローラーの行だけを取り出します。プロセス ID やメモリ使用量は実行時によって変わります。

```text
C:\> tasklist.exe | findstr.exe /i explorer.exe
explorer.exe                  9000 Console                    6    468,016 K
C:\>
```

**Tab で補完し、↑ で履歴を呼び戻す。** `wher` まで入力して Tab を押すと `where` と空白が入ります。続けて `cmd.exe` と入力して Enter を押すと、その場所が表示されます。次のプロンプトでは ↑、Enter の順に押すだけで同じコマンドをもう一度実行できます。

```text
C:\> where cmd.exe
C:\Windows\System32\cmd.exe
C:\> where cmd.exe
C:\Windows\System32\cmd.exe
C:\>
```

## GitHub Releases からインストールする

インストーラーやスクリプトは用意していません。AI などを利用して GitHub Releases からバイナリを取得しインストールしてください。

1. [winzsh の GitHub Releases](https://github.com/zztkm/winzsh/releases) で使いたいバージョンを選びます。「Pre-release」は開発版です。
2. **Assets** から `winzsh-windows-x64.zip` をダウンロードし、好きなフォルダーに展開します。
3. 展開した `winzsh.exe` があるフォルダーで PowerShell を開き、`.\winzsh.exe` を実行します。作業ディレクトリと `>` が表示されたら、winzsh にコマンドを入力できます。

Windows Terminal のプロファイルに登録する場合は、「コマンド ライン」に展開した `winzsh.exe` の絶対パスを指定してください。

## 配布版を更新する

展開先のフォルダーで PowerShell を開き、次のコマンドを実行します。`--check` は候補のバージョンを表示するだけで、ZIP のダウンロードやファイルの変更は行いません。

```powershell
.\winzsh.exe self update --check
.\winzsh.exe self update
.\winzsh.exe --version
```

公式の GitHub Releases のうち、正式版を使っている場合は正式版のみ、開発版なら開発版も含めて、今より新しいバージョンを選びます。更新にはインターネット接続と展開先への書き込み権限が必要です。

更新するのはコマンドで指定した実行ファイルだけです。ZIP の SHA-256 と中の実行ファイルのバージョンを確認してから差し替えます。すでに開いている winzsh はそのまま使え、新しいバージョンは次回の起動から使われます。

以前の実行ファイルは同じフォルダーに `.bak` として保存されます（パスは更新時に表示されます）。戻すには winzsh をすべて終了してから、新しい実行ファイルを別名に移し、バックアップを元の名前に戻してください。バックアップが不要になったら削除できます。

## 次に読む

- [コマンドと構文](commands.html) — コマンドの探し方、変数の展開、パイプとリダイレクト。
- [対話操作と設定](interactive.html) — Tab 補完や履歴の使い方と、`.winzshrc` による設定。
- [ソースからビルドする](build.html) — 配布版ではなく、ソースを変更して試したい場合。
