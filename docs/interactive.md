---
title: Interactive use and configuration
post_slug: interactive
og_image: og/docs.png
description: Use keyboard shortcuts, history, and completion, and configure aliases and prompts with .winzshrc.
---

# Interactive use and configuration

winzsh starts in interactive mode when both standard input and output are connected to a console. You can recall commands from the current session's history.

## Keyboard shortcuts

| Key | Action |
| --- | --- |
| ← / →, Home / End | Move the cursor within the input line. |
| ↑ / ↓ | Recall the previous or next history entry. |
| Ctrl+R | Search this session's history. Press again for an older match. |
| Tab | Complete a command name or path. If several candidates match, fill in only their shared prefix; press Tab again to list the matches. |
| Ctrl+C | Cancel the line you're editing. When an external command is running, Windows handles the console event; winzsh returns to the prompt when the command exits. |
| Ctrl+D or Ctrl+Z | Exit the shell when pressed on an empty line. |

If `project-local` and `project-logs` both match `pro`, Tab fills in `project-lo`. Press Tab again to show the matches below the current input, without starting a new prompt or changing the input or cursor. Directory names end with a path separator. If the list is too long to fit, it ends with `...` when there is room. Further Tab presses leave it in place. The list disappears when you resume editing, submit the line, or cancel it. Type another character to narrow the matches, then press Tab again to complete.

## Search command history

To find a command you've already entered in this session, press Ctrl+R and type a query. The search ignores case and matches characters in order, even if they aren't next to each other. For example, `ctlat` can find `cargo test --locked --all-targets`. The newest match appears first; press Ctrl+R again for an older one.

Press Enter to run the displayed command, or Tab to bring it into the input line without running it. If there is no match, Enter does nothing. Press Esc to return to the line and cursor position you had before searching, or Ctrl+C to discard the line.

## Save your settings for future sessions

Try `alias ll='ls'` at the prompt, then save it in `%USERPROFILE%\.winzshrc` as shown below. The next time you start an interactive session, `ll` will list files.

```text
# %USERPROFILE%\.winzshrc
alias ll='ls'
export EDITOR=notepad.exe
```

winzsh reads the startup file only if `USERPROFILE` is an absolute path. It does not fall back to a `.winzshrc` in the working directory. To start without loading your settings, use `winzsh --no-rc`.

## Bind a key to a function

With `ghq` and `fzf` on `PATH`, add this to `.winzshrc` to jump to one of your local repositories with Ctrl+]:

```text
pick_repo() {
    cd "$(ghq list --full-path | fzf --no-multi)"
}
bindkey 'Ctrl+]' pick_repo
```

Start a new session or run `source "$USERPROFILE\.winzshrc"` to load the settings. Press Ctrl+] to open the picker, then Enter to move to the selected directory in winzsh. Esc cancels without changing directories. `--full-path` works with multiple ghq roots, and `cd` receives the selection as a single argument even when it contains spaces. You can also run `pick_repo` at the prompt.

`bindkey` takes `Ctrl+]` or an available Ctrl+letter shortcut and the name of a function already defined. The function runs in the current shell. When it returns, winzsh restores the line and cursor you were editing, and the shortcut itself doesn't add a history entry.

## Customize the prompt

The default prompt shows the working directory. Your home directory (the nonempty value of `$HOME`, or `%USERPROFILE%` otherwise) appears as `~` in the prompt, but `pwd` still prints the full path.

Long paths and custom prompts wrap to fit the terminal. If the prompt fills the line, you can type at the start of the next line. Visual line breaks are not part of the command or its history entry.

The default prompt shows the working directory in Soft Teal and the trailing `>` in Amber. It does not change the background or command output colors. To turn off the default colors, add this line to `.winzshrc`:

```text
export NO_COLOR=1
```

To show fixed text instead of the working directory, set `PROMPT`. A trailing space helps separate the prompt from the command you type.

```text
export PROMPT="winzsh> "
```

`PROMPT` also accepts ANSI SGR styling. For example, `export PROMPT='\e[1;32mwinzsh> \e[0m'` explicitly sets bold green. `NO_COLOR` does not affect this styling. The shell does not apply control sequences other than SGR.

### Show the current directory or Git branch with zprompt.exe

To use `zprompt.exe` from your `PATH`, add this line to `.winzshrc`:

```text
export PROMPT_COMMAND=zprompt.exe
```

winzsh searches only absolute directories in `PATH` when you specify a name. To pin the location, use an absolute path such as `export PROMPT_COMMAND="${USERPROFILE}\.bin\zprompt.exe"`. The value identifies one executable, not a shell command line.

winzsh runs the executable with no arguments for each new input line, so specify a file you trust. It displays the UTF-8 standard output with trailing newlines removed. It falls back to the fixed `PROMPT` or the default prompt if the program fails, produces no output, takes more than one second after launch, writes more than 16 KiB, or leaves a descendant holding the output pipe open. winzsh also terminates any remaining descendants, so don't use the prompt to launch background services. To turn off the dynamic prompt for the current session, run `unset PROMPT_COMMAND`.
