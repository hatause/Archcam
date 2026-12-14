.PHONY: dev dev-local seed test lint e2e import-sample schema
dev:
	docker compose up --build
dev-local:
	cargo build --locked
	uv run --project bot python scripts/local.py
seed:
	cargo run --locked -- seed
test:
	cargo build --locked
	cargo test --locked
	uv run --project bot pytest -q bot
lint:
	cargo fmt -p campus --check
	cargo clippy -p campus -- -D warnings
	uv run --project bot ruff check bot
	uv run --project bot mypy --check-untyped-defs bot
e2e:
	cargo build --locked
	uv run --project bot python scripts/e2e.py
import-sample:
	uv run --project bot python scripts/import_sample.py
schema:
	cargo run -q -- schema > bot/openapi.json
	uv run --project bot datamodel-codegen --input bot/openapi.json --input-file-type openapi --output bot/generated.py --output-model-type pydantic_v2.BaseModel --target-python-version 3.12 --disable-timestamp --use-annotated
