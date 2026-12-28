#!/bin/bash
# Run from seedbox-agent with a local build. No SSH server or credentials needed.
set -euo pipefail
binary=$1
scripts=${2:-../src/seedbox/agent}
umask 077
export HOME
HOME=$(mktemp -d)
trap 'rm -rf "$HOME"' EXIT
root="$HOME/Completed"
slot="$HOME/.melete-preview-v3"
mkdir "$root"
digest() { sha256sum "$1" | cut -d' ' -f1; }
request() {
    printf '%s\n%s %s\n' "$root" "$(stat -c %s "$1")" "$(digest "$1")"
    cat "$1"
    printf '%s\n' "$2"
}
install_agent() { sh "$scripts/install.sh" >"$HOME/messages"; }
fail() { echo 'Unexpected success'; exit 1; }
request "$binary" commit >"$HOME/in"
ln -s "$root" "$slot"
install_agent <"$HOME/in" && fail
unlink "$slot"
mkdir -m700 "$slot"
install_agent <"$HOME/in" && fail
rmdir "$slot"
chmod 777 "$root"
install_agent <"$HOME/in" && fail
chmod 700 "$root"
request "$binary" cancel | install_agent && fail
test ! -e "$slot"
install_agent <"$HOME/in"
test "$(digest "$slot/agent")" = "$(digest "$binary")"
install_agent <"$HOME/in"
test "$(cat "$HOME/messages")" = "R$(uname -m)
K"
echo 'First install, cancellation, repeat and foreign folder guards passed'
cp "$binary" "$HOME/next"
printf 'another build' >>"$HOME/next"
request "$HOME/next" cancel | install_agent && fail
request "$HOME/next" commit >"$HOME/in"
head -c 128 "$HOME/in" | install_agent && fail
test "$(digest "$slot/agent")" = "$(digest "$binary")"
test -z "$(find "$HOME" -name '.melete-upload.*' -print -quit)"
ln "$slot/agent" "$HOME/alias"
install_agent <"$HOME/in" && fail
unlink "$HOME/alias"
install_agent <"$HOME/in"
test "$(digest "$slot/agent")" = "$(digest "$HOME/next")"
mv "$root" "$HOME/other"
root="$HOME/other"
request "$binary" commit | install_agent && fail
test "$(digest "$slot/agent")" = "$(digest "$HOME/next")"
root="$HOME/Completed"
mv "$HOME/other" "$root"
request "$binary" commit | install_agent
test "$(digest "$slot/agent")" = "$(digest "$binary")"
echo 'Interrupted, linked and changed-root updates, successful update and rollback passed'
printf 'abcdefgh' >"$root/clip"
packet() {
    printf '%s\n' "$(digest "$binary")"
    # The temporary test root has a one-byte length.
    printf 'MSBA\003\000'
    printf '%b' "\\$(printf '%03o' "${#root}")"
    printf '%s\000\004clip' "$root"
    printf '\000\000\000\000\000\000\000\010'
    printf '\000\000\000\000\000\000\000\004\000\000\000\004'
    # sha1 of the generated suffix, efgh
    printf '\052\355\212\251\370\046\302\036\360\175\136\341\133\110\356\240\156\234\212\142'
}
printf 'MSBA\003\000\000\000\004efgh' >"$HOME/expected"
packet | sh "$scripts/read.sh" | cmp - "$HOME/expected"
printf 'changed!' >"$root/clip"
printf 'MSBA\003\000\000\000\000' >"$HOME/expected"
packet | sh "$scripts/read.sh" | cmp - "$HOME/expected"
printf 'changed' >>"$slot/agent"
packet | sh "$scripts/read.sh" && fail
echo 'Verified seek, bad piece and executable substitution passed'
