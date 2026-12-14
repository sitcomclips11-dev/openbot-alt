#!/usr/bin/env bash
# Sourceable env for building ob-gui (LVGL) on this dev box.
# rs_lvgl_sys needs libclang for bindgen. On a normal machine:
#   sudo apt install libclang-dev clang pkg-config libsdl2-dev
# Here (no sudo) libclang 18 was apt-downloaded + dpkg-x'ed under
# /tmp/opencode/libclang-deb/root — this script points bindgen at it.
# Usage:  source scripts/lvgl-env.sh && cargo build -p ob-gui
if [ -d /tmp/opencode/libclang-deb/root/usr/lib/llvm-18/lib ]; then
  export LIBCLANG_PATH="${LIBCLANG_PATH:-/tmp/opencode/libclang-deb/root/usr/lib/llvm-18/lib}"
  _lvgl_ld="/tmp/opencode/libclang-deb/root/usr/lib/llvm-18/lib:/tmp/opencode/libclang-deb/root/usr/lib/x86_64-linux-gnu"
  case ":${LD_LIBRARY_PATH:-}:" in
    *":$_lvgl_ld:"*) ;;
    *) export LD_LIBRARY_PATH="$_lvgl_ld${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}" ;;
  esac
  export BINDGEN_EXTRA_CLANG_ARGS="${BINDGEN_EXTRA_CLANG_ARGS:--I/tmp/opencode/libclang-deb/root/usr/lib/llvm-18/lib/clang/18/include}"
  unset _lvgl_ld
fi
