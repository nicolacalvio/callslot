#!/bin/sh
# Refresh the RadioID DMR ID directory the bridge uses to show callsigns.
# Run nightly from cron on the host, e.g.:
#   17 4 * * * /opt/callslot/scripts/update-dmr-ids.sh
set -eu
dir="${1:-/opt/callslot/data/dmr-ids}"
mkdir -p "$dir"
tmp=$(mktemp "$dir/.user-XXXXXX")
trap 'rm -f "$tmp"' EXIT
curl -fsSL --max-time 300 -o "$tmp" https://radioid.net/static/user.csv
# Sanity check before replacing the current copy: header plus many rows.
head -n 1 "$tmp" | grep -q '^RADIO_ID,CALLSIGN'
test "$(wc -l < "$tmp")" -gt 100000
chmod 0644 "$tmp"
mv -f "$tmp" "$dir/user.csv"
trap - EXIT
