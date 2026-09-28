# Source from the project root on this Mac. Tools stay within .tools.
source scripts/env.sh
export PATH="$PWD/.tools/windows-bin:$PWD/.tools/windows-prefix/opt/llvm/bin:$PWD/.tools/windows-prefix/opt/lld/bin:$PWD/.tools/windows-prefix/opt/makensis/bin:$PATH"
export NSISDIR="$PWD/.tools/windows-prefix/opt/makensis/share/nsis"
export XWIN_CACHE_DIR="$PWD/.tools/xwin-cache"
export XWIN_ARCH=x86_64
