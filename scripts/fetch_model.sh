#!/bin/sh
set -eu
url=https://raw.githubusercontent.com/hatause/arturHi/dd394bafba0fad7dc05c2e62d4a531393cb25af1/CameraServer/Server/YOLOv11/yolo11n.onnx
curl -fL "$url" -o yolo11n.onnx.part
echo "51b54a00b1a6972d7e5b1f03f06a7645a98099bf6e7410e3383870dd6f5cdf2e  yolo11n.onnx.part" | sha256sum -c -
mv yolo11n.onnx.part yolo11n.onnx
