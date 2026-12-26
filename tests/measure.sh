#!/usr/bin/env bash
# Downloads a known amount of data and checks that Bytewatch attributes it to
# curl. Usage: tests/measure.sh PATH_TO_BYTEWATCH
set -euo pipefail

bytewatch=$1
size=50000000
output=$(mktemp)

run=()
if [ "$(uname -s)" = Linux ]; then
	run=(sudo) # Packet capture needs CAP_NET_RAW.
fi

${run[@]+"${run[@]}"} "$bytewatch" --text > "$output" 2>&1 &
sleep 4
curl --silent --show-error --fail --output /dev/null "https://speed.cloudflare.com/__down?bytes=$size"
sleep 4
tail -n 14 "$output"

# The last line for curl looks like: "curl   0 B/s   0 B/s   51.2 MB".
measured=$(awk '$1 ~ /^curl/ && $NF == "MB" { value = $(NF - 1) } END { print int(value) }' "$output")
kill %1 2> /dev/null || true
if [ "$measured" -lt 47 ] || [ "$measured" -gt 56 ]; then
	echo "expected about 50 MB for curl, measured ${measured:-nothing} MB" >&2
	exit 1
fi
echo "measured $measured MB"
