import { headers } from 'next/headers'
import type { ListingFilters, PaginatedResponse } from './types'

// The site renders on the server, so the API is only ever called from here.
// API_URL is read at runtime (set it in the Vercel project's environment
// variables); NEXT_PUBLIC_API_URL is still accepted for older setups.
const API_URL = (
  process.env.API_URL ||
  process.env.NEXT_PUBLIC_API_URL ||
  'http://localhost:8000'
).replace(/\/+$/, '')

// Shared secret that lets the API rate-limit per visitor rather than per
// frontend server (see INTERNAL_API_KEY in .env.example). Never exposed to
// the browser: no NEXT_PUBLIC_ prefix.
const INTERNAL_API_KEY = process.env.INTERNAL_API_KEY

/** The visitor's IP as reported by Vercel's edge (or any proxy in front). */
function visitorIp(): string | undefined {
  try {
    const h = headers()
    const ip =
      h.get('x-real-ip') ?? h.get('x-forwarded-for')?.split(',')[0]?.trim()
    return ip || undefined
  } catch {
    // Called outside a request (e.g. at build time).
    return undefined
  }
}

function apiHeaders(): HeadersInit {
  const out: Record<string, string> = { accept: 'application/json' }
  const ip = visitorIp()
  if (INTERNAL_API_KEY && ip) {
    out['x-sl70-internal-key'] = INTERNAL_API_KEY
    out['x-sl70-client-ip'] = ip
  }
  return out
}

export async function fetchListings(
  filters: ListingFilters
): Promise<PaginatedResponse | null> {
  const params = new URLSearchParams()
  for (const [key, value] of Object.entries(filters)) {
    if (value !== undefined && value !== '') params.set(key, String(value))
  }

  try {
    const res = await fetch(`${API_URL}/listings?${params.toString()}`, {
      cache: 'no-store',
      headers: apiHeaders(),
      // A cold API function plus a Firestore read fits well inside this.
      signal: AbortSignal.timeout(15_000),
    })
    if (!res.ok) return null
    return (await res.json()) as PaginatedResponse
  } catch {
    return null
  }
}
