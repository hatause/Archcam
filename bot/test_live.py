import asyncio
import os
import sys
from pathlib import Path
from unittest.mock import AsyncMock

import pytest
from aiogram import Bot
from aiogram.types import CallbackQuery, Message

from client import API, Settings
from events import listen
from main import handle, locale


@pytest.mark.asyncio
async def test_live(tmp_path):
    exe = Path("target/debug/campus" + (".exe" if sys.platform == "win32" else ""))
    if not exe.exists():
        pytest.skip("cargo build first")
    url = "http://127.0.0.1:18101"
    token = os.urandom(20).hex()
    db = Path("target") / (token + ".db")
    env = dict(
        os.environ,
        CAMPUS_BIND="127.0.0.1:18101",
        CAMPUS_DB="sqlite://" + db.as_posix() + "?mode=rwc",
        SUPERUSER_ID="42",
        INTERNAL_API_TOKEN=token,
        DEBUG="true",
        WARN_SEC="3",
        NO_SHOW_SEC="5",
        OFFLINE_SEC="2",
    )
    api = API(Settings(superuser_id=42, internal_api_token=token, campus_url=url))
    bot = AsyncMock(spec=Bot)
    state = AsyncMock()
    strings = locale("ru")

    async def interact(command):
        user = {"id": 42, "first_name": "test", "is_bot": False}
        msg = Message.model_validate(
            {
                "message_id": 1,
                "date": 1000,
                "chat": {"id": 42, "type": "private"},
                "from": user,
                "text": command,
            },
            context={"bot": bot},
        )
        ev = (
            msg
            if command.startswith("/")
            else CallbackQuery.model_validate(
                {
                    "id": "123",
                    "from": user,
                    "chat_instance": "1",
                    "message": msg,
                    "data": command,
                },
                context={"bot": bot},
            )
        )
        await handle(ev, state, bot, api, strings)
        return bot.call_args.args[0]

    proc = await asyncio.create_subprocess_exec(str(exe), env=env)
    worker = asyncio.create_task(listen(api, bot, strings, tmp_path / "events.cursor"))
    try:
        await asyncio.sleep(3)
        for command in [
            "/start",
            "/find",
            "floor A",
            "rooms A 1",
            "room A-101 80",
            "/book 80 A-101",
        ]:
            result = await interact(command)
            assert result.reply_markup
        confirm = result.reply_markup.inline_keyboard[0][0].callback_data
        await interact(confirm)
        await interact(confirm)
        active = await api.mine(42)
        assert len(active) == 1
        assert "Отменить" in str((await interact("/mybook")).reply_markup)
        await asyncio.sleep(7)
        assert not await api.mine(42)
        assert "неявки" in str(bot.send_message.call_args_list)
        proc.terminate()
        await asyncio.wait_for(proc.wait(), timeout=5)
        await asyncio.sleep(1)
        proc = await asyncio.create_subprocess_exec(str(exe), env=env)
        await asyncio.sleep(3)
        await api.request(42, "debug", "POST", json={"room": "A-101", "people": -1})
        await asyncio.sleep(4)
        assert "Нет сигнала" in str(bot.send_message.call_args_list)
        import io

        bot.download.return_value = io.BytesIO(
            Path("samples/schedule_sample.xlsx").read_bytes()
        )
        state.get_data.return_value = {"document": "sample"}
        assert "150" in (await interact("import strict")).text
        bot.download.return_value = io.BytesIO(
            Path("samples/schedule_broken.xlsx").read_bytes()
        )
        report = (await interact("import preview")).text
        assert "ошибок 5" in report and "строка 3" in report
    finally:
        worker.cancel()
        await asyncio.gather(worker, return_exceptions=True)
        proc.terminate()
        await asyncio.wait_for(proc.wait(), timeout=5)
        await api.http.aclose()
        db.unlink(missing_ok=True)
