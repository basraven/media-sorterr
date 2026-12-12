# Build stage
FROM rust:1-alpine AS build
RUN apk add --no-cache build-base
WORKDIR /src
COPY Cargo.toml Cargo.lock ./
COPY crates ./crates
COPY ui ./ui
RUN cargo build --release --locked

# Runtime stage: no external services, FFmpeg, or Rust toolchain.
FROM alpine:3.20
RUN apk add --no-cache ca-certificates tzdata
COPY --from=build /src/target/release/media-sorterr /usr/local/bin/media-sorterr
RUN addgroup -S media && adduser -S -G media media \
    && mkdir -p /state /incoming /archive \
    && chown -R media:media /state /incoming /archive
USER media
EXPOSE 8787
VOLUME ["/state", "/incoming", "/archive"]
HEALTHCHECK --interval=30s --timeout=3s CMD wget -qO- http://127.0.0.1:8787/api/health >/dev/null || exit 1
ENTRYPOINT ["media-sorterr"]
CMD ["serve"]
