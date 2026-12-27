#!/bin/sh
# Isolated release fixtures. Never contact GitHub or a console.
set -eu
root=$(cd "$(dirname "$0")/.." && pwd)
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
export HOME="$tmp" SWITCH_USE_INSTALL_DIR="$tmp/bin" SWITCH_USE_VERSION=v0.2.6
export FIX="$tmp"
mkdir "$tmp/bin" "$tmp/tools"
for tool in awk cat chmod cp gzip mkdir mktemp mv rm tar; do ln -s "$(command -v "$tool")" "$tmp/tools/$tool"; done
cat >"$tmp/tools/uname" <<'SH'
#!/bin/sh
case "$1" in -s) echo Linux ;; -m) echo x86_64 ;; *) exit 1 ;; esac
SH
cat >"$tmp/tools/curl" <<'SH'
#!/bin/sh
set -eu
while [ "$1" != -o ]; do shift; done
case "$3" in
  */v0.2.6/switch-use-x86_64-unknown-linux-gnu.tar.gz.sha256)
    [ "$MODE" != missing ] || exit 22
    cp "$FIX/sum" "$2" ;;
  */v0.2.6/switch-use-x86_64-unknown-linux-gnu.tar.gz) cp "$FIX/archive" "$2" ;;
  *) exit 1 ;;
esac
SH
chmod +x "$tmp/tools/uname" "$tmp/tools/curl"
printf '#!/bin/sh\necho fixture\n' >"$tmp/switch-use"
tar -czf "$tmp/archive" -C "$tmp" switch-use
if command -v sha256sum >/dev/null 2>&1; then hash=sha256sum; sha256sum "$tmp/archive" >"$tmp/good"
else hash=shasum; shasum -a 256 "$tmp/archive" >"$tmp/good"; fi
cp "$tmp/good" "$tmp/sum"
echo previous >"$tmp/bin/switch-use"
run() { MODE="$1" PATH="$tmp/tools" /bin/sh "${INSTALLER:-$root/install.sh}" >"$tmp/result" 2>&1; }
reject() {
  if run "$1"; then echo "unexpected success: $1" >&2; exit 1; fi
  grep -qi "$2" "$tmp/result" || { cat "$tmp/result"; exit 1; }
  [ "$(cat "$tmp/bin/switch-use")" = previous ]
}
reject missing 'checksum'
reject no_verifier 'verifier'
printf '#!/bin/sh\ncat "$FIX/good"\nexit 1\n' >"$tmp/tools/$hash"
chmod +x "$tmp/tools/$hash"
reject broken 'failed'
rm "$tmp/tools/$hash"
ln -s "$(command -v "$hash")" "$tmp/tools/$hash"
cat "$tmp/good" "$tmp/good" >"$tmp/sum"
reject duplicate 'invalid'
printf 'bad\n' >"$tmp/sum"
reject malformed 'invalid'
: >"$tmp/sum"
reject empty 'invalid'
cp "$tmp/good" "$tmp/sum"
cp "$tmp/archive" "$tmp/saved"
printf 'X' >>"$tmp/archive"
reject corrupted 'mismatch'
mv "$tmp/saved" "$tmp/archive"
run good || { cat "$tmp/result"; exit 1; }
cmp "$tmp/switch-use" "$tmp/bin/switch-use"
echo "installer checks passed"
