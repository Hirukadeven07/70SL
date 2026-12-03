# Build context: repository root.
#   docker build -f crates/api/Dockerfile -t 70sl-api .
FROM rust:1-slim-bookworm AS build
WORKDIR /src
COPY Cargo.toml Cargo.lock ./
COPY crates ./crates
RUN cargo build --release --locked -p sl70-api \
    && cp target/release/sl70-api /usr/local/bin/sl70-api

# Distroless: glibc + CA certificates, no shell, runs as uid 65532.
FROM gcr.io/distroless/cc-debian12:nonroot
COPY --from=build /usr/local/bin/sl70-api /usr/local/bin/sl70-api
ENV PORT=8000
EXPOSE 8000
ENTRYPOINT ["/usr/local/bin/sl70-api"]
