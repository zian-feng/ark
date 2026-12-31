pub fn script() -> &'static str {
    r#"# Ark session auto-save hooks
autoload -Uz add-zsh-hook
typeset -g _ARK_NEXT_CHECK=0

ark_preexec() {
  [[ -o interactive ]] || return 0
  local -a words
  words=("${(@Q)${(z)1}}")
  local provider="${words[1]:t}"
  case "$provider" in
    codex|claude|agy) ;;
    *) return 0 ;;
  esac
  local word
  for word in "${words[@]:1}"; do
    if [[ "$provider" == agy ]]; then
      case "$word" in
        --prompt|--prompt=*|--print=*|-p=*|--hub|--remote-agent|--conversation|--resume|-r|-c|--continue|acp|agent|agents|agentview|changelog|conversations|help|install|mic-serve|models|plugin|plugins|remote-control|server|usage) return 0 ;;
      esac
    fi
    case "$word" in
      exec|e|-p|--print|--help|-h|--version|-V|login|logout|mcp|completion|update|doctor|';'|'&&'|'||'|'|'|'&'|'>'|'<') return 0 ;;
    esac
  done
  command ark _hook pre --provider "$provider" --cwd "$PWD" --pid "$$"
  _ARK_NEXT_CHECK=0
  return 0
}

ark_precmd() {
  [[ -o interactive && -f "$HOME/.ark/pending/$$.json" ]] || return 0
  (( SECONDS >= _ARK_NEXT_CHECK )) || return 0
  command ark _hook post --pid "$$"
  _ARK_NEXT_CHECK=$(( SECONDS + 2 ))
  return 0
}

_ark_aliases() {
  reply=("${(@f)$(command ark _complete aliases 2>/dev/null)}")
}

_ark_unaliased_session_ids() {
  reply=("${(@f)$(command ark _complete session-ids 2>/dev/null)}")
}

_ark_complete_sessions() {
  local -a aliases session_ids
  _ark_aliases
  aliases=("${reply[@]}")
  _ark_unaliased_session_ids
  session_ids=("${reply[@]}")

  if (( $#aliases )); then
    # `-V` keeps the provider order: aliases first, then raw IDs. A named
    # group prevents Zsh from interleaving these entries with commands.
    compadd -V ark-sessions -X $'\n[sessions]' -a aliases
    (( $#session_ids )) && compadd -V ark-sessions -a session_ids
  elif (( $#session_ids )); then
    compadd -V ark-sessions -X $'\n[sessions]' -a session_ids
  fi
}

_ark() {
  local -a command_names command_display
  command_names=(add rm star unstar update fwd list ls auto init prune purge)
  command_display=(
    'add -- Add a provider session'
    'rm -- Remove a saved session'
    'star -- Star a saved session'
    'unstar -- Remove a session star'
    'update -- Update session metadata'
    'fwd -- Forward a session to another provider'
    'list -- List saved sessions'
    'ls -- List saved sessions'
    'auto -- Configure automatic saving'
    'init -- Print shell integration'
    'prune -- Remove inactive or missing unstarred sessions'
    'purge -- Remove all unstarred sessions'
  )

  if (( CURRENT == 2 )); then
    # `-d` replaces a candidate with its display text, so include the command
    # itself in each label. `-V` keeps this group separate from sessions.
    compadd -V ark-commands -X '[commands]' -d command_display -a command_names
    _ark_complete_sessions
    return
  fi

  case "$words[2]" in
    rm|star|unstar|update|fwd)
      if (( CURRENT == 3 )); then
        _ark_complete_sessions
      fi
      ;;
  esac
}

add-zsh-hook preexec ark_preexec
add-zsh-hook precmd ark_precmd

# `compinit` is commonly called later in .zshrc than this generated hook.
# Register immediately when possible, otherwise retry once at the first prompt.
_ark_register_completion() {
  (( $+functions[compdef] )) || return 0
  compdef _ark ark
  add-zsh-hook -d precmd _ark_register_completion
  return 0
}

if (( $+functions[compdef] )); then
  _ark_register_completion
else
  add-zsh-hook precmd _ark_register_completion
fi
"#
}
