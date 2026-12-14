import os, httpx
from pathlib import Path
from dotenv import load_dotenv

load_dotenv()
r = httpx.post(
    os.getenv("CAMPUS_URL", "http://127.0.0.1:8090")
    + "/api/v1/schedule/import?mode=strict",
    headers={
        "Authorization": "Bearer " + os.environ["INTERNAL_API_TOKEN"],
        "X-Telegram-User-Id": os.environ["SUPERUSER_ID"],
    },
    files={"file": ("week.xlsx", Path("samples/schedule_sample.xlsx").read_bytes())},
    timeout=20,
)
print(r.raise_for_status().json())
