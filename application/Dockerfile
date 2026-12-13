FROM rust:bookworm AS build
WORKDIR /code
COPY . .
RUN cargo build --locked --release -p aitutor --no-default-features --bin server && cargo build --locked --release -p aitutor-bot
FROM debian:bookworm-slim
COPY --from=build /code/target/release/server /code/target/release/aitutor-bot /usr/local/bin/
USER 65534
CMD ["server"]
