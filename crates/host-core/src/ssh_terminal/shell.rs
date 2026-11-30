use super::types::{Result, TerminalError};

const INIT: &str = include_str!("shell-init.sh");
// Restricted, session-only files follow the documented Bash/Zsh startup interfaces.
const LAUNCH: &str = r#"
umask 077
src=$1 token=$2 parent=$3 kind=$4 dir=$5
if [ -z "$kind" ]; then kind=${SHELL##*/}; fi
case "$kind" in bash|zsh) ;; *) printf '\033]777;AIE;%s;failed.%s;%s;1;failed;\007' "$token" "$$" "$parent"; command "${SHELL:-/bin/sh}" -i; exit $?;; esac
tmp=$(mktemp -d "${TMPDIR:-/tmp}/aie-shell.XXXXXXXX") || exit 78
trap 'rm -rf "$tmp"' EXIT HUP TERM
export AIE_INIT="$src" AIE_TOKEN="$token" AIE_PARENT="$parent"
if [ -n "$dir" ]; then cd "$dir" || exit 78; fi
if [ "$kind" = bash ]; then
  printf '%s\n' 'if [ -z "$AIE_PARENT" ]; then' '[ ! -f /etc/profile ] || . /etc/profile' 'aie_profile_found=no; for f in "$HOME/.bash_profile" "$HOME/.bash_login" "$HOME/.profile"; do if [ -f "$f" ]; then . "$f"; aie_profile_found=yes; break; fi; done' 'if [ "$aie_profile_found" = no ] && [ -f "$HOME/.bashrc" ]; then . "$HOME/.bashrc"; fi; unset aie_profile_found' 'else' '[ ! -f "$HOME/.bashrc" ] || . "$HOME/.bashrc"' 'fi' 'eval "$AIE_INIT"' '[ "$?" -eq 0 ] || printf "\033]777;AIE;%s;failed.%s;%s;1;failed;\007" "$AIE_TOKEN" "$$" "$AIE_PARENT"' > "$tmp/bashrc"
  command bash --rcfile "$tmp/bashrc" -i
else
  export AIE_OLD_ZDOTDIR="${ZDOTDIR:-$HOME}" AIE_TMP="$tmp" ZDOTDIR="$tmp"
  printf '%s\n' '[ ! -f "$AIE_OLD_ZDOTDIR/.zshenv" ] || . "$AIE_OLD_ZDOTDIR/.zshenv"' '[ "$ZDOTDIR" = "$AIE_TMP" ] || AIE_OLD_ZDOTDIR="${ZDOTDIR:-$HOME}"' 'ZDOTDIR="$AIE_TMP"' > "$tmp/.zshenv"
  printf '%s\n' '[ ! -f "$AIE_OLD_ZDOTDIR/.zprofile" ] || . "$AIE_OLD_ZDOTDIR/.zprofile"' 'ZDOTDIR="$AIE_TMP"' > "$tmp/.zprofile"
  printf '%s\n' '[ ! -f "$AIE_OLD_ZDOTDIR/.zshrc" ] || . "$AIE_OLD_ZDOTDIR/.zshrc"' 'if [[ ! -o login ]]; then ZDOTDIR="$AIE_OLD_ZDOTDIR"; unset AIE_OLD_ZDOTDIR AIE_TMP; eval "$AIE_INIT"; [ "$?" -eq 0 ] || printf "\033]777;AIE;%s;failed.%s;%s;1;failed;\007" "$AIE_TOKEN" "$$" "$AIE_PARENT"; else ZDOTDIR="$AIE_TMP"; fi' > "$tmp/.zshrc"
  printf '%s\n' '[ ! -f "$AIE_OLD_ZDOTDIR/.zlogin" ] || . "$AIE_OLD_ZDOTDIR/.zlogin"' 'ZDOTDIR="$AIE_OLD_ZDOTDIR"; unset AIE_OLD_ZDOTDIR AIE_TMP; eval "$AIE_INIT"' '[ "$?" -eq 0 ] || printf "\033]777;AIE;%s;failed.%s;%s;1;failed;\007" "$AIE_TOKEN" "$$" "$AIE_PARENT"' > "$tmp/.zlogin"
  if [ -z "$parent" ]; then command zsh -il; else command zsh -i; fi
fi
"#;

pub fn quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', "'\\''"))
}

pub fn init_source() -> String {
    INIT.replace("__AIE_LAUNCHER__", &quote(LAUNCH))
}

pub fn launch(token: &str, parent: &str, kind: &str, directory: &str) -> String {
    format!(
        "sh -c {} aie {} {} {} {} {}",
        quote(LAUNCH),
        quote(&init_source()),
        quote(token),
        quote(parent),
        quote(kind),
        quote(directory)
    )
}

/// A short, single-line bootstrap runs only after explicit current-Shell confirmation.
pub fn attach(token: &str) -> String {
    format!("AIE_TOKEN={} AIE_PARENT=''; __aie_stty=$(command stty -g) && command stty -icanon -echo && {{ printf '\\033]777;AIE;%s;bootstrap;;1;init;\\007' \"$AIE_TOKEN\"; IFS= read -r AIE_INIT; command stty \"$__aie_stty\"; AIE_INIT=$(printf '%b' \"$(printf '%s' \"$AIE_INIT\" | command sed 's/../\\\\x&/g')\"); eval \"$AIE_INIT\" || printf '\\033]777;AIE;%s;bootstrap;;2;failed;\\007' \"$AIE_TOKEN\"; }}; unset __aie_stty\r", quote(token))
}

pub fn bootstrap_payload() -> String {
    format!("{}\n", hex::encode(init_source()))
}

/// Provider tool-call ids are opaque: Anthropic sends `toolu_...`, OpenAI-style
/// gateways send `call_...`, and others use `:`, `.` or `/`. The id is only ever
/// shell-quoted and echoed back, so the safe requirement is "non-empty, bounded,
/// printable, no whitespace" - not an alphanumeric-only alphabet that silently
/// rejects legitimate calls.
fn valid_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 128 && !id.chars().any(|ch| ch.is_control() || ch.is_whitespace())
}

pub fn command(id: &str, command: &str) -> Result<String> {
    if command.is_empty() || command.len() > 24_000 {
        return Err(TerminalError::new(
            "INVALID_PARAMS",
            "Command must be non-empty and within 24000 bytes",
        ));
    }
    if command
        .chars()
        .any(|ch| ch.is_control() && ch != '\n' && ch != '\t')
    {
        return Err(TerminalError::new(
            "INVALID_PARAMS",
            "Command must be bounded text without terminal control characters",
        ));
    }
    if !valid_id(id) {
        return Err(TerminalError::new(
            "INVALID_PARAMS",
            "Tool call id must be non-empty, at most 128 printable characters, without whitespace",
        ));
    }
    // The caller appends the line terminator; a newline here would submit twice.
    Ok(format!("__aie_run {} {}", quote(id), hex::encode(command)))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn quotes_do_not_create_extra_shell_arguments() {
        assert_eq!(quote("a'b"), "'a'\\''b'");
        assert!(command("id", "echo \u{1b}[A").is_err());
        assert!(!command("id", "echo ok").unwrap().contains('\n'));
        assert!(!attach("token").contains('\n'));
    }

    #[test]
    fn opaque_provider_tool_call_ids_are_accepted() {
        // Anthropic and OpenAI-style gateways both use separators the old
        // alphanumeric-only rule rejected, which refused every real call.
        for id in [
            "toolu_f6366167798642f09735819c",
            "call_abc123",
            "toolu_01XYZ-9",
            "openai.call:1",
        ] {
            assert!(command(id, "printf ok").is_ok(), "{id}");
        }
        for id in ["", "has space", "line\nbreak", &"x".repeat(129)] {
            assert!(command(id, "printf ok").is_err(), "{id:?}");
        }
        // The escaped id cannot break out of its quoting.
        assert!(command("a'b", "printf ok").is_ok());
    }
}
