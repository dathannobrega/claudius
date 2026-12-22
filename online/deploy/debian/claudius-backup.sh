#!/bin/sh
# A copy of the empire and of the key of the server. The cities are not stopped. Copies are kept for 14 days
set -eu
umask 077
to=/var/backups/claudius
mkdir -p "$to"
now=$(date +%Y%m%d-%H%M%S)
runuser -u claudius -- pg_dump -Fc claudius > "$to/empire-$now.dump.new"
pg_restore --list "$to/empire-$now.dump.new" > /dev/null
mv "$to/empire-$now.dump.new" "$to/empire-$now.dump"
tar -C /var/lib -czf "$to/data-$now.tar.gz" claudius
find "$to" -type f -mtime +14 -delete
