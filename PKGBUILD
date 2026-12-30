# Maintainer: local build
# Prebuilt package: installs the Codeberg release archive built by Woodpecker.
# Source build recipe lives in PKGBUILD.source:
#
#   makepkg -si -p PKGBUILD.source

pkgname=pgx
pkgver=0.1.0
pkgrel=21
pkgdesc="Fast keyboard-first PostgreSQL TUI and GUI: Helix-style editing, results grid, schema browser, native psql commands (prebuilt)"
arch=('x86_64')
url='https://codeberg.org/falderian/pgx'
license=('custom')
depends=('glibc')
options=('!strip' '!debug')

_asset="pgx-$pkgver-x86_64.tar.gz"
_url="https://codeberg.org/falderian/pgx/releases/download/v$pkgver"
source=("$_url/$_asset" "$_url/$_asset.sha256")
sha256sums=('SKIP' 'SKIP')

prepare() {
  cd "$srcdir"
  sha256sum -c "$_asset.sha256"
}

package() {
  cp -a "$srcdir/${_asset%.tar.gz}/." "$pkgdir/"
}
