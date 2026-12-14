from pathlib import Path
from unittest.mock import AsyncMock

import httpx
import pytest

from client import API, Settings
from events import deliver
from generated import Event
from main import locale


@pytest.mark.asyncio
async def test_target():
    bot = AsyncMock()
    e = Event(
        id=1,
        kind="booking_warning",
        room="A-101",
        recipient=33,
        booking=77,
        at_time=1,
        state="empty",
        confidence=1,
    )
    await deliver(bot, e, 1, locale("ru"))
    sent = bot.send_message.call_args
    assert sent.args[0] == 33
    assert (
        sent.kwargs["reply_markup"].inline_keyboard[0][0].callback_data == "extend 77"
    )
    e.kind = "camera_offline"
    e.recipient = 0
    await deliver(bot, e, 1, locale("ru"))
    assert bot.send_message.call_args.args[0] == 1


@pytest.mark.asyncio
async def test_transfer():
    data = (Path(__file__).parents[1] / "samples" / "schedule_sample.xlsx").read_bytes()

    def respond(req: httpx.Request):
        assert data in req.content
        return httpx.Response(
            200,
            json={
                "accepted": 150,
                "errors": [],
                "sha256": "test",
                "version": 1,
                "applied": True,
            },
        )

    api = API(Settings(superuser_id=1, internal_api_token="unit"))
    await api.http.aclose()
    async with httpx.AsyncClient(
        base_url="http://test", transport=httpx.MockTransport(respond)
    ) as fake:
        api.http = fake
        assert (await api.upload(1, "strict", data)).accepted == 150
