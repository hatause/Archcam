from typing import Any

import httpx
from pydantic import TypeAdapter
from pydantic_settings import BaseSettings, SettingsConfigDict

from generated import AdminInfo, Booking, Dashboard, Failure, Report, RequestSlot, Slots


class Settings(BaseSettings):
    model_config = SettingsConfigDict(env_file=".env", extra="ignore")
    internal_api_token: str
    teloxide_token: str = ""
    superuser_id: int
    campus_url: str = "http://127.0.0.1:8090"
    redis_url: str = ""
    language: str = "ru"
    teacher_ids: str = ""


class Rejected(Exception):
    pass


class API:
    def __init__(self, cfg: Settings):
        self.cfg = cfg
        self.http = httpx.AsyncClient(
            base_url=cfg.campus_url + "/api/v1/", timeout=15, trust_env=False
        )

    def headers(self, uid: int) -> dict[str, str]:
        return {
            "Authorization": "Bearer " + self.cfg.internal_api_token,
            "X-Telegram-User-Id": str(uid),
            "X-Role": "admin"
            if uid == self.cfg.superuser_id
            else (
                "teacher" if str(uid) in self.cfg.teacher_ids.split(",") else "student"
            ),
        }

    async def request(
        self, uid: int, path: str, method: str = "GET", key: str = "", **kwargs: Any
    ) -> Any:
        response = await self.http.request(
            method,
            path,
            headers={**self.headers(uid), "Idempotency-Key": key},
            **kwargs,
        )
        if response.status_code in (403, 409, 429):
            raise Rejected(Failure.model_validate_json(response.content).message)
        return response.raise_for_status().json()

    async def dashboard(self, uid: int) -> Dashboard:
        return Dashboard.model_validate(await self.request(uid, "rooms"))

    async def mine(self, uid: int, all_users: bool = False) -> list[Booking]:
        return TypeAdapter(list[Booking]).validate_python(
            await self.request(uid, "bookings", params={"all": all_users})
        )

    async def slots(self, uid: int, room: str, start: int, minutes: int) -> list[int]:
        return Slots.model_validate(
            await self.request(
                uid, "slots", params={"room": room, "from": start, "minutes": minutes}
            )
        ).starts

    async def book(self, uid: int, slot: RequestSlot, key: str) -> Booking:
        return Booking.model_validate(
            await self.request(uid, "bookings", "POST", key, json=slot.model_dump())
        )

    async def upload(self, uid: int, mode: str, data: bytes) -> Report:
        return Report.model_validate(
            await self.request(
                uid,
                "schedule/import",
                "POST",
                params={"mode": mode},
                files={"file": ("week.xlsx", data)},
            )
        )

    async def admin(self, uid: int) -> AdminInfo:
        return AdminInfo.model_validate(await self.request(uid, "admin"))
