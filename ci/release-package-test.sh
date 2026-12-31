#!/usr/bin/env bash
# Exercise the archive layout offline. Only the packaging script sees the fake host triple.
set -euo pipefail

ci=$(cd "$(dirname "$0")" && pwd)
scratch=$(mktemp -d)
trap 'rm -rf "$scratch"' EXIT
unset GITHUB_OUTPUT
mkdir "$scratch/bin" "$scratch/notices" "$scratch/dist" "$scratch/fake"
echo "app and helper" > "$scratch/notices/NOTICE.txt"
cat > "$scratch/fake/rustc" <<'STUB'
#!/usr/bin/env bash
echo "host: $PACKAGE_HOST"
STUB
chmod +x "$scratch/fake/rustc"

package() {
    local host=$1 suffix=$2 bin=$scratch/bin archive app helper licenses
    archive=$(PACKAGE_HOST="$host" PATH="$scratch/fake:$PATH" "$ci/release-package.sh" native 0.2.0 "$bin/hinagata$suffix" "$scratch/notices" "$scratch/dist")
    test -s "$archive.sha256"
    app=$("$ci/release-package.sh" unpack "$archive" "$scratch/$host")
    helper=$(dirname "$app")/hinagata-mcp$suffix
    licenses=$(dirname "$app")/licenses
    if [[ $host == *apple* ]]; then
        licenses=$(dirname "$app")/../Resources/licenses
        codesign --verify --strict "$helper"
        codesign --verify --strict "$scratch/$host/Hinagata.app"
        plutil -lint -s "$scratch/$host/Hinagata.app/Contents/Info.plist"
        test -s "$scratch/$host/Hinagata.app/Contents/Resources/hinagata.icns"
    else
        cmp "$bin/hinagata$suffix" "$app"
        cmp "$bin/hinagata-mcp$suffix" "$helper"
    fi
    if [ -z "$suffix" ]; then test -x "$app"; test -x "$helper"; fi
    cmp "$scratch/notices/NOTICE.txt" "$licenses/NOTICE.txt"
    echo "Checked both executables and notices for $host."
}

echo app > "$scratch/bin/hinagata.exe"
echo helper > "$scratch/bin/hinagata-mcp.exe"
cp /usr/bin/true "$scratch/bin/hinagata"
if PACKAGE_HOST=x86_64-unknown-linux-gnu PATH="$scratch/fake:$PATH" "$ci/release-package.sh" native 0.2.0 "$scratch/bin/hinagata" "$scratch/notices" "$scratch/dist" 2>/dev/null; then
    echo "Packaging succeeded without the helper." >&2
    exit 1
fi
cp /usr/bin/false "$scratch/bin/hinagata-mcp"
package x86_64-unknown-linux-gnu ''
package x86_64-pc-windows-msvc .exe
if [ "$(uname)" = Darwin ]; then package aarch64-apple-darwin ''; fi
