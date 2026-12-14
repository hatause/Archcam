import asyncio
import json
import secrets
import time
from datetime import datetime, timedelta
from pathlib import Path
from zoneinfo import ZoneInfo

import httpx
import structlog
from aiogram import Bot, Dispatcher
from aiogram.fsm.context import FSMContext
from aiogram.fsm.storage.memory import MemoryStorage
from aiogram.fsm.storage.redis import RedisStorage
from aiogram.types import (
    CallbackQuery,
    InlineKeyboardButton,
    InlineKeyboardMarkup,
    Message,
)

from client import API, Rejected, Settings
from generated import Dashboard, RequestSlot, Room

log = structlog.get_logger()


def locale(lang: str) -> dict[str, str]:
    return json.loads(
        (Path(__file__).parent / "locales" / (lang + ".json")).read_text("utf-8")
    )


def keyboard(
    items: list[tuple[str, str]], width: int = 2
) -> InlineKeyboardMarkup | None:
    if not items:
        return None
    buttons = [
        InlineKeyboardButton(text=text, callback_data=data) for text, data in items
    ]
    return InlineKeyboardMarkup(
        inline_keyboard=[buttons[i : i + width] for i in range(0, len(items), width)]
    )


def mark(d: Dashboard, r: Room) -> str:
    local = datetime.fromtimestamp(d.clock, ZoneInfo(d.timezone))
    minute = local.hour * 60 + local.minute
    if any(
        name == r.name and int(s) <= d.clock < int(e) for name, s, e in d.busy
    ) or any(
        l.room == r.name
        and l.weekday == local.isoweekday()
        and l.start_min <= minute < l.end_min
        for l in d.lessons
    ):
        return "🔴"
    return {"occupied": "🔴", "empty": "🟢"}.get(r.status, "⚪")


async def handle(
    event: Message | CallbackQuery,
    state: FSMContext,
    bot: Bot,
    api: API,
    strings: dict[str, str],
) -> None:
    msg = event.message if isinstance(event, CallbackQuery) else event
    if (
        not isinstance(msg, Message)
        or not event.from_user
        or msg.chat.type != "private"
    ):
        return
    uid = event.from_user.id
    cb = isinstance(event, CallbackQuery)
    data = event.data if isinstance(event, CallbackQuery) else event.text
    if isinstance(event, CallbackQuery):
        await event.answer()
    parts = (data or "/start").split()
    cmd, *args = parts

    async def show(
        text: str, items: list[tuple[str, str]] | None = None, width: int = 2
    ) -> None:
        markup = keyboard(items or [], width)
        if cb and msg.text:
            await msg.edit_text(text[:4000], reply_markup=markup)
        else:
            await msg.answer(text[:4000], reply_markup=markup)

    d = await api.dashboard(uid)
    tz = ZoneInfo(d.timezone)

    def clock(stamp: int, fmt: str = "%d.%m %H:%M") -> str:
        return datetime.fromtimestamp(stamp or d.clock, tz).strftime(fmt)

    today = datetime.fromtimestamp(d.clock, tz).replace(
        hour=0, minute=0, second=0, microsecond=0
    )
    home = [("Найти кабинет", "/find"), ("Мои брони", "/mine")]
    if cmd in ("/cancel", "/discard") and not args:
        await state.clear()
        return await show("Диалог отменён. Брони сохранены.", home)
    if cmd == "/find" and not args and await api.mine(uid):
        cmd = "/mine"
    if cmd in ("/mybook", "/mine", "/all", "/cancelbook", "/cancel", "Отменить"):
        if cmd in ("/cancelbook", "/cancel", "Отменить") and args:
            cmd = "ask"
            args = [args[0].strip("№")]
        else:
            records = await api.mine(uid, cmd == "/all")
            lines = []
            items = []
            for b in records:
                lines.append(
                    f"№{b.id} · {b.room} · {clock(b.starts)} — {clock(b.ends)}"
                )
                items.append((f"Отменить №{b.id}", f"ask {b.id}"))
                if b.warned and not b.extended and not b.arrived:
                    items.append(("Продлить ожидание", f"extend {b.id}"))
            if d.user.blocked > d.clock:
                lines.append(f"Новая бронь через {d.user.blocked - d.clock} с")
            return await show(
                "\n".join(lines) or "У вас нет активной брони.",
                items + [("Главная", "/start")],
            )
    if cmd == "ask":
        return await show(
            f"Снять бронь №{int(args[0])}? После отмены своей брони вы не сможете бронировать 5 минут.",
            [("Да, снять", "cancel " + args[0]), ("Оставить", "/mine")],
        )
    if cmd in ("cancel", "extend"):
        await api.request(uid, f"bookings/{int(args[0])}/{cmd}", "POST")
        return await show(
            "Бронь снята."
            if cmd == "cancel"
            else "Время ожидания продлено один раз. Конец брони не меняется.",
            home,
        )
    if cmd in ("/setdefault", "/find") and not args:
        await state.set_state("select")
        return await show(
            "Выберите корпус"
            + (f" · по умолчанию {d.user.preferred}" if d.user.preferred else ""),
            [
                (f"Корпус {b}", ("floor " if cmd == "/find" else "/setdefault ") + b)
                for b in d.buildings
            ],
        )
    if cmd == "/setdefault":
        name = args[0].lower().removeprefix("corp_").upper()
        await api.request(uid, "profile/default/" + name, "POST")
        return await show("Основной корпус " + name, home)
    if cmd == "floor":
        floors = sorted({r.floor for r in d.rooms if r.campus == args[0]})
        return await show(
            "Выберите этаж",
            [(f"{f} этаж", f"rooms {args[0]} {f}") for f in floors]
            + [("Не важно", "rooms " + args[0])],
        )
    if cmd in ("rooms", "/free", "/find"):
        only = cmd != "rooms"
        minutes = int(args.pop(0)) if only and args else 80
        choices = []
        for r in d.rooms:
            if (
                args
                and r.campus != args[0].upper()
                or len(args) > 1
                and str(r.floor) != args[1]
            ):
                continue
            if only and 0 not in await api.slots(uid, r.name, 0, minutes):
                continue
            choices.append((mark(d, r) + " " + r.name, f"room {r.name} {minutes}"))
        return await show(
            "🟢 Свободно  🔴 Занято  ⚪ Нет данных"
            if choices
            else "Подходящих кабинетов нет",
            choices + [("Назад", "/start")],
        )
    if cmd == "room":
        room, mins = args
        r = next(r for r in d.rooms if r.name == room)
        windows = await api.slots(uid, room, 0, int(mins))
        dates = [today + timedelta(days=i) for i in range(8)]
        upcoming = sorted(
            (int(dt.timestamp()) + l.start_min * 60, l.subject)
            for dt in dates
            for l in d.lessons
            if l.room == room
            and l.weekday == dt.isoweekday()
            and dt.timestamp() + l.end_min * 60 > d.clock
        )
        hint = (
            "\n".join(clock(t) + " " + subject for t, subject in upcoming[:2])
            or "Нет ближайших занятий"
        )
        free = ", ".join(clock(t) for t in windows[:2]) or "нет"
        return await show(
            f"{mark(d, r)} {room} · этаж {r.floor} · {r.capacity} мест\n{hint}\nСвободные окна на {mins} мин · {free}\nВыберите дату",
            [
                (dt.strftime("%d.%m"), f"times {room} {mins} {int(dt.timestamp())} 0")
                for dt in dates
            ]
            + [("Сообщить об освобождении", "sub " + room), ("Назад", "/find")],
        )
    if cmd == "times":
        room, mins, day, page = args
        offset = int(page)
        times = [
            s
            for s in await api.slots(uid, room, int(day), int(mins))
            if clock(s, "%d.%m") == clock(int(day), "%d.%m")
        ]
        buttons = [
            ("Сейчас" if not s else clock(s, "%H:%M"), f"confirm {room} {mins} {s}")
            for s in times[offset : offset + 18]
        ]
        if offset + 18 < len(times):
            buttons.append(("Далее", f"times {room} {mins} {day} {offset + 18}"))
        return await show(
            f"{room} · {clock(int(day), '%d.%m')} · {mins} мин"
            + ("\nНет окон" if not times else ""),
            buttons + [("К датам", f"room {room} {mins}")],
            3,
        )
    if cmd == "/book":
        args = [args[1].upper(), args[0], "0"]
        cmd = "confirm"
    if cmd == "confirm":
        room, mins, stamp = args
        end = (int(stamp) or d.clock) + int(mins) * 60
        return await show(
            f"Забронировать {room}?\n{clock(int(stamp))} — {clock(end)} · {mins} мин\n{d.timezone}",
            [
                ("Подтвердить", f"book {room} {mins} {stamp} {secrets.token_hex(8)}"),
                ("Отмена", "/cancel"),
            ],
        )
    if cmd == "book":
        room, mins, stamp, key = args
        try:
            b = await api.book(
                uid, RequestSlot(room=room, minutes=int(mins), starts=int(stamp)), key
            )
        except Rejected as e:
            times = await api.slots(uid, room, 0, int(mins))
            return await show(
                str(e),
                [(clock(s), f"confirm {room} {mins} {s}") for s in times[:4]] + home,
            )
        return await show(
            f"{b.room} · №{b.id} · {clock(b.starts)} — {clock(b.ends)}"
            if b.status == "active"
            else "Эта бронь завершена",
            home,
        )
    if cmd == "sub":
        await api.request(uid, "profile/subscribe/" + args[0], "POST")
        return await show("Сообщу, когда кабинет освободится.", home)
    await show(
        strings["help"] + ("\n" + strings["admin"] if d.user.role == "admin" else ""),
        home,
    )


async def run():
    cfg = Settings()  # type: ignore[call-arg]
    api = API(cfg)
    bot = Bot(cfg.teloxide_token)
    strings = locale(cfg.language)
    storage = RedisStorage.from_url(cfg.redis_url) if cfg.redis_url else MemoryStorage()
    dp = Dispatcher(storage=storage)
    last: dict[int, float] = {}

    async def route(event: Message | CallbackQuery, state: FSMContext):
        if not event.from_user:
            return
        uid = event.from_user.id
        if time.monotonic() - last.get(uid, 0) < 0.45:
            if isinstance(event, CallbackQuery):
                await event.answer("Подождите секунду")
            return
        last[uid] = time.monotonic()
        try:
            await handle(event, state, bot, api, strings)
        except Exception as e:  # noqa: BLE001 - isolate each Telegram update
            log.warning("handler", error=type(e).__name__)
            text = (
                str(e)
                if isinstance(e, Rejected)
                else strings["offline" if isinstance(e, httpx.HTTPError) else "error"]
            )
            await bot.send_message(uid, text)

    dp.message.register(route)
    dp.callback_query.register(route)
    try:
        await dp.start_polling(bot)
    finally:
        await api.http.aclose()


if __name__ == "__main__":
    asyncio.run(run())
