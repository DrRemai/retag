#!/bin/bash
# Gets what is needed to build Retag. Run it in the UCRT64 shell of MSYS2: windows/setup.sh
set -euo pipefail
packages=(gtk4 libshumate libsoup3 glib-networking rust gcc pkgconf webp-pixbuf-loader libheif libjxl)
pacman -S --needed --noconfirm "${packages[@]/#/$MINGW_PACKAGE_PREFIX-}"
