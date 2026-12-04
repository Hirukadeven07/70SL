<div align="center">

<!-- Place your banner image at assets/banner.png -->
<img src="assets/banner.png" alt="70SL Banner" width="100%" />
<br/>

[![Hosting](https://img.shields.io/badge/Hosted%20on-Vercel-black?style=flat-square&logo=vercel)](#deploying-to-vercel)
[![License](https://img.shields.io/badge/License-MIT-green?style=flat-square)](LICENSE)
[![Rust](https://img.shields.io/badge/Rust-2021-orange?style=flat-square)](https://www.rust-lang.org/)
[![Stars](https://img.shields.io/github/stars/Hirukadeven07/70SL?style=flat-square)](https://github.com/Hirukadeven07/70SL/stargazers)
[![Next.js](https://img.shields.io/badge/Next.js-14-black?style=flat-square)](https://nextjs.org/)
[![Firebase](https://img.shields.io/badge/Firebase-Firestore-orange?style=flat-square)](https://firebase.google.com/)

</div>

---

**A full-stack scraper and search platform for 4x4 SUV and double-cab pickup truck listings in Sri Lanka.**

Aggregates vehicle listings from [ikman.lk](https://www.ikman.lk), [riyasewana.com](https://riyasewana.com), and [sarathiads.lk](https://www.sarathiads.lk) with Rust scrapers running on Cloud Run Jobs. Listings are normalised, deduplicated, tracked through their lifecycle (current / expired / removed) and stored in Firestore, then served by a Rust (axum) API to a Next.js frontend with filtering and a map view. The website and the API both run on [Vercel](#deploying-to-vercel).

---

## Architecture

```
Cloud Scheduler → Cloud Run Jobs ──→ Firestore ──→ API (axum)  ──→ Next.js website
                  (sl70-scraper)                   Vercel Function   Vercel
```

| Crate | What it does |
|-------|--------------|
| `crates/core` | Listing model, price/mileage/year parsing, relevance + body-type rules, town → district mapping |
| `crates/store` | `ListingStore` trait with Firestore and in-memory implementations |
| `crates/scraper` | `sl70-scraper` CLI: site scrapers, scrape pipeline, cleanup and seed tools |
| `crates/api` | The axum API (router, filters, cache, rate limits) and the `sl70-api` server binary |
| `crates/vercel` + `api/handler.rs` | Runs the same API as a Vercel Function (Vercel's Rust runtime) |

---

## How current and old ads are told apart

Every listing has a `status` of `active`, `expired` or `removed`. Only `active` listings are served.

1. **Discovery.** Each run walks the site's search pages. Any ad found there is live now, so its `last_seen_at` is refreshed and it is reactivated if it had been marked inactive.
2. **Detail pages** are fetched for ads that are new, changed (price or mileage differs from what is stored), incomplete, or not refreshed for 7 days. They give the seller's posting date (`posted_at`) and, on ikman, the date the ad will be taken down (`expires_at`).
3. **Sweep.** Active ads that discovery did *not* see are re-checked on their own page, oldest first. If the page returns HTTP 404/410, redirects away, shows an "ad removed" page, has a non-published status, or the ad has become a "wanted" post, the listing becomes `removed`. If the ad is still live (it was just outside the pages we walk), it is kept.
4. **Expiry.** A listing whose published expiry date has passed becomes `expired`. So does one that has not been confirmed live for 14 days (`SCRAPER_STALE_DAYS`).

Safety rails:
- Anti-bot or rate-limit pages (Cloudflare 403, 429) stop that source's run. They are never worked around.
- A page that cannot be understood never deactivates a listing.
- If most detail pages in a run fail to parse (the site was redesigned), the sweep is skipped.

"Newest first" sorts by the seller's posting date, and each card shows how long ago the ad was posted.

---

## Features

- Scrapes 4x4s, SUVs and double-cab pickups from three Sri Lankan listing sites over plain HTTP (no headless browser)
- Rejects spare parts, rentals, hire services, "wanted" ads, leasing offers and toys
- Classifies body type from the title, model and the site's category (e.g. Prado → 4x4, Hilux → double cab)
- Maps towns to the 25 districts for filtering and the map
- Document IDs are derived from the listing URL, so the same ad is never stored twice
- Filtering by body type, make, model, year range, price range, district, fuel type, transmission and source
- Map view (Leaflet) by district, and a similar-listings endpoint
- Per-client rate limiting; the API reuses a 60-second snapshot of active listings, so most requests do not hit Firestore

---

## Stack

| Layer     | Technology |
|-----------|------------|
| Scraper   | Rust, reqwest, scraper (html5ever), Cloud Run Jobs |
| Schedule  | Cloud Scheduler |
| DB        | Firestore (`firestore` crate, gRPC) |
| API       | Rust, axum 0.8, tower-http |
| Frontend  | Next.js 14 (App Router), Tailwind CSS 3, Leaflet |
| Hosting   | Vercel (website + API), Google Cloud Run Jobs (scraper) |

---

## Getting Started

### Prerequisites

- Rust (stable, 1.91+): `rustup update stable`
- Node.js 18+
- Docker & Docker Compose (optional; for the Firebase emulator)
- A Firebase project with Firestore enabled (for production)

### Local development

```bash
git clone https://github.com/Hirukadeven07/70SL.git
cd 70SL
cp .env.example .env

# Firestore emulator + API
docker compose up -d
docker compose run --rm scraper seed            # sample listings
docker compose run --rm scraper --source ikman  # or a real scrape

# Frontend
cd frontend && npm install && npm run dev
```

The API runs at `http://localhost:8000` and the frontend at `http://localhost:3000`.

To run the API and scraper without Docker:

```bash
export FIRESTORE_EMULATOR_HOST=localhost:8080 GOOGLE_CLOUD_PROJECT=demo-70sl
cargo run -p sl70-api
cargo run -p sl70-scraper -- scrape --source ikman
```

To try a scraper without any database, which prints what it found:

```bash
cargo run -p sl70-scraper -- scrape --source ikman --memory --max-pages 1
```

### Tests

```bash
cargo test --workspace                 # unit, parser fixture, lifecycle and API tests
cargo clippy --workspace --all-targets -- -D warnings

# Firestore round-trip against the emulator
firebase emulators:exec --only firestore --project demo-70sl \
  "cargo test -p sl70-store --test firestore_emulator"
```

Parser tests use real pages captured from the sites (`crates/scraper/tests/fixtures`, contact details removed). If a site changes its layout, save a fresh copy of the page there and update the test.

---

## Scraper CLI

```
sl70-scraper scrape [--source ikman|riyasewana|sarathiads] [--dry-run] [--memory]
                    [--delay 3] [--max-pages 20] [--max-details 400]
                    [--verify-budget 300] [--stale-days 14]
sl70-scraper cleanup [--dry-run] [--hard]   # deactivate/delete stored junk (parts, rentals, ...)
sl70-scraper seed [--wipe]                  # sample listings for local dev
sl70-scraper --source ikman                 # shorthand for `scrape --source ikman`
```

The job exits with a non-zero status when a source returned nothing or a run was aborted, so failures show up in Cloud Run.

---

## Environment Variables

See [`.env.example`](.env.example). The main ones:

```ini
GOOGLE_CLOUD_PROJECT=your-firebase-project-id
GOOGLE_APPLICATION_CREDENTIALS=./service-account.json      # key file, or…
GOOGLE_APPLICATION_CREDENTIALS_JSON=<base64 key JSON>       # …base64 key (Vercel)
INTERNAL_API_KEY=<random secret>                            # same value in API + frontend
CORS_ORIGINS=http://localhost:3000
API_URL=http://localhost:8000                               # frontend → API
```

---

## API Endpoints

| Method | Endpoint | Description |
|--------|----------|-------------|
| `GET` | `/listings` | List and filter active listings: `body_type`, `make`, `model`, `year_min`, `year_max`, `price_min`, `price_max`, `district`, `fuel_type`, `transmission`, `source`, `sort` (`newest`, `price_asc`, `price_desc`), `page`, `page_size` (max 50) |
| `GET` | `/listings/{id}` | A single active listing |
| `GET` | `/listings/{id}/similar` | Up to 5 active listings with the same body type and make |
| `GET` | `/health` | Database connectivity check |

Listings include `status`, `posted_at`, `last_seen_at`, `location` and `condition` in addition to the original fields. Invalid parameters return `422` with `{"detail": …}`.

---

## Deploying to Vercel

The website and the API deploy from this one repository as **two Vercel projects**. Create both from *Add New → Project → Import* on the same GitHub repo.

### 1. API project

| Setting | Value |
|---|---|
| Root Directory | `.` (repository root) |
| Framework Preset | Other |
| Build / Output settings | leave empty: [`vercel.json`](vercel.json) builds `api/handler.rs` with Vercel's Rust runtime |

Environment variables:

| Variable | Value |
|---|---|
| `GOOGLE_CLOUD_PROJECT` | your Firebase project ID |
| `GOOGLE_APPLICATION_CREDENTIALS_JSON` | the service-account key, base64-encoded: `base64 -w0 service-account.json` |
| `INTERNAL_API_KEY` | a random secret (`openssl rand -hex 32`), shared with the website |
| `CORS_ORIGINS` | optional; browser origins allowed to call the API |

Every path (`/health`, `/listings`, …) is served by the one Rust function. After deploying, open `https://<api-project>.vercel.app/health`; it should return `{"status":"ok"}`.

### 2. Website project

| Setting | Value |
|---|---|
| Root Directory | `frontend` |
| Framework Preset | Next.js (detected automatically) |

Environment variables:

| Variable | Value |
|---|---|
| `API_URL` | the API project's URL, e.g. `https://70sl-api.vercel.app` |
| `INTERNAL_API_KEY` | the same secret as in the API project |

Pages are rendered on the server, so the browser never calls the API directly and no CORS setup is needed. With `INTERNAL_API_KEY` set on both sides, the website passes on each visitor's IP, so rate limits apply per visitor rather than to the website as a whole.

### Scraper

The scraper runs for longer than a web request is allowed to, so it stays a scheduled container job on Google Cloud Run (see [`infra/cloud_scheduler.yaml`](infra/cloud_scheduler.yaml)):

```bash
docker build -f crates/scraper/Dockerfile -t gcr.io/PROJECT_ID/70sl-scraper .
docker push gcr.io/PROJECT_ID/70sl-scraper
gcloud run jobs create scraper-ikman --image gcr.io/PROJECT_ID/70sl-scraper \
  --args="--source,ikman" --task-timeout=2h --region us-central1
```

After the first deploy, run `sl70-scraper cleanup --dry-run` and then `sl70-scraper cleanup` once. This retires junk listings that the old scraper stored (parts, rentals, wanted ads).

### Self-hosting the API

`crates/api/Dockerfile` still builds a standalone `sl70-api` server (listens on `$PORT`) for Docker Compose or any container host:

```bash
docker build -f crates/api/Dockerfile -t 70sl-api .
```

---

## Project Structure

```
70SL/
├── crates/
│   ├── core/       # domain model + pure rules (parsing, relevance, districts)
│   ├── store/      # Firestore / in-memory storage
│   ├── scraper/    # site scrapers, lifecycle pipeline, CLI (+ tests/fixtures)
│   ├── api/        # axum HTTP API + standalone server
│   └── vercel/     # Vercel Function glue
├── api/handler.rs  # Vercel Function entry point (see vercel.json)
├── frontend/       # Next.js app (App Router)
├── infra/          # Cloud Scheduler job definitions
├── assets/         # Banner and logo
└── docker-compose.yml
```

---

## License

This project is licensed under the [MIT License](LICENSE).
