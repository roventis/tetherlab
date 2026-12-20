#!/usr/bin/env bash
# Build the single InfinityFree upload package:
#   /            admin panel only (apps/admin dist, base /) — no user
#                register/login/dashboard on the web; users use the
#                native software, linked to the same /api backend
#   /admin/      admin panel (apps/admin dist, base /admin/)
#   /api/        PHP backend (php-api/)
# Output: dist-hosting/tetherlab-infinityfree.zip (+ unpacked tree)
set -euo pipefail
cd "$(dirname "$0")/.."

OUT=dist-hosting/tree
rm -rf dist-hosting
mkdir -p "$OUT/admin" "$OUT/api"

echo "[hosting] building admin-only root (VITE_API_URL=/api, base /)"
VITE_API_URL=/api VITE_BASE_PATH=/ npm run build -w @tetherlab/admin
cp -r apps/admin/dist/. "$OUT/"
echo "[hosting] building admin (VITE_API_URL=/api, base /admin/)"
VITE_API_URL=/api VITE_BASE_PATH=/admin/ npm run build -w @tetherlab/admin
cp -r apps/admin/dist/. "$OUT/admin/"
# Admin SPA fallback must be rooted at /admin/
sed -i 's#RewriteBase /#RewriteBase /admin/#' "$OUT/admin/.htaccess"

# PHP backend (no tests, no local config/lock, no sqlite test db)
rsync -a --exclude tests --exclude config.php --exclude install.lock \
  --exclude '*.sqlite' --exclude '*.sqlite-*' php-api/ "$OUT/api/"

# Root .htaccess: SPA fallback for admin root only; never rewrite /api or /admin.
cat > "$OUT/.htaccess" <<'HT'
# TETHERLAB — InfinityFree single-domain package.
# Admin panel only at / and /admin/, PHP backend at /api/.
Options -Indexes
ServerSignature Off
DirectoryIndex index.html

<IfModule mod_rewrite.c>
  RewriteEngine On
  RewriteBase /
  RewriteRule ^(api|admin)(/|$) - [L]
  RewriteCond %{REQUEST_FILENAME} -f [OR]
  RewriteCond %{REQUEST_FILENAME} -d
  RewriteRule ^ - [L]
  RewriteRule ^ index.html [L]
</IfModule>

<IfModule mod_headers.c>
  Header always set Content-Security-Policy "default-src 'self'; script-src 'self'; connect-src 'self'; img-src 'self' data:; style-src 'self' 'unsafe-inline'; font-src 'self' data:; object-src 'none'; base-uri 'self'; form-action 'self'; frame-ancestors 'none'; upgrade-insecure-requests"
  Header always set Strict-Transport-Security "max-age=31536000; includeSubDomains"
  Header always set X-Content-Type-Options "nosniff"
  Header always set Referrer-Policy "strict-origin-when-cross-origin"
  Header always set Permissions-Policy "camera=(), microphone=(), geolocation=(), payment=(), usb=()"
  Header always set X-Frame-Options "DENY"
  <FilesMatch "^(index\.html)?$">
    Header set Cache-Control "no-cache, no-store, must-revalidate"
  </FilesMatch>
</IfModule>

<FilesMatch "^\.(?!well-known/)">
  Require all denied
</FilesMatch>
HT

# Safety scan: nothing that must never ship.
if grep -rInE "api\.example|127\.0\.0\.1:8787|TetherLab-(Demo|Dev-Admin)-1|demo@tetherlab\.local" "$OUT" --include='*.js' --include='*.html' --include='*.php' ; then
  echo "[hosting] ERROR: forbidden material in package" >&2; exit 1
fi
test -f "$OUT/index.html" && test -f "$OUT/admin/index.html" && test -f "$OUT/api/index.php" && test -f "$OUT/api/install.php"

(cd "$OUT" && zip -qr ../tetherlab-infinityfree.zip .)
echo "[hosting] package: dist-hosting/tetherlab-infinityfree.zip"
ls -l dist-hosting/tetherlab-infinityfree.zip
find "$OUT" -type f | wc -l
