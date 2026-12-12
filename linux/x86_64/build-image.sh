#!/bin/bash
# The x86_64 edition: linux/build-image.sh with ARCH=x86_64. Usage: ./build-image.sh <archlinux-bootstrap-x86_64.tar.zst> <out.img>
ARCH=x86_64 exec bash "$(dirname "$0")/../build-image.sh" "$@"
