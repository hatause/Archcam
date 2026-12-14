"""Run on a Windows build machine, with a fresh test installation."""
import os, subprocess, time, urllib.request, json, uuid, ctypes
from pathlib import Path

root=Path(__file__).resolve().parents[1]
base=root/"target"/("test setup "+uuid.uuid4().hex[:8])
env={"PATH":os.environ["SystemRoot"]+r"\System32",**{k:v for k,v in os.environ.items() if k.upper() in ("SYSTEMROOT","USERPROFILE","TEMP","TMP","WINDIR","LOCALAPPDATA","APPDATA","PROGRAMDATA","COMSPEC")}}
subprocess.run(f'"{root / "archCam-Setup.exe"}" /S /D={base}',env=env,check=True,timeout=100)
print(base,flush=True)
assert (base/".env").exists()
assert "TELOXIDE_TOKEN=\n" in (base/".env").read_text()
py=base/"python/python.exe"
subprocess.run([str(py),"-B","-c","import main,client,events,aiogram,ssl,websockets; from zoneinfo import ZoneInfo;print(aiogram.__version__,ZoneInfo('Asia/Almaty'));assert len(client.Settings().internal_api_token)==64"],env=env,cwd=base,check=True)
subprocess.run([str(base/"ffmpeg.exe"),"-version"],env=env,stdout=subprocess.DEVNULL,check=True)
test_env=dict(env,CAMPUS_BIND="127.0.0.1:18135",CAMPUS_URL="http://127.0.0.1:18135")
clip=root/"application/.local/person.mp4"
if clip.exists():test_env["CAM_A_101"]="file:"+str(clip)
p=subprocess.Popen([str(base/"archCam.exe")],cwd=base,env=test_env)
try:
    rooms=[]
    urllib.request.install_opener(urllib.request.build_opener(urllib.request.ProxyHandler({})))
    for i in range(30):
        time.sleep(1)
        assert p.poll() is None
        try:
            with urllib.request.urlopen("http://127.0.0.1:18135/board",timeout=2) as r:
                rooms=json.load(r)["rooms"]
        except OSError:continue
        if len(rooms)==15 and (not clip.exists() or rooms[0]["code"]==2):break
    assert len(rooms)==15
    print("GUI/API OK",len(rooms),rooms[0])
    import sqlite3
    with sqlite3.connect(base/"campus.db") as db:
        print(db.execute("SELECT detector,status,people FROM camera WHERE room='A-101'").fetchone())
        if clip.exists():assert db.execute("SELECT detector,status,people>0 FROM camera WHERE room='A-101'").fetchone()==("yolo","occupied",1)
finally:
    def close(h,_):
        pid=ctypes.c_ulong()
        ctypes.windll.user32.GetWindowThreadProcessId(h,ctypes.byref(pid))
        if pid.value==p.pid:ctypes.windll.user32.PostMessageW(h,16,0,0)
        return True
    ctypes.windll.user32.EnumWindows(ctypes.WINFUNCTYPE(ctypes.c_bool,ctypes.c_void_p,ctypes.c_void_p)(close),0)
    try:p.wait(timeout=4)
    except subprocess.TimeoutExpired:p.terminate();p.wait()
