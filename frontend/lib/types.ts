export type Source = 'ikman' | 'riyasewana' | 'sarathiads'
export type BodyType = '4x4' | 'double_cab' | 'suv'
export type FuelType = 'petrol' | 'diesel' | 'hybrid' | 'electric'
export type ListingStatus = 'active' | 'expired' | 'removed'
export type Transmission = 'manual' | 'automatic'
export type SortOption = 'price_asc' | 'price_desc' | 'newest'

export interface Listing {
  id: string
  source: Source
  source_url: string
  title: string
  body_type: BodyType | null
  make: string | null
  model: string | null
  year: number | null
  price_lkr: number | null
  mileage_km: number | null
  fuel_type: FuelType | null
  transmission: Transmission | null
  condition: string | null
  district: string | null
  /** Town as written by the seller (more specific than district). */
  location: string | null
  description: string | null
  image_urls: string[]
  /** When 70SL first found the ad. */
  scraped_at: string
  updated_at: string
  /** When the seller posted the ad, if the source says. */
  posted_at: string | null
  /** When the ad was last confirmed live on its source site. */
  last_seen_at: string | null
  is_active: boolean
  status: ListingStatus
}

export interface PaginatedResponse {
  items: Listing[]
  total: number
  page: number
  page_size: number
  pages: number
}

export interface ListingFilters {
  body_type?: string
  make?: string
  model?: string
  year_min?: string
  year_max?: string
  price_min?: string
  price_max?: string
  district?: string
  fuel_type?: string
  transmission?: string
  source?: string
  sort?: string
  page?: string
  page_size?: string
}

export interface DistrictCentroid {
  name: string
  lat: number
  lng: number
}
