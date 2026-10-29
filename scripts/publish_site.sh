#!/bin/bash
# Uploads a local release folder (made with make_index.py) to the plugin manager's directory on
# the web server, over SFTP with an SSH key. Nothing is uploaded unless you run this script yourself.
#
# Usage: scripts/publish_site.sh <site folder> <remote folder> <ssh key file>
#   e.g. scripts/publish_site.sh /tmp/site /ogpm ~/.ssh/ogpm_upload
set -euo pipefail
SITE=${1:?site folder}; REMOTE=${2:?remote folder}; KEY=${3:?ssh key file}
HOST=${OGPM_SFTP_HOST:-access-5021601843.ud-webspace.de}
USER=${OGPM_SFTP_USER:-a2629840}
[ -f "$SITE/index.json" ] || { echo "no index.json in $SITE; run scripts/make_index.py first" >&2; exit 1; }
BATCH=$(mktemp)
trap 'rm -f "$BATCH"' EXIT
{
  echo "-mkdir $REMOTE"
  find "$SITE" -mindepth 1 -type d | sed "s|^$SITE|$REMOTE|" | sort | sed 's/^/-mkdir /'
  find "$SITE" -type f | while read -r f; do
    rel=${f#"$SITE"/}
    echo "put \"$f\" \"$REMOTE/$rel\""
  done
} > "$BATCH"
sftp -i "$KEY" -P 22 -b "$BATCH" "$USER@$HOST"
echo "uploaded $SITE to $REMOTE"
