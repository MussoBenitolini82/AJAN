#!/usr/bin/env bash
# macOS (Apple Silicon Metal / Intel) icin whisper.cpp tabanli libajan_ses.dylib derler.
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
WHISPER_DIR="${WHISPER_DIR:-$ROOT/ucuncu/whisper.cpp}"

if [ ! -d "$WHISPER_DIR/include" ]; then
  echo "Hata: whisper.cpp bulunamadi: $WHISPER_DIR"
  echo "Ornek: git clone https://github.com/ggerganov/whisper.cpp \"$WHISPER_DIR\""
  exit 1
fi

BUILD_DIR="$WHISPER_DIR/build-metal"
cmake -B "$BUILD_DIR" -S "$WHISPER_DIR" \
  -DGGML_METAL=ON \
  -DBUILD_SHARED_LIBS=ON \
  -DCMAKE_BUILD_TYPE=Release
cmake --build "$BUILD_DIR" --config Release -j "$(sysctl -n hw.ncpu)"

OUT_DIR="$ROOT/kurulu"
mkdir -p "$OUT_DIR"
clang -O2 -dynamiclib -fPIC \
  -I"$WHISPER_DIR/include" \
  -I"$WHISPER_DIR/ggml/include" \
  "$ROOT/ses-dll/ajan_ses.c" \
  -L"$BUILD_DIR/src" -L"$BUILD_DIR/ggml/src" \
  -lwhisper -lggml \
  -Wl,-rpath,@loader_path \
  -o "$OUT_DIR/libajan_ses.dylib"

cp -f "$BUILD_DIR/src/"*.dylib "$OUT_DIR/" 2>/dev/null || true
cp -f "$BUILD_DIR/ggml/src/"*.dylib "$OUT_DIR/" 2>/dev/null || true
echo "Derleme tamam: $OUT_DIR/libajan_ses.dylib"
