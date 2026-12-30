#!/bin/sh
# Genera en el Mac dist/not-vnc-windows, lista para copiar al PC (incluye la clave del host).
# Requiere: brew install mingw-w64 && rustup target add x86_64-pc-windows-gnu
# uso: client/build-windows.sh IP_DEL_MAC
set -e
cd "$(dirname "$0")"
IP="${1:?falta la IP del Mac}"
RUSTFLAGS="-C target-feature=+crt-static" cargo build --release --target x86_64-pc-windows-gnu
OUT=../dist/not-vnc-windows
mkdir -p "$OUT"
cp target/x86_64-pc-windows-gnu/release/not-vnc.exe "$OUT/"
install -m 600 "$HOME/Library/Application Support/not-vnc/key.txt" "$OUT/key.txt"
for mode in "" -ventana; do
[ -n "$mode" ] && flag=" --windowed" || flag=""
printf '@echo off\r\ncd /d "%%~dp0"\r\nrem Si cambia la IP del Mac, editala aqui\r\nnot-vnc.exe --host %s%s\r\nif errorlevel 1 pause\r\n' "$IP" "$flag" > "$OUT/conectar$mode.bat"
done
echo "Listo: dist/not-vnc-windows"
