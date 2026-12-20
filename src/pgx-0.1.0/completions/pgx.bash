# bash completion for pgx
_pgx() {
    local cur prev
    COMPREPLY=()
    cur="${COMP_WORDS[COMP_CWORD]}"
    prev="${COMP_WORDS[COMP_CWORD-1]}"

    case "$prev" in
        -c|-f)
            return 0
            ;;
    esac

    case "$cur" in
        -*)
            COMPREPLY=( $(compgen -W "--read-only -c -f" -- "$cur") )
            ;;
        *)
            # Suggest postgres URLs already typed and common flags.
            COMPREPLY=( $(compgen -W "postgres:// --read-only" -- "$cur") )
            ;;
    esac
    return 0
}
complete -F _pgx pgx