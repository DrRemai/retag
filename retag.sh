#!/bin/sh
# Starts Retag on Mac and Linux. The first start downloads what it needs.
cd "$(dirname "$0")" || exit 1
command -v npm >/dev/null || { echo "Retag needs Node.js: https://nodejs.org"; exit 1; }
[ -d node_modules/electron ] || npm ci || exit 1
exec npm start
