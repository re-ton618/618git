#!/bin/sh
# Builds 618git from this checkout and installs it for this user, so the
# app launcher starts it. Run it again after every change to update it (the
# app also updates itself to a newer release):
#
#   sh scripts/install-linux.sh              build and install (or update)
#   sh scripts/install-linux.sh --uninstall  remove it (keeps its settings)
#
# Puts the app in ~/.local/opt/618git, links ~/.local/bin/618git, and adds
# its launcher entry and icon. No root needed.

set -eu

id="com.git618.app"
name="618git"
root=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
data="${XDG_DATA_HOME:-$HOME/.local/share}"
opt="$HOME/.local/opt"
bin="$HOME/.local/bin"
app="$opt/$name"
entry="$data/applications/$id.desktop"
icon="$data/icons/hicolor/256x256/apps/$id.png"
metainfo="$data/metainfo/$id.metainfo.xml"
out="$root/.nsh/linux"

say() { printf '%s\n' "$*"; }
fail() { printf 'error: %s\n' "$*" >&2; exit 1; }

refresh() {
  command -v update-desktop-database >/dev/null 2>&1 &&
    update-desktop-database -q "$data/applications" 2>/dev/null || true
  command -v gtk-update-icon-cache >/dev/null 2>&1 &&
    gtk-update-icon-cache -q -t "$data/icons/hicolor" 2>/dev/null || true
}

if [ "${1:-}" = "--uninstall" ]; then
  rm -rf "$app"
  rm -f "$bin/$name" "$entry" "$icon" "$metainfo"
  refresh
  say "618git removed."
  exit 0
fi

[ "$(uname -s)" = Linux ] || fail "this installs the Linux app"
command -v nsh >/dev/null 2>&1 || fail "nsh is needed (https://nsh.dev)"
command -v git >/dev/null 2>&1 || say "warning: git is not on PATH; the app runs the machine's git"

# The release build: the runner, the bundle, the .desktop file and the icon,
# in $out/618git.
say "Building 618git..."
rm -rf "$out"
nsh package --target linux -o "$out" "$root"
built="$out/$name"
[ -x "$built/$name" ] || fail "nsh package did not make $built/$name"

# Swapped in whole: a running copy keeps the files it opened.
mkdir -p "$opt" "$bin" "$(dirname "$entry")" "$(dirname "$icon")" "$(dirname "$metainfo")"
rm -rf "$app.new"
cp -R "$built" "$app.new"
rm -rf "$app"
mv "$app.new" "$app"
ln -sfn "$app/$name" "$bin/$name"

cp "$app/$id.png" "$icon"
[ -f "$app/$id.metainfo.xml" ] && cp "$app/$id.metainfo.xml" "$metainfo"

# Written over the entry `nsh run` leaves (NoDisplay, pointing at the
# development build), which keeps the app out of the launcher. If a later
# `nsh run` puts that one back, run this script again.
cat >"$entry" <<EOF
[Desktop Entry]
Type=Application
Name=618git
GenericName=Git Client
Comment=The working tree, its diff, the history and the branches of a Git repository
Keywords=git;version;control;commit;diff;branch;
Exec="$app/$name" %f
Icon=$id
StartupWMClass=$id
Terminal=false
Categories=Development;RevisionControl;
EOF

refresh
say "Installed 618git $(sed -n 's/.*"version": *"\([^"]*\)".*/\1/p' "$root/nsh.json" | head -n1) in $app."
say "Start it from the app launcher, or run: $name [folder]"
