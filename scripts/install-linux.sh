#!/usr/bin/env bash
# Build + install openbotd/openbot-gui to ~/.local/bin (Debian/Ubuntu, x86_64).
# For desktop mic dictation also: sudo apt install libasound2-dev  (then build ob-gui --features stt-live)
set -euo pipefail
cd "$(dirname "$0")/.."

cargo build --release --workspace
cargo build --release -p ob-server --features ob-stt/onnx
mkdir -p ~/.local/bin
install -m755 target/release/openbotd ~/.local/bin/openbotd
install -m755 target/release/openbot-gui ~/.local/bin/openbot-gui 2>/dev/null || \
  echo "note: openbot-gui not built in release set; run: cargo build --release -p ob-gui"

# user service (headless daemon, starts at login)
mkdir -p ~/.config/systemd/user
sed "s|/home/ys01|$HOME|g" scripts/openbotd.service > ~/.config/systemd/user/openbotd.service
systemctl --user daemon-reload || true
systemctl --user enable --now openbotd || true
echo "openbotd: $(systemctl --user is-active openbotd 2>/dev/null || echo 'manual: ~/.local/bin/openbotd')"
echo "GUI: ~/.local/bin/openbot-gui   |   API: http://127.0.0.1:4319/health"
