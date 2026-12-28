#!/bin/sh
set -eu
umask 077
export LC_ALL=C PATH=/usr/bin:/bin
unset CDPATH
for tool in uname id stat sha256sum mktemp flock head mv timeout chmod cat rm rmdir; do
    command -v "$tool" >/dev/null || exit 1
done
[ "$(uname -s)" = Linux ]
uid=$(id -u)
[ "$uid" != 0 ]
case "$HOME" in /*) ;; *) exit 1 ;; esac
cd "$HOME"
[ "$(pwd -P)" = "$HOME" ]
case "$(stat -c %u:%a .)" in "$uid":700|"$uid":750|"$uid":755) ;; *) exit 1 ;; esac
printf 'R%s\n' "$(uname -m)"
IFS= read -r root
IFS=' ' read -r size digest
case "$size" in ''|*[!0-9]*) exit 1 ;; esac
[ "$size" -ge 64 ] && [ "$size" -le 16777216 ] || exit 1
case "$digest" in ''|*[!a-f0-9]*) exit 1 ;; esac
[ "${#digest}" = 64 ]
dir=.melete-preview-v3
case "$root" in
    "$HOME"/.*) exit 1 ;;
    "$HOME"/*) ;;
    *) exit 1 ;;
esac
[ "$(cd "$root" && pwd -P)" = "$root" ]
case "$(stat -c %u:%a "$root")" in "$uid":700|"$uid":750|"$uid":755) ;; *) exit 1 ;; esac
hash=$(printf %s "$root" | sha256sum)
pin="MSBA3 ${hash%% *}"
exec 9<.
flock -w 10 9
regular() {
    [ ! -L "$1" ] && [ -f "$1" ] && [ "$(stat -c %u:%h:%a "$1")" = "$uid:1:$2" ]
}
matches() {
    actual=$(sha256sum "$1") || return 1
    [ "${actual%% *}" = "$digest" ]
}
[ ! -L "$dir" ]
if [ -e "$dir" ]; then
    [ -d "$dir" ] && [ "$(stat -c %u:%a "$dir")" = "$uid:700" ] || exit 1
    regular "$dir/owner" 600
    [ "$(stat -c %s "$dir/owner")" = 70 ]
    [ "$(cat "$dir/owner")" = "$pin" ]
    regular "$dir/agent" 700
    if matches "$dir/agent"; then
        printf K
        exit 0
    fi
fi
stage=$(mktemp -d .melete-upload.XXXXXXXX)
cleanup() {
    if [ -n "$stage" ]; then
        rm -f "$stage/agent" "$stage/owner"
        rmdir "$stage"
    fi
}
trap cleanup EXIT
trap 'exit 1' HUP INT TERM
printf S
head -c "$size" >"$stage/agent"
[ "$(stat -c %s "$stage/agent")" = "$size" ]
matches "$stage/agent"
chmod 700 "$stage/agent"
[ "$(timeout 5 "$stage/agent" --check </dev/null 2>/dev/null)" = MSBA3 ]
printf V
IFS= read -r confirm
[ "$confirm" = commit ]
if [ -d "$dir" ]; then
    mv -fT "$stage/agent" "$dir/agent"
else
    printf %s "$pin" >"$stage/owner"
    mv -T "$stage" "$dir"
    stage=
fi
printf K
