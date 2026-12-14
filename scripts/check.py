import os, subprocess, time, httpx
from dotenv import load_dotenv

load_dotenv()
with subprocess.Popen(["target/debug/campus"]) as p:
    try:
        time.sleep(2)
        c = httpx.Client(
            base_url="http://127.0.0.1:8090",
            headers={
                "Authorization": "Bearer " + os.environ["INTERNAL_API_TOKEN"],
                "X-Telegram-User-Id": "2345",
            },
        )
        print(c.get("/openapi.json").json()["paths"].keys())
        rooms = c.get("/api/v1/rooms").raise_for_status().json()["rooms"]
        print(len(rooms), rooms[0])
    finally:
        p.terminate()
