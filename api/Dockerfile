# สร้างไบนารี Rust แล้วย้ายไปอิมเมจเล็กสำหรับรันจริง
FROM rust:1-slim-bookworm AS build
WORKDIR /app
COPY Cargo.toml Cargo.lock* ./
COPY migrations ./migrations
COPY src ./src
RUN --mount=type=cache,target=/usr/local/cargo/registry --mount=type=cache,target=/app/target \
    cargo build --release && cp target/release/kg-ot-api /kg-ot-api

FROM debian:bookworm-slim
RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates && rm -rf /var/lib/apt/lists/* \
    && useradd -r -u 10001 app && mkdir /data && chown app /data
COPY --from=build /kg-ot-api /usr/local/bin/kg-ot-api
USER app
ENV PORT=8096 OT_DATA_DIR=/data
VOLUME /data
EXPOSE 8096
CMD ["kg-ot-api"]
