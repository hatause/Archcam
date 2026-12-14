import hashlib, os, time, subprocess, concurrent.futures, tempfile, sys
from pathlib import Path
import httpx
from dotenv import load_dotenv

load_dotenv()
url = "http://127.0.0.1:18094"
token = os.urandom(20).hex()


def call(user, path, **kw):
    headers = {
        "X-Telegram-User-Id": str(user),
        "Authorization": "Bearer " + token,
        "Idempotency-Key": kw.pop("key", "test"),
    }
    return httpx.request(
        "POST" if kw or path.endswith(("/cancel", "/extend", "/rollback")) else "GET",
        url + "/api/v1/" + path,
        headers=headers,
        timeout=10,
        **kw,
    )


def book(user, room="A-101", starts=0, key="test"):
    return call(
        user, "bookings", json=dict(starts=starts, room=room, minutes=80), key=key
    )


def debug(n, room="A-101"):
    call(1, "debug", json=dict(room=room, people=n)).raise_for_status()


def status():
    return call(1, "rooms").raise_for_status().json()["rooms"][0]["status"]


def wait_for(expected):
    for i in range(25):
        if status() == expected:
            return
        time.sleep(0.35)
    raise AssertionError((status(), expected))


def upload(mode="strict", name="sample"):
    data = Path(f"samples/schedule_{name}.xlsx").read_bytes()
    r = (
        call(1, "schedule/import?mode=" + mode, files={"file": ("a.xlsx", data)})
        .raise_for_status()
        .json()
    )
    assert r["sha256"] == hashlib.sha256(data).hexdigest()
    return r


def run():
    debug(0)
    wait_for("empty")
    assert len(call(1, "rooms").json()["rooms"]) == 15
    with concurrent.futures.ThreadPoolExecutor(2) as pool:
        pair = list(pool.map(book, [2, 3]))
    print([(p.status_code, p.text[:80]) for p in pair])
    assert sorted(p.status_code for p in pair) == [200, 409]
    b = next(p.json() for p in pair if p.is_success)
    owner = b["owner"]
    assert book(owner).json()["id"] == b["id"]
    future = (int(time.time()) // 600 + 2) * 600
    assert book(owner, "A-102", future, "limit").json()["code"] == "limit_reached"
    assert book(5, starts=1).json()["code"] == "out_of_window"
    path = f"bookings/{b['id']}/cancel"
    assert call(4, path).status_code == 403
    assert call(owner, path).is_success
    assert book(owner, "A-102", future, "pause").json()["code"] == "cooldown"
    b = book(6).raise_for_status().json()
    assert call(1, f"bookings/{b['id']}/cancel").is_success
    print("race, limit, idempotency, cancel OK")
    assert upload()["accepted"] == 150
    assert upload()["applied"]
    bad = upload("strict", "broken")
    print(bad["errors"])
    assert not bad["applied"] and len(bad["errors"]) == 5
    assert upload("partial", "broken")["accepted"] == 1
    assert call(1, "schedule/rollback").json() == 2
    assert len(call(1, "rooms").json()["lessons"]) == 150
    from datetime import datetime, timedelta
    from zoneinfo import ZoneInfo

    today = datetime.now(ZoneInfo("Asia/Almaty"))
    slot = (today + timedelta(days=(7 - today.weekday()) % 7)).replace(
        hour=9, minute=0, second=0
    )
    if slot < today:
        slot += timedelta(days=7)
    assert book(7, starts=int(slot.timestamp())).json()["code"] == "overlaps_schedule"
    call(1, "schedule/rollback").raise_for_status()
    call(1, "schedule/rollback").raise_for_status()
    print("excel OK")
    reminder = book(18, "A-103", future, "reminder").raise_for_status().json()
    time.sleep(1.5)
    assert call(18, "bookings").json()[0]["reminded"] == 1
    assert call(18, f"bookings/{reminder['id']}/cancel").is_success
    debug(2)
    wait_for("occupied")
    debug(0)
    time.sleep(1.2)
    assert status() == "occupied"
    wait_for("empty")
    debug(-1)
    wait_for("unknown")
    debug(0)
    wait_for("empty")
    print("camera OK")
    extension = book(28).raise_for_status().json()
    time.sleep(3.3)
    extend = f"bookings/{extension['id']}/extend"
    assert call(28, extend).is_success
    assert call(28, extend).status_code == 409
    time.sleep(2.4)
    assert call(28, "bookings").json()[0]["extended"] == 1
    assert call(28, f"bookings/{extension['id']}/cancel").is_success
    call(29, "profile/subscribe/A-101", json={}).raise_for_status()
    time.sleep(1.3)
    b = book(8).raise_for_status().json()
    time.sleep(7)
    assert book(8).json()["status"] == "auto_released"
    b = book(9).raise_for_status().json()
    debug(1)
    wait_for("occupied")
    time.sleep(5)
    assert book(9).json()["arrived"] == 1
    assert book(9).json()["status"] == "active"
    import websockets.sync.client as ws
    import json

    with ws.connect(
        url.replace("http", "ws") + "/ws/events?since=0",
        additional_headers={
            "Authorization": "Bearer " + token,
            "X-Telegram-User-Id": "1",
        },
    ) as sock:
        kinds = set()
        while True:
            try:
                kinds.add(json.loads(sock.recv(timeout=1))["kind"])
            except TimeoutError:
                break
        print(kinds)
        assert {
            "booking_warning",
            "room_free",
            "booking_reminder",
            "camera_offline",
            "booking_auto_released",
            "schedule_imported",
        } <= kinds


if __name__ == "__main__":
    with tempfile.TemporaryDirectory(dir="target") as d:
        env = dict(
            os.environ,
            CAMPUS_BIND="127.0.0.1:18094",
            CAMPUS_DB=os.getenv(
                "TEST_DB",
                "sqlite://" + Path(os.path.relpath(d)).as_posix() + "/test.db?mode=rwc",
            ),
            DEBUG="true",
            SUPERUSER_ID="1",
            INTERNAL_API_TOKEN=token,
            REMIND_SEC="1300",
            NO_SHOW_SEC="5",
            WARN_SEC="3",
            OFFLINE_SEC="2",
            OCCUPIED_SEC="1",
            EMPTY_SEC="3",
        )
        with subprocess.Popen(
            ["target/debug/campus" + (".exe" if sys.platform == "win32" else "")],
            env=env,
        ) as proc:
            try:
                time.sleep(1)
                run()
            finally:
                proc.terminate()
