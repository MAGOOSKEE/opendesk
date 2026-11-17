#!/bin/sh
# Downloads the Material Symbols icons listed in scripts/icon-names.txt into assets/icons/material.
# Source: https://github.com/google/material-design-icons (Apache License 2.0).
set -eu
cd "$(dirname "$0")/.."
mkdir -p assets/icons/material
curl -sS -L -o assets/icons/LICENSE-APACHE-2.0.txt \
  "https://raw.githubusercontent.com/google/material-design-icons/master/LICENSE"
cd assets/icons/material
sort -u ../../../scripts/icon-names.txt | grep -v '^$' | xargs -P 8 -I{} sh -c '
  url="https://raw.githubusercontent.com/google/material-design-icons/master/symbols/web/{}/materialsymbolsoutlined/{}_24px.svg"
  code=$(curl -sS -L -o "{}.svg.tmp" -w "%{http_code}" "$url")
  if [ "$code" = "200" ] && head -c 4 "{}.svg.tmp" | grep -q "<svg"; then mv "{}.svg.tmp" "{}.svg"; else rm -f "{}.svg.tmp"; echo "missing: {}"; fi'
ls | wc -l
