#!/bin/sh
set -eu
root=$(dirname "$(readlink -f "$0")")
cd "$root"
if [ -x "$HOME/.cargo/bin/cargo" ]; then PATH="$HOME/.cargo/bin:$PATH"; fi
cargo build --release --locked
install -m 755 target/release/sparse sparse.new
mv -f sparse.new sparse
bin="$HOME/.local/bin"
apps="${XDG_DATA_HOME:-$HOME/.local/share}/applications"
mkdir -p "$bin" "$apps"
for name in sparse sparse.cli; do
    if [ -e "$bin/$name" ] && [ "$(readlink -f "$bin/$name")" != "$root/sparse" ]; then
        echo "Ya existe $bin/$name" >&2
        exit 1
    fi
    ln -sfn "$root/$name" "$bin/$name"
done
cat > "$apps/sparse.desktop" <<DESKTOP
[Desktop Entry]
Type=Application
Name=Sparse
Comment=Inicio del navegador de terminal
Exec="$bin/sparse"
Icon=utilities-terminal
Terminal=false
Categories=Utility;
StartupWMClass=sparse
DESKTOP

if [ "${1-}" = '--install-browser' ]; then
    "$root/sparse" --install-browser
elif ! "$root/sparse" --browser-path >/dev/null 2>&1; then
    if [ -t 0 ] && [ -x /usr/bin/pacman ]; then
        printf '¿Instalar Chromium para navegar desde Sparse? [s/N] '
        read -r answer
        case "$answer" in s|S|si|sí) "$root/sparse" --install-browser ;; esac
    else
        printf '%s\n' 'Para instalar el motor web, ejecuta sparse --install-browser.'
    fi
fi
