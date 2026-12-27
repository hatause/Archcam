from pathlib import Path
import secrets
from os import chdir
chdir(Path(__file__).resolve().parent.parent)
path=Path('.env')
if not path.exists():
    with path.open('x',encoding='utf-8') as f:
        f.write(f"INTERNAL_API_TOKEN={secrets.token_hex(32)}\nSUPERUSER_ID=1\nTELOXIDE_TOKEN=\nTELEGRAM_BOT_USERNAME=\nCAMPUS_URL=http://127.0.0.1:8090\nCAMPUS_BIND=127.0.0.1:8090\nCAMPUS_DB=sqlite://campus.db?mode=rwc\nFFMPEG=./ffmpeg.exe\nMODEL=yolo11n.onnx\nORT_DYLIB_PATH=./onnxruntime.dll\nTIMEZONE=Asia/Almaty\n")
