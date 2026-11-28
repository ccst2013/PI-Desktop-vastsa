# Session-only Bash/Zsh integration. Never source this in a menu or a TUI.
__aie_reject() { printf '\033]777;AIE;%s;failed.%s;%s;1;failed;\007' "$AIE_TOKEN" "$$" "${AIE_PARENT-}"; }
if [ -z "${BASH_VERSION-}${ZSH_VERSION-}" ]; then __aie_reject; return 78; fi
if [ -n "${__aie_frame-}" ] && [ "${__aie_pid-}" = "$$" ]; then
  __aie_token=$AIE_TOKEN __aie_parent= __aie_seq=0
  unset AIE_INIT AIE_TOKEN AIE_PARENT
  return 0
fi
# Existing entry functions or a DEBUG trap are a configuration conflict, not permission to overwrite.
if ! command -v od >/dev/null || ! command -v sed >/dev/null || ! command -v id >/dev/null; then __aie_reject; return 78; fi
for __aie_name in ssh docker bash zsh exit; do
  if alias "$__aie_name" >/dev/null 2>&1; then printf '\nAIE: Shell entry alias conflict\n'; __aie_reject; return 78; fi
  if [ -n "${BASH_VERSION-}" ]; then
    if declare -F "$__aie_name" >/dev/null; then printf '\nAIE: Shell entry function conflict\n'; __aie_reject; return 78; fi
  else
    if (( $+functions[$__aie_name] )); then printf '\nAIE: Shell entry function conflict\n'; __aie_reject; return 78; fi
  fi
done
if [ -n "${BASH_VERSION-}" ]; then
  if [ -n "$(trap -p DEBUG)$(trap -p EXIT)" ]; then printf '\nAIE: Shell hook conflict\n'; __aie_reject; return 78; fi
else
  if (( $+functions[TRAPEXIT] )); then printf '\nAIE: Shell exit hook conflict\n'; __aie_reject; return 78; fi
fi
__aie_source=$AIE_INIT
__aie_token=$AIE_TOKEN
__aie_parent=${AIE_PARENT-}
__aie_pid=$$
__aie_frame="$$.${RANDOM-0}"
__aie_seq=0
__aie_command=
__aie_debug_seen=1
unset AIE_INIT AIE_TOKEN AIE_PARENT
__aie_launcher=__AIE_LAUNCHER__
__aie_hex() { printf '%s' "$1" | command od -An -v -tx1 | command tr -d ' \n'; }
__aie_emit() {
  __aie_seq=$((__aie_seq + 1))
  printf '\033]777;AIE;%s;%s;%s;%s;%s;%s\007' "$__aie_token" "$__aie_frame" "$__aie_parent" "$__aie_seq" "$1" "${2-}"
}
__aie_busy() { __aie_debug_seen=1; case "${1-}" in exec|exec\ *) __aie_emit opaque;; *) __aie_emit busy;; esac; }
__aie_ready() {
  local __aie_last=$? __aie_kind=bash
  if [ -n "${BASH_VERSION-}" ]; then
    case "${PROMPT_COMMAND[*]-}" in *__aie_ready*) ;; *) __aie_emit failed; return 78;; esac
    if [ "$__aie_debug_seen" -ne 1 ]; then __aie_emit failed; return 78; fi
    __aie_debug_seen=0
  else
    __aie_kind=zsh
    if (( ! ${precmd_functions[(Ie)__aie_ready]} || ! ${preexec_functions[(Ie)__aie_busy]} )); then __aie_emit failed; return 78; fi
  fi
  __aie_emit ready "$(__aie_hex "${HOSTNAME:-$(command hostname)}");$(__aie_hex "$(command id -un)");$__aie_kind;$(__aie_hex "$PWD")"
  return "$__aie_last"
}
__aie_run() {
  local __aie_id=$1 __aie_text __aie_rc
  __aie_text=$(printf '%s' "$2" | command sed 's/../\\x&/g')
  __aie_text=$(printf '%b' "$__aie_text")
  __aie_command=$__aie_id
  __aie_emit start "$__aie_id"
  eval "$__aie_text"
  __aie_rc=$?
  __aie_emit done "$__aie_id;$__aie_rc"
  __aie_command=
  return "$__aie_rc"
}
__aie_launch_child() {
  __aie_emit enter
  command sh -c "$__aie_launcher" aie "$__aie_source" "$__aie_token" "$__aie_frame" "$1" ""
  local __aie_status=$?
  __aie_emit return
  return "$__aie_status"
}
__aie_quote() { printf "'%s'" "$(printf '%s' "$1" | command sed "s/'/'\\\\''/g")"; }
# Only documented interactive forms receive integration. Opaque options remain manual.
ssh() {
  local -a __aie_original=("$@") __aie_args=()
  local __aie_host= __aie_ok=1
  while [ "$#" -gt 0 ]; do
    case "$1" in
      -p|-l|-i|-J|-F) [ "$#" -ge 2 ] || { __aie_ok=0; break; }; __aie_args+=("$1" "$2"); shift 2 ;;
      -t|-tt|-v|-vv|-vvv) __aie_args+=("$1"); shift ;;
      -*) __aie_ok=0; break ;;
      *) __aie_host=$1; shift; [ "$#" -eq 0 ] || __aie_ok=0; break ;;
    esac
  done
  if [ "$__aie_ok" -eq 0 ] || [ -z "$__aie_host" ]; then
    __aie_emit opaque
    command ssh "${__aie_original[@]}"
    local __aie_status=$?
    __aie_emit return
    return "$__aie_status"
  fi
  local __aie_remote
  __aie_remote="sh -c $(__aie_quote "$__aie_launcher") aie $(__aie_quote "$__aie_source") $(__aie_quote "$__aie_token") $(__aie_quote "$__aie_frame") '' ''"
  __aie_emit enter
  command ssh -tt -o EscapeChar=none -o PermitLocalCommand=no -o ClearAllForwardings=yes "${__aie_args[@]}" "$__aie_host" "$__aie_remote"
  local __aie_status=$?
  __aie_emit return
  return "$__aie_status"
}
docker() {
  local -a __aie_original=("$@") __aie_options=()
  local __aie_container= __aie_kind= __aie_it=0
  if [ "${1-}" != exec ]; then __aie_emit opaque; command docker "$@"; return $?; fi
  shift
  while [ "$#" -gt 0 ]; do
    case "$1" in
      -it|-ti) __aie_it=1; __aie_options+=("$1"); shift ;;
      -u|--user|-w|--workdir) [ "$#" -ge 2 ] || break; __aie_options+=("$1" "$2"); shift 2 ;;
      -*) break ;;
      *) __aie_container=$1; shift; __aie_kind=${1-}; [ "$#" -gt 0 ] && shift; break ;;
    esac
  done
  if [ "$__aie_it" -eq 1 ] && [ -n "$__aie_container" ] && [ "$#" -eq 0 ] && { [ "$__aie_kind" = bash ] || [ "$__aie_kind" = zsh ]; }; then
    __aie_emit enter
    command docker exec "${__aie_options[@]}" "$__aie_container" sh -c "$__aie_launcher" aie "$__aie_source" "$__aie_token" "$__aie_frame" "$__aie_kind" ""
    local __aie_status=$?
    __aie_emit return
    return "$__aie_status"
  else
    __aie_emit opaque
    command docker "${__aie_original[@]}"
    local __aie_status=$?
    __aie_emit return
    return "$__aie_status"
  fi
}
bash() { local __aie_status; if [ "$#" -eq 0 ] || { [ "$#" -eq 1 ] && [ "$1" = -i ]; }; then __aie_launch_child bash; else __aie_emit opaque; command bash "$@"; __aie_status=$?; __aie_emit return; return "$__aie_status"; fi; }
zsh() { local __aie_status; if [ "$#" -eq 0 ] || { [ "$#" -eq 1 ] && [ "$1" = -i ]; }; then __aie_launch_child zsh; else __aie_emit opaque; command zsh "$@"; __aie_status=$?; __aie_emit return; return "$__aie_status"; fi; }
exit() { builtin exit "$@"; }
if [ -n "${BASH_VERSION-}" ]; then
  if declare -p PROMPT_COMMAND 2>/dev/null | command grep -q 'declare -a'; then
    PROMPT_COMMAND+=(__aie_ready)
  else
    PROMPT_COMMAND="${PROMPT_COMMAND:+$PROMPT_COMMAND; }__aie_ready"
  fi
  trap 'case "$BASH_COMMAND" in trap\ *) ;; *) __aie_debug_seen=1;; esac; case "$BASH_COMMAND" in __aie_*|trap\ *) ;; exec|exec\ *) __aie_emit opaque;; *) __aie_busy ;; esac' DEBUG
  trap '__aie_emit leave' EXIT
else
  typeset -ga precmd_functions preexec_functions
  precmd_functions+=(__aie_ready)
  preexec_functions+=(__aie_busy)
  TRAPEXIT() { __aie_emit leave; }
fi
