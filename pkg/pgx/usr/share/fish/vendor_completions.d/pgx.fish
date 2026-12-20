# fish completion for pgx
complete -c pgx -f
complete -c pgx -s c -d 'Run one command and exit' -r
complete -c pgx -s f -d 'Run a SQL script and exit' -r -F
complete -c pgx -l read-only -d 'Reject writes'