#!/bin/sh
# Sets the text sample in topxui and in headless Chrome (the engine Electron runs), and
# compares the two pixel by pixel. Usage: scripts/compare-text.sh [scale] [grid|weights]
#   scale: device scale factor, 1 or 2 (default 2)
#   grid:    one line per size and line height, for checking baselines
#   weights: one line per weight, for checking the weight the system font takes
# Writes target/text-sample/{sample.html,topxui.png,chrome.png,diff.png} and prints, for each
# band of rows, the largest channel difference and how many pixels differ.
set -eu
scale="${1:-2}"
mode="${2:-}"
root="$(cd "$(dirname "$0")/.." && pwd)"
out="$root/target/text-sample"
chrome="/Applications/Google Chrome.app/Contents/MacOS/Google Chrome"
cd "$root"
size=$(TEXT_SAMPLE="$mode" TEXT_SCALE="$scale" cargo run -q -p text-sample -- "$out")
width=${size% *}
height=${size#* }
profile=$(mktemp -d)
"$chrome" --headless=new --user-data-dir="$profile" --no-first-run --hide-scrollbars \
  --force-device-scale-factor="$scale" --window-size="${width%.*},${height%.*}" \
  --screenshot="$out/chrome.png" "file://$out/sample.html" >/dev/null 2>&1
rm -rf "$profile"
python3 "$root/scripts/imgdiff.py" "$out/chrome.png" "$out/topxui.png" "$out/diff.png"
