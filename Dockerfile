FROM rust:1.100.1-alpine3.24 AS build

RUN apk add --no-cache build-base
WORKDIR /src
COPY Cargo.toml Cargo.lock ./
COPY crates/ ./crates/
RUN RUSTFLAGS="-C target-feature=+crt-static" \
    cargo build --locked --release --target x86_64-unknown-linux-musl -p goldsrc-server

FROM scratch

LABEL org.opencontainers.image.source="https://github.com/Rust-CS/hlds-beta" \
      org.opencontainers.image.description="GoldRust dedicated Counter-Strike 1.6 server" \
      org.opencontainers.image.licenses="MIT OR Apache-2.0"

WORKDIR /app
COPY --from=build /src/target/x86_64-unknown-linux-musl/release/goldsrc-server /app/goldsrc-server
COPY server.windows.100.toml /app/server.toml
COPY examples/pawn/goldrust_demo.amxx /app/goldrust_demo.amxx
COPY LICENSE-MIT LICENSE-APACHE /app/licenses/

USER 10001:10001
EXPOSE 27015/udp
ENTRYPOINT ["/app/goldsrc-server"]
CMD ["--config", "/app/server.toml", "--basedir", "/game", "--set", "server.address=0.0.0.0:27015"]
