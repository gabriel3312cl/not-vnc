#!/bin/sh
set -e
cd "$(dirname "$0")"
clang -O3 -DNAME=luma_c_O3 -c luma.c -o o3.o
clang -O3 -fno-vectorize -fno-slp-vectorize -DNAME=luma_c_scalar -c luma.c -o sc.o
clang -O3 bench.c kernels.s o3.o sc.o -o bench -framework VideoToolbox -framework CoreMedia -framework CoreVideo -framework CoreFoundation
./bench
