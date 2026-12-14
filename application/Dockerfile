FROM rust:bookworm AS build
WORKDIR /code
COPY . .
RUN cargo build --locked --release -p aitutor --no-default-features --bin server
FROM debian:bookworm-slim
COPY --from=build /code/target/release/server /usr/local/bin/
USER 65534
CMD ["server"]
