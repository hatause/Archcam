FROM ghcr.io/astral-sh/uv:python3.13-bookworm-slim
WORKDIR /app
COPY . .
RUN uv sync --frozen --no-dev
CMD [".venv/bin/python","main.py"]
