#!/bin/sh
# Sunbird updates a plugin only when its version is newer than the installed
# one, so a plugin that changed since the last release must bump `version`.
set -eu
base=${1:-$(git describe --tags --abbrev=0 --match 'v*' HEAD^)}
version() { git show "$1:$2/src/lib.rs" 2>/dev/null | sed -n 's/^ *version: *"\([^"]*\)".*/\1/p' | head -n 1; }
failed=
for lib in */src/lib.rs; do
   plugin=${lib%%/*}
   git diff --quiet "$base" HEAD -- "$plugin" ':(exclude)*.md' && continue
   old=$(version "$base" "$plugin")
   [ -n "$old" ] || continue
   new=$(version HEAD "$plugin")
   if [ "$old" = "$new" ]; then
      echo "$plugin changed since $base but is still version $old" >&2
      failed=1
   fi
done
[ -z "$failed" ]
