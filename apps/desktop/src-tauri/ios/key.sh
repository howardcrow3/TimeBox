#!/bin/sh
# Writes the App Store Connect key in $APPLE_API_KEY_P8 to the file $1. Pasting can lose the line breaks
# or add spaces, so they are put back. Never prints any of the key.
set -eu
umask 077
body=$(printf '%s' "$APPLE_API_KEY_P8" | sed 's/\\n/ /g' | tr '\r\n\t' '   ' |
  sed -n 's/.*-----BEGIN PRIVATE KEY-----\(.*\)-----END PRIVATE KEY-----.*/\1/p' | tr -d ' "')
if [ -z "$body" ]; then
  echo "::error::APPLE_API_KEY_P8 has to be all the text in the .p8 file, from -----BEGIN PRIVATE KEY----- to -----END PRIVATE KEY-----"
  exit 1
fi
{ echo "-----BEGIN PRIVATE KEY-----"; printf '%s\n' "$body" | fold -w 64; echo "-----END PRIVATE KEY-----"; } > "$1"
if ! openssl pkey -in "$1" -noout 2>/dev/null; then
  echo "::error::APPLE_API_KEY_P8 has the first and last line of a key, but what is between them is not a whole key (${#body} characters, about 200 expected). Paste the .p8 file again."
  exit 1
fi
