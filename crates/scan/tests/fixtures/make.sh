#!/bin/sh
# Rebuilds the PE fixtures used by the scan tests. Needs the MinGW-w64 cross tools
# (Homebrew: brew install mingw-w64). Output: demo_x64.dll (PE32+) and demo_x86.dll (PE32).
# The version resource says 1.6.13.0 in both.
set -e
cd "$(dirname "$0")"
x86_64-w64-mingw32-windres -O coff demo.rc -o demo_x64.res
x86_64-w64-mingw32-gcc -shared -nostdlib -o demo_x64.dll demo.c demo_x64.res -Wl,--entry=0 -lgcc
i686-w64-mingw32-windres -O coff demo.rc -o demo_x86.res
i686-w64-mingw32-gcc -shared -nostdlib -o demo_x86.dll demo.c demo_x86.res -Wl,--entry=0 -lgcc
rm -f demo_x64.res demo_x86.res
