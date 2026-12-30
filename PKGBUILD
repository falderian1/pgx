# Maintainer: your name <you@example.com>
pkgname=pgx
pkgver=0.1.0
pkgrel=21
pkgdesc="Fast keyboard-first PostgreSQL TUI and GUI: Helix-style editing, results grid, schema browser, native psql commands"
arch=('x86_64' 'aarch64')
url="https://example.invalid/pgx"
license=('custom')
depends=('glibc')
makedepends=('cargo')
options=('!lto' '!debug')
source=()
sha256sums=()

if [[ -z ${BUILDDIR:-} || $BUILDDIR == "$startdir" ]]; then
  BUILDDIR="$startdir/target/makepkg"
fi

build() {
  cd "$startdir"
  export CARGO_TARGET_DIR="$startdir/target"
  cargo build --release --locked --bin pgx --bin pgx-gui
}

package() {
  cd "$startdir"
  install -Dm755 "target/release/pgx" "$pkgdir/usr/bin/pgx"
  install -Dm755 "target/release/pgx-gui" "$pkgdir/usr/bin/pgx-gui"
  install -Dm644 packaging/pgx.1 "$pkgdir/usr/share/man/man1/pgx.1"
  install -Dm644 completions/pgx.bash "$pkgdir/usr/share/bash-completion/completions/pgx"
  install -Dm644 completions/pgx.zsh "$pkgdir/usr/share/zsh/site-functions/_pgx"
  install -Dm644 completions/pgx.fish "$pkgdir/usr/share/fish/vendor_completions.d/pgx.fish"
  install -Dm644 packaging/pgx-gui.desktop \
    "$pkgdir/usr/share/applications/pgx-gui.desktop"
}