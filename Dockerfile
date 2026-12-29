# Multi-stage build for online web server deployment
FROM rust:1.85-bookworm AS builder

WORKDIR /app
COPY Cargo.toml Cargo.lock ./
COPY src ./src
RUN cargo build --release

FROM debian:bookworm-slim
LABEL org.opencontainers.image.licenses="LicenseRef-MITNC-1.0"

RUN apt-get update && apt-get install -y --no-install-recommends \
    ca-certificates \
    sqlite3 \
    fonts-wqy-zenhei \
    fonts-dejavu-core \
    && rm -rf /var/lib/apt/lists/*

WORKDIR /app
COPY --from=builder /app/target/release/mun-delegate-management /app/mun-delegate-management
COPY static ./static
COPY .env.example ./.env.example

RUN mkdir -p /app/data /app/uploads

ENV HOST=0.0.0.0
ENV PORT=8080
ENV DATABASE_PATH=/app/data/mun.db
ENV UPLOAD_DIR=/app/uploads

EXPOSE 8080

CMD ["/app/mun-delegate-management"]
