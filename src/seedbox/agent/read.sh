#!/bin/sh
set -eu
export LC_ALL=C PATH=/usr/bin:/bin
unset CDPATH
cd "$HOME/.melete-preview-v3"
[ "$(pwd -P)" = "$HOME/.melete-preview-v3" ]
uid=$(id -u)
[ "$uid" != 0 ]
[ "$(stat -c %u:%a .)" = "$uid:700" ]
[ ! -L agent ] && [ -f agent ] && [ "$(stat -c %u:%h:%a agent)" = "$uid:1:700" ] || exit 1
IFS= read -r digest
exec 8<agent
actual=$(sha256sum <&8)
[ "${actual%% *}" = "$digest" ]
exec /proc/self/fd/8 --stdio
