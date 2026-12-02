---
title: 対話操作と設定
post_slug: interactive
og_image: og/interactive.png
description: winzsh のキー操作と履歴・補完の使い方、.winzshrc でのエイリアスやプロンプトの設定方法。
---

# 対話操作と設定

標準入力と標準出力の両方がコンソールなら、winzsh は対話モードで起動します。入力したコマンドは、そのセッションの履歴から呼び戻せます。

## キーボードで操作する

| キー | 動作 |
| --- | --- |
| ← / →、Home / End | 入力行の中でカーソルを移動 |
| ↑ / ↓ | 前後の履歴を呼び出す |
| Tab | コマンド名またはパスを補完。複数候補があれば繰り返し押して切り替える |
| Ctrl+C | 編集中の行を取り消す。外部コマンドの実行中は Windows のコンソールイベントに任せ、コマンド終了後にプロンプトへ戻る |
| Ctrl+D または Ctrl+Z | 空行で押すとシェルを終了 |

## 設定を次回も使う

たとえば `alias ll='ls'` をプロンプトで試してから、`%USERPROFILE%\.winzshrc` に次のように保存します。次の対話起動から `ll` でファイル一覧を表示できます。

```text
# %USERPROFILE%\.winzshrc
alias ll='ls'
export EDITOR=notepad.exe
```

`USERPROFILE` が絶対パスでなければ起動設定を読み込みません。作業ディレクトリの `.winzshrc` を代わりに読むことはありません。設定を一時的に使わずに起動するには `winzsh --no-rc` を使います。

## プロンプトを変える

既定のプロンプトは作業ディレクトリを表示します。ホーム（空でない `$HOME`、なければ `%USERPROFILE%`）は `~` に省略されますが、`pwd` の出力はフルパスのままです。

作業ディレクトリは Soft Teal、末尾の `>` は Amber で表示されます。背景やコマンド出力の色は変わりません。既定の色を無効にしたい場合は、`.winzshrc` に次の行を追加します。

```text
export NO_COLOR=1
```

現在地の代わりに固定の文字列を表示するには、`PROMPT` を設定します。末尾の空白を含めると、入力するコマンドと区別しやすくなります。

```text
export PROMPT="winzsh> "
```

`PROMPT` には ANSI SGR による装飾も指定できます。たとえば `export PROMPT='\e[1;32mwinzsh> \e[0m'` は太字の緑を明示します。この装飾は `NO_COLOR` の対象外です。SGR 以外の制御シーケンスは実行しません。

### zprompt.exe で現在地や Git ブランチを表示する

`PATH` 上の `zprompt.exe` を使う場合は、`.winzshrc` に次の行を追加します。

```text
export PROMPT_COMMAND=zprompt.exe
```

名前での検索は `PATH` の絶対ディレクトリだけが対象です。場所を固定するには `export PROMPT_COMMAND="${USERPROFILE}\.bin\zprompt.exe"` のように絶対パスを指定します。値はシェルのコマンド列ではなく、一つの呼び出し先です。

新しい入力行ごとに指定した exe を引数なしで実行するので、信頼できるファイルを指定してください。UTF-8 の標準出力から末尾の改行だけを除いて表示します。失敗・空出力に加え、起動後 1 秒以内に処理が完了しない場合、出力が 16 KiB を超える場合、子孫が出力パイプを開いたままの場合も、固定の `PROMPT` または既定の表示に戻ります。残った子孫も終了するので、常駐プログラムの起動には使わないでください。今のセッションだけ無効にするには `unset PROMPT_COMMAND` を実行します。
