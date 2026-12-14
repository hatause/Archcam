FROM rust:bookworm AS build
WORKDIR /src
COPY . .
RUN cargo build --locked --release -p campus
FROM debian:bookworm-slim
WORKDIR /app
COPY --from=build /src/target/release/campus .
COPY config config
CMD ["./campus"]
