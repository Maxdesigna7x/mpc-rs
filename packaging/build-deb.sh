#!/usr/bin/env bash
set -euo pipefail

VERSION="${1:-0.1.0}"
ARCH="amd64"
PKG_DIR="dist/mpc-rs_${VERSION}_${ARCH}"

rm -rf "$PKG_DIR"
mkdir -p "$PKG_DIR/DEBIAN" \
         "$PKG_DIR/usr/bin" \
         "$PKG_DIR/usr/share/applications" \
         "$PKG_DIR/usr/share/icons/hicolor/scalable/apps"

cp target/release/mpc-rs "$PKG_DIR/usr/bin/mpc-rs"
chmod 755 "$PKG_DIR/usr/bin/mpc-rs"
cp packaging/mpc-rs.desktop "$PKG_DIR/usr/share/applications/mpc-rs.desktop"
cp packaging/mpc-rs.svg "$PKG_DIR/usr/share/icons/hicolor/scalable/apps/mpc-rs.svg"

cat > "$PKG_DIR/DEBIAN/control" <<EOF
Package: mpc-rs
Version: ${VERSION}
Section: video
Priority: optional
Architecture: ${ARCH}
Depends: libmpv2 | libmpv1, libsdl2-2.0-0, libx11-6, libxext6, ffmpeg
Maintainer: Maxdesigna7x <maxdesigna7x@users.noreply.github.com>
Homepage: https://github.com/Maxdesigna7x/mpc-rs
Description: Minimalist, ultra-fast GPU video player in Rust
 Frameless PiP-style video player built with Rust, SDL2, OpenGL 3.3,
 libmpv, and egui Liquid Glass UI with native X11 XSync resizing.
EOF

dpkg-deb --build "$PKG_DIR" "dist/mpc-rs_${VERSION}_${ARCH}.deb"
tar -czf "dist/mpc-rs-${VERSION}-linux-x86_64.tar.gz" -C target/release mpc-rs
echo "Built: dist/mpc-rs_${VERSION}_${ARCH}.deb"
echo "Built: dist/mpc-rs-${VERSION}-linux-x86_64.tar.gz"
