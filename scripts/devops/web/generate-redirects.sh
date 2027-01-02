#!/usr/bin/env bash
set -euo pipefail

mkdir -p _redirect/app
emit_redirect() {
  local file="$1" target="$2"
  cat > "$file" <<EOF
<!doctype html>
<html lang="en">
<head>
  <meta charset="utf-8">
  <title>Redirecting to flowie.org…</title>
  <link rel="canonical" href="${target}">
  <meta http-equiv="refresh" content="0; url=${target}">
  <script>location.replace("${target}" + location.search + location.hash);</script>
</head>
<body><p>Redirecting to <a href="${target}">${target}</a>…</p></body>
</html>
EOF
}
emit_redirect _redirect/index.html        "https://flowie.org/"
emit_redirect _redirect/download.html     "https://flowie.org/download/"
emit_redirect _redirect/privacy.html      "https://flowie.org/privacy/"
emit_redirect _redirect/terms.html        "https://flowie.org/terms/"
emit_redirect _redirect/alternatives.html "https://flowie.org/alternatives/"
emit_redirect _redirect/app/index.html    "https://flowie.org/app/"
emit_redirect _redirect/404.html          "https://flowie.org/"
