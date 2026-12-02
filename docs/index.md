---
title: はじめに
post_slug: index
og_image: og/index.png
description: winzsh の特徴と、Windows 11 x64 で GitHub Releases の配布版を起動し、最初のコマンドを試す手順。
---

# はじめての winzsh

winzsh は、Windows のパスとコマンドを bash や zsh に似た操作感で使える、Windows 11 x64 向けの対話シェルです。WSL や MSYS は必要ありません。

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

bash や zsh と同じスクリプトが動くわけではありません。たとえば `*.txt` のようなワイルドカードは展開しません。

## 1. GitHub Releases からインストールする

1. [winzsh の GitHub Releases](https://github.com/zztkm/winzsh/releases) で使いたいバージョンを選びます。「Pre-release」は開発版です。
2. **Assets** から `winzsh-windows-x64.zip` をダウンロードし、好きなフォルダーに展開します。
3. 展開した `winzsh.exe` があるフォルダーで PowerShell を開き、`.\winzsh.exe` を実行します。作業ディレクトリと `>` が表示されたら、winzsh にコマンドを入力できます。

Windows Terminal のプロファイルに登録する場合は、「コマンド ライン」に展開した `winzsh.exe` の絶対パスを指定してください。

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

## AI に手順を聞くときは

次の文をコピーして使えます。

```text
Windows 11 x64 で winzsh を使いたいです。
https://github.com/zztkm/winzsh/releases の winzsh-windows-x64.zip を使って、
ダウンロードから展開、起動、バージョン確認まで案内してください。
PowerShell で入力するコマンドと、起動後に winzsh で入力するコマンドを分けてください。
```

## 次に読む

- [コマンドと構文](commands.html) — コマンドの探し方、変数の展開、パイプとリダイレクト。
- [対話操作と設定](interactive.html) — Tab 補完や履歴の使い方と、`.winzshrc` による設定。
- [ソースからビルドする](build.html) — 配布版ではなく、ソースを変更して試したい場合。
