# Build context: repository root.
#   docker build -f crates/scraper/Dockerfile -t 70sl-scraper .
FROM rust:1-slim-bookworm AS build
WORKDIR /src
COPY Cargo.toml Cargo.lock ./
COPY crates ./crates
RUN cargo build --release --locked -p sl70-scraper \
    && cp target/release/sl70-scraper /usr/local/bin/sl70-scraper

# Distroless: glibc + CA certificates, no shell, runs as uid 65532.
FROM gcr.io/distroless/cc-debian12:nonroot
COPY --from=build /usr/local/bin/sl70-scraper /usr/local/bin/sl70-scraper
# Cloud Run Job args such as `--source ikman` select one site; no args = all.
ENTRYPOINT ["/usr/local/bin/sl70-scraper"]
