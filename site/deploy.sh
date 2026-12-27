#!/bin/sh
# Puts phai-sql.monrak.net up: phs serve on the VPS runs it (the owner, 2026-12-18: "ต้องเป็น .phs เท่านั้น"),
# as phai-os.monrak.net and phai-phs.monrak.net are:
#   - the site packed as one signed .phsa (phs pack, key ~/.phs/phai-sql-website.key; its .pub in the server's
#     /etc/phs/keys); /etc/phs/sites/phai-sql-website.toml: listen 127.0.0.1:9104; aaPanel's proxy sends the site there
#   - sudo phs put on the server: phs serve checks every page and swaps with no gap
#   - the old addresses (/learn/th/X.html, /index.php...) are answered 301 by the site itself (pages/[...rest].rs)
#   - the counts (downloads, visitors) stay in /var/lib/phs/data/phai-sql-website/counts.json on the server
#   - aaPanel's proxy file (/www/server/panel/vhost/nginx/proxy/phai-sql.monrak.net/*.conf) carries three lines of
#     ours: proxy_cache off (nginx's cache turned HEAD into GET, counted as downloads), X-Forwarded-Proto $scheme
#     (Secure cookies, HSTS from phs) and expires 1m commented out. Saving the proxy in aaPanel writes the file
#     again without them: put them back (site HANDOFF, 2026-12-18)
# Everything comes from the last commits of phai-sql (site/, docs/learn), phai-phs, phai-os and phai-studio (git
# archive into a scratch folder), so no session's uncommitted work goes live. public/files/ (the downloads, not in
# git) is taken from this folder, checked by build.py against src/release.rs. Run: sh site/deploy.sh
# Putting it up is the owner's word, every time.
set -eu
cd "$(dirname "$0")"
SITE=$(pwd)
PHAI=${PHAI:-D:/Project.Rust}
KEY=${KEY:-$HOME/.phs/phai-sql-website.key}
HOST=phai-vps   # a Host in ~/.ssh/config: the address, user and key stay on the owner's machine
W=$(mktemp -d)
command -v cygpath >/dev/null && WN=$(cygpath -m "$W") || WN=$W
trap 'rm -rf "$W"' EXIT

mkdir -p "$W/phai-phs" "$W/phai-os" "$W/phai-studio" "$W/phai-sql"
git -C "$PHAI/phai-phs" archive HEAD | tar -x -C "$W/phai-phs"
git -C "$PHAI/phai-os" archive HEAD Cargo.toml LICENSE crates | tar -x -C "$W/phai-os"
git -C "$PHAI/phai-studio" archive HEAD Cargo.toml LICENSE crates apps | tar -x -C "$W/phai-studio"
git -C "$SITE/.." archive HEAD LICENSE site docs/learn | tar -x -C "$W/phai-sql"
for r in phai-sql phai-phs phai-os phai-studio; do echo "$r $(git -C "$PHAI/$r" rev-parse --short HEAD)"; done
cargo build --offline -q -p phs-cli --manifest-path "$W/phai-phs/Cargo.toml"
PHS="$W/phai-phs/target/debug/phs"

# the site, its lessons' pages made and its downloads beside it, reading that PHS
S="$W/phai-sql/site"
mkdir -p "$S/public/files"
cp "$SITE"/public/files/* "$S/public/files/"
python "$S/build.py"
sed -i "s|^phs = { path = \"[^\"]*\" }|phs = { path = \"$WN/phai-phs/crates/phs\" }|" "$S/Cargo.toml"
( cd "$S" && "$PHS" pack --target x86_64-unknown-linux-musl --sign "$KEY" --out ../site.phsa )

scp -q "$W/phai-sql/site.phsa" "$HOST:/tmp/phai-sql-website.phsa"
ssh "$HOST" 'sudo phs put phai-sql-website /tmp/phai-sql-website.phsa --wait 120; rc=$?; rm -f /tmp/phai-sql-website.phsa; exit $rc'
for u in / "/?lang=en" /learn/th /learn/en /learn/th/02-select.html; do
    echo "https://phai-sql.monrak.net$u $(curl -s -o /dev/null -w '%{http_code}' "https://phai-sql.monrak.net$u")"
done
