//! Opt-in adapter for Bash's function-based programmable completions.
use std::{collections::BTreeSet, env, path::Path};

use super::Candidate;
use crate::{helper_process, state::Shell, syntax};

// MSYS bash has different command-line quoting rules from a native Windows
// program. Pass the editable line and words as data in the environment, never
// as part of -c. The driver itself is constant.
const DRIVER: &str = r#"
PATH=/usr/bin${PATH:+:$PATH}
source -- "$WINZSH_SCRIPT" >/dev/null || exit 1
COMP_LINE=$WINZSH_LINE
COMP_POINT=${#COMP_LINE}
COMP_TYPE=9 COMP_KEY=9
COMP_WORDBREAKS=$' \t\n'
mapfile -t COMP_WORDS <<< "$WINZSH_WORDS"
COMP_CWORD=$((${#COMP_WORDS[@]} - 1))
spec=$(complete -p -- "${COMP_WORDS[0]}") || exit 1
pattern='^complete( -o [a-z]+)* -F ([a-zA-Z0-9_.:-]+) '
[[ $spec =~ $pattern ]] || exit 1
fn=${BASH_REMATCH[2]}
declare -F -- "$fn" >/dev/null || exit 1
wz_nospace=0 wz_filenames=0
[[ $spec == *' -o nospace '* ]] && wz_nospace=1
[[ $spec == *' -o filenames '* ]] && wz_filenames=1
# Bash's builtin requires a live Readline completion. Honor the two
# per-invocation options that affect insertion in the winzsh editor.
compopt() {
    while (( $# >= 2 )); do
        case "$1:$2" in
            -o:nospace) wz_nospace=1 ;; +o:nospace) wz_nospace=0 ;;
            -o:filenames) wz_filenames=1 ;; +o:filenames) wz_filenames=0 ;;
            *) return 1 ;;
        esac
        shift 2
    done
}
COMPREPLY=()
"$fn" "${COMP_WORDS[0]}" "${COMP_WORDS[COMP_CWORD]}" "${COMP_WORDS[COMP_CWORD-1]}" >/dev/null
for reply in "${COMPREPLY[@]}"; do
    [[ -n $reply ]] || continue
    space=S
    if (( wz_filenames )) && [[ -d $reply ]]; then
        reply=${reply%/}/
        space=N
    elif (( wz_nospace )); then
        # git-completion uses -o nospace and supplies the separator itself.
        if [[ $reply == *' ' ]]; then reply=${reply% }; else space=N; fi
    fi
    # Readline would replace only the value after '='. Our edit range is
    # the whole word; keep the option when a function supplies just its value.
    cur=${COMP_WORDS[COMP_CWORD]}
    if [[ $cur == --*=* && $reply != --* ]]; then reply="${cur%%=*}=$reply"; fi
    printf '%s%s\0' "$space" "$reply"
done
"#;

pub(super) fn candidates(
    shell: &Shell,
    before: &str,
    line: &str,
    prefix: &str,
) -> Option<Vec<Candidate>> {
    let bash = Path::new(shell.get("WINZSH_COMPLETION_BASH"));
    if !bash.is_absolute() || !bash.extension()?.eq_ignore_ascii_case("exe") {
        return None;
    }

    // The editor already identified a single command segment. Use the
    // execution parser for completed words (aliases, quoting and redirects).
    let program = syntax::parse(before).ok()?;
    let command = program.first()?.1.first()?;
    let mut words = shell.arguments(&command.words).ok()?;
    let name = words[0].to_ascii_lowercase();
    let name = name.strip_suffix(".exe").unwrap_or(&name);
    if name.is_empty()
        || !name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
    {
        return None;
    }
    let script = shell.get(&format!("WINZSH_BASH_COMPLETION_{name}"));
    if !Path::new(script).is_absolute() {
        return None;
    }
    words[0] = name.to_owned();
    words.push(prefix.to_owned());
    if words.iter().any(|w| w.contains(['\n', '\r'])) {
        return None;
    }

    let mut child = shell.external(bash, &[]).ok()?;
    let path =
        env::join_paths(env::split_paths(shell.get("PATH")).filter(|p| p.is_absolute())).ok()?;
    child
        .args(["--noprofile", "--norc", "-p", "-c", DRIVER])
        .env("PATH", path)
        .env("WINZSH_SCRIPT", script.replace('\\', "/"))
        .env("WINZSH_LINE", line)
        .env("WINZSH_WORDS", words.join("\n"));
    replies(&helper_process::capture(child)?)
}

fn replies(bytes: &[u8]) -> Option<Vec<Candidate>> {
    let output = std::str::from_utf8(bytes).ok()?.strip_suffix('\0')?;
    let mut seen = BTreeSet::new();
    let mut candidates = Vec::new();
    for record in output.split('\0') {
        let (space, word) = record.split_at_checked(1)?;
        let append_space = match space {
            "S" => true,
            "N" => false,
            _ => return None,
        };
        if !word.is_empty() && !word.chars().any(char::is_control) && seen.insert(word) {
            candidates.push(Candidate {
                word: word.into(),
                append_space,
            });
        }
    }
    (!candidates.is_empty()).then_some(candidates)
}

#[cfg(test)]
mod tests;
