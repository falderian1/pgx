#compdef pgx
# zsh completion for pgx

_arguments \
    '(-c -f)'{-c}'[run one command and exit]:sql:' \
    '(-c -f)'{-f}'[run a SQL script and exit]:file:_files' \
    '(--read-only)'--read-only'[reject writes]' \
    '1:connection url:_documents' \
    '*::argument:->args'

case $state in
    args)
        _arguments \
            '(-c -f)'{-c}'[run one command and exit]:sql:' \
            '(-c -f)'{-f}'[run a SQL script and exit]:file:_files' \
            '(--read-only)'--read-only'[reject writes]'
        ;;
esac