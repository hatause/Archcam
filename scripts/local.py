import os, sys, subprocess, time, secrets, signal
from pathlib import Path
import httpx
from dotenv import load_dotenv

path = Path(".env")
if not path.exists():
    path.write_text(
        Path(".env.example")
        .read_text()
        .replace("INTERNAL_API_TOKEN=", "INTERNAL_API_TOKEN=" + secrets.token_hex(32))
        .replace("POSTGRES_PASSWORD=", "POSTGRES_PASSWORD=" + secrets.token_hex(18))
    )
load_dotenv(path)
url = os.getenv("CAMPUS_URL", "http://127.0.0.1:8090")


def ready():
    try:
        return httpx.get(url + "/health", timeout=1, trust_env=False).text == "ok"
    except httpx.HTTPError:
        return False


if ready():
    sys.exit("Сервер уже работает. Запустите отдельно бота, если он остановлен.")
apps = []


def stop(*_):
    raise SystemExit(0)


signal.signal(signal.SIGTERM, stop)
try:
    apps.append(
        subprocess.Popen(["target/debug/campus" + (".exe" if os.name == "nt" else "")])
    )
    for _ in range(50):
        if ready():
            break
        if apps[0].poll() is not None:
            sys.exit("Ошибка запуска Rust")
        time.sleep(0.2)
    else:
        sys.exit("Сервер не отвечает")
    print("archCam · " + url, flush=True)
    if os.getenv("TELOXIDE_TOKEN") and int(os.getenv("SUPERUSER_ID") or 0):
        apps.append(subprocess.Popen([sys.executable, "bot/main.py"]))
    else:
        print(
            "Работают сайт и API. Для Telegram заполните TELOXIDE_TOKEN и SUPERUSER_ID в .env.",
            flush=True,
        )
    while all(p.poll() is None for p in apps):
        time.sleep(1)
    sys.exit("Один из процессов завершился")
except KeyboardInterrupt:
    pass
finally:
    for p in reversed(apps):
        if p.poll() is None:
            p.terminate()
        p.wait()
