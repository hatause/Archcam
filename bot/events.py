import asyncio
from pathlib import Path

import structlog
import websockets
from aiogram import Bot
from aiogram.exceptions import TelegramBadRequest, TelegramForbiddenError
from aiogram.types import InlineKeyboardButton, InlineKeyboardMarkup

from client import API
from generated import Event

log = structlog.get_logger()


async def deliver(bot: Bot, event: Event, admin: int, strings: dict[str, str]) -> None:
    kind = event.kind
    if kind not in strings or kind == "booking_cancelled" and event.state != "admin":
        return
    if kind == "camera_online":
        return
    who = event.recipient or admin
    label = f"{event.room} · " + strings[kind]
    markup = None
    if kind == "booking_warning":
        markup = InlineKeyboardMarkup(
            inline_keyboard=[
                [
                    InlineKeyboardButton(
                        text="Я приду · продлить ожидание",
                        callback_data=f"extend {event.booking}",
                    )
                ]
            ]
        )
    if kind == "booking_reminder" and event.state == "occupied":
        label += " В кабинете уже есть люди."
    try:
        await bot.send_message(who, label, reply_markup=markup)
    except (TelegramForbiddenError, TelegramBadRequest):
        log.warning("unreachable", event_id=event.id)


async def listen(
    api: API, bot: Bot, strings: dict[str, str], cursor: Path = Path("events.cursor")
) -> None:
    cfg = api.cfg
    delay = 1
    since = int(cursor.read_text()) if cursor.exists() else None
    while True:
        try:
            if since is None:
                rows = (await api.admin(cfg.superuser_id)).events
                since = rows[0].id if rows else 0
                cursor.write_text(str(since))
            async with websockets.connect(
                cfg.campus_url.replace("http", "ws", 1) + f"/ws/events?since={since}",
                additional_headers=api.headers(cfg.superuser_id),
                proxy=None,
            ) as stream:
                delay = 1
                log.info("ws_connected", since=since)
                async for frame in stream:
                    event = Event.model_validate_json(frame)
                    await deliver(bot, event, cfg.superuser_id, strings)
                    since = event.id
                    tmp = cursor.with_suffix(".tmp")
                    tmp.write_text(str(since))
                    tmp.replace(cursor)
        except Exception as exc:  # noqa: BLE001
            log.warning("ws_retry", error=type(exc).__name__)
        await asyncio.sleep(delay)
        delay = min(delay * 2, 30)
