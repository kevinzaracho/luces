/**
 * Clima desde Open-Meteo (sin API key, uso no comercial).
 * Cachea en memoria, sobrevive a errores devolviendo el último dato bueno y
 * redondea las coordenadas a 2 decimales (~1 km) antes de salir a internet.
 */

const FORECAST_URL = 'https://api.open-meteo.com/v1/forecast';
const GEOCODE_URL = 'https://geocoding-api.open-meteo.com/v1/search';
const TTL_MS = 15 * 60_000;
const RETRY_MS = 60_000;
const TIMEOUT_MS = 12_000;

export type Place = {
  name: string;
  latitude: number;
  longitude: number;
  timezone: string;
  country?: string;
  admin1?: string;
};

export type HourlyPoint = {
  /** Epoch en milisegundos (se pide unixtime: el ISO "local ingenuo" de Open-Meteo se parsea mal). */
  time: number;
  temperature: number;
  cloudCover: number;
  weatherCode: number;
  precipitationProbability: number | null;
  /** Irradiancia global horizontal (W/m²) y la que habría sin atmósfera: su cociente delata las nubes. */
  shortwave: number | null;
  terrestrial: number | null;
};
export type DailyPoint = {
  date: number;
  weatherCode: number;
  tempMax: number;
  tempMin: number;
  sunrise: number;
  sunset: number;
  uvIndexMax: number | null;
  precipitationProbabilityMax: number | null;
};

export type WeatherSnapshot = {
  fetchedAt: number;
  place: Place & { elevation: number; utcOffsetSeconds: number; timezoneAbbreviation: string };
  current: {
    time: number;
    temperature: number;
    apparentTemperature: number;
    cloudCover: number;
    weatherCode: number;
    isDay: boolean;
    precipitation: number;
    humidity: number;
    windSpeed: number;
  };
  hourly: HourlyPoint[];
  daily: DailyPoint[];
};

export class WeatherError extends Error {}

const round2 = (n: number) => Math.round(n * 100) / 100;

async function getJson(url: string): Promise<unknown> {
  const res = await fetch(url, { signal: AbortSignal.timeout(TIMEOUT_MS), headers: { 'User-Agent': 'luces/0.1 (uso personal)' } });
  if (!res.ok) throw new WeatherError(`Open-Meteo respondió ${res.status}`);
  const json = (await res.json()) as { error?: boolean; reason?: string };
  if (json.error) throw new WeatherError(json.reason ?? 'error de Open-Meteo');
  return json;
}

export async function searchPlaces(query: string, count = 6): Promise<Place[]> {
  const q = query.trim();
  if (q.length < 2) return [];
  const url = `${GEOCODE_URL}?name=${encodeURIComponent(q)}&count=${count}&language=es&format=json`;
  const json = (await getJson(url)) as { results?: { name: string; latitude: number; longitude: number; timezone: string; country?: string; admin1?: string }[] };
  return (json.results ?? []).map((r) => ({
    name: r.name,
    latitude: round2(r.latitude),
    longitude: round2(r.longitude),
    timezone: r.timezone,
    country: r.country,
    admin1: r.admin1,
  }));
}

type ForecastResponse = {
  timezone: string;
  timezone_abbreviation: string;
  utc_offset_seconds: number;
  elevation: number;
  current: Record<string, number | string>;
  hourly: {
    time: number[];
    temperature_2m: number[];
    cloud_cover: number[];
    weather_code: number[];
    precipitation_probability: (number | null)[];
    shortwave_radiation: (number | null)[];
    terrestrial_radiation: (number | null)[];
  };
  daily: {
    time: number[];
    weather_code: number[];
    temperature_2m_max: number[];
    temperature_2m_min: number[];
    sunrise: number[];
    sunset: number[];
    uv_index_max: (number | null)[];
    precipitation_probability_max: (number | null)[];
  };
};

export async function fetchWeather(place: Place): Promise<WeatherSnapshot> {
  const params = new URLSearchParams({
    latitude: String(round2(place.latitude)),
    longitude: String(round2(place.longitude)),
    current: 'temperature_2m,apparent_temperature,cloud_cover,weather_code,is_day,precipitation,relative_humidity_2m,wind_speed_10m',
    hourly: 'temperature_2m,cloud_cover,weather_code,precipitation_probability,shortwave_radiation,terrestrial_radiation',
    daily: 'weather_code,temperature_2m_max,temperature_2m_min,sunrise,sunset,uv_index_max,precipitation_probability_max',
    timezone: 'auto',
    forecast_days: '3',
    timeformat: 'unixtime',
  });
  const r = (await getJson(`${FORECAST_URL}?${params}`)) as ForecastResponse;
  const c = r.current;
  return {
    fetchedAt: Date.now(),
    place: {
      ...place,
      latitude: round2(place.latitude),
      longitude: round2(place.longitude),
      timezone: r.timezone,
      elevation: r.elevation,
      utcOffsetSeconds: r.utc_offset_seconds,
      timezoneAbbreviation: r.timezone_abbreviation,
    },
    current: {
      time: Number(c.time) * 1000,
      temperature: Number(c.temperature_2m),
      apparentTemperature: Number(c.apparent_temperature),
      cloudCover: Number(c.cloud_cover),
      weatherCode: Number(c.weather_code),
      isDay: Number(c.is_day) === 1,
      precipitation: Number(c.precipitation),
      humidity: Number(c.relative_humidity_2m),
      windSpeed: Number(c.wind_speed_10m),
    },
    hourly: r.hourly.time.map((time, i) => ({
      time: time * 1000,
      temperature: r.hourly.temperature_2m[i],
      cloudCover: r.hourly.cloud_cover[i],
      weatherCode: r.hourly.weather_code[i],
      precipitationProbability: r.hourly.precipitation_probability?.[i] ?? null,
      shortwave: r.hourly.shortwave_radiation?.[i] ?? null,
      terrestrial: r.hourly.terrestrial_radiation?.[i] ?? null,
    })),
    daily: r.daily.time.map((date, i) => ({
      date: date * 1000,
      weatherCode: r.daily.weather_code[i],
      tempMax: r.daily.temperature_2m_max[i],
      tempMin: r.daily.temperature_2m_min[i],
      sunrise: r.daily.sunrise[i] * 1000,
      sunset: r.daily.sunset[i] * 1000,
      uvIndexMax: r.daily.uv_index_max?.[i] ?? null,
      precipitationProbabilityMax: r.daily.precipitation_probability_max?.[i] ?? null,
    })),
  };
}

/** Caché con TTL: si la red falla devuelve el último dato bueno y reintenta más tarde. */
export class WeatherCache {
  private snapshot: WeatherSnapshot | null = null;
  private key = '';
  private inflight: Promise<WeatherSnapshot> | null = null;
  private nextRetry = 0;
  lastError: string | null = null;

  get cached(): WeatherSnapshot | null {
    return this.snapshot;
  }

  get stale(): boolean {
    return !this.snapshot || Date.now() - this.snapshot.fetchedAt > TTL_MS;
  }

  invalidate() {
    this.snapshot = null;
    this.nextRetry = 0;
  }

  async get(place: Place, force = false): Promise<WeatherSnapshot | null> {
    const key = `${round2(place.latitude)},${round2(place.longitude)}`;
    if (key !== this.key) {
      this.key = key;
      this.snapshot = null;
      this.nextRetry = 0;
    }
    if (!force && !this.stale) return this.snapshot;
    if (this.inflight) return this.inflight;
    if (!force && Date.now() < this.nextRetry) return this.snapshot;

    this.inflight = fetchWeather(place);
    try {
      this.snapshot = await this.inflight;
      this.lastError = null;
      this.nextRetry = 0;
      return this.snapshot;
    } catch (e) {
      this.lastError = (e as Error).message;
      this.nextRetry = Date.now() + RETRY_MS;
      return this.snapshot; // puede ser null la primera vez
    } finally {
      this.inflight = null;
    }
  }
}

/** Códigos WMO usados por Open-Meteo. */
export const WMO: Record<number, { es: string; icon: string }> = {
  0: { es: 'Despejado', icon: 'sun' },
  1: { es: 'Mayormente despejado', icon: 'sun' },
  2: { es: 'Parcialmente nublado', icon: 'cloud-sun' },
  3: { es: 'Nublado', icon: 'cloud' },
  45: { es: 'Niebla', icon: 'fog' },
  48: { es: 'Niebla con escarcha', icon: 'fog' },
  51: { es: 'Llovizna leve', icon: 'drizzle' },
  53: { es: 'Llovizna', icon: 'drizzle' },
  55: { es: 'Llovizna intensa', icon: 'drizzle' },
  56: { es: 'Llovizna helada', icon: 'drizzle' },
  57: { es: 'Llovizna helada intensa', icon: 'drizzle' },
  61: { es: 'Lluvia leve', icon: 'rain' },
  63: { es: 'Lluvia', icon: 'rain' },
  65: { es: 'Lluvia fuerte', icon: 'rain' },
  66: { es: 'Lluvia helada', icon: 'rain' },
  67: { es: 'Lluvia helada fuerte', icon: 'rain' },
  71: { es: 'Nevada leve', icon: 'snow' },
  73: { es: 'Nevada', icon: 'snow' },
  75: { es: 'Nevada fuerte', icon: 'snow' },
  77: { es: 'Cellisca', icon: 'snow' },
  80: { es: 'Chaparrones leves', icon: 'rain' },
  81: { es: 'Chaparrones', icon: 'rain' },
  82: { es: 'Chaparrones fuertes', icon: 'rain' },
  85: { es: 'Chaparrones de nieve', icon: 'snow' },
  86: { es: 'Chaparrones de nieve fuertes', icon: 'snow' },
  95: { es: 'Tormenta', icon: 'storm' },
  96: { es: 'Tormenta con granizo', icon: 'storm' },
  99: { es: 'Tormenta con granizo fuerte', icon: 'storm' },
};

/** Los datos son CC-BY 4.0: hay que atribuirlos. */
export const WEATHER_ATTRIBUTION = { text: 'Datos del clima por Open-Meteo.com', url: 'https://open-meteo.com/' };

/**
 * Nubosidad interpolada entre las horas del pronóstico. El porcentaje crudo salta de golpe
 * (25 → 75 en un paso) y eso se ve como un tirón en las luces.
 */
export function cloudAt(snapshot: WeatherSnapshot, atMs: number): number | null {
  const h = snapshot.hourly;
  if (!h.length) return null;
  if (atMs <= h[0].time) return h[0].cloudCover / 100;
  const last = h[h.length - 1];
  if (atMs >= last.time) return last.cloudCover / 100;
  for (let i = 1; i < h.length; i++) {
    if (atMs <= h[i].time) {
      const a = h[i - 1];
      const b = h[i];
      const t = (atMs - a.time) / (b.time - a.time);
      return (a.cloudCover + (b.cloudCover - a.cloudCover) * t) / 100 || 0;
    }
  }
  return last.cloudCover / 100;
}

/** Irradiancia global horizontal interpolada (W/m²), o null si no vino. */
export function shortwaveAt(snapshot: WeatherSnapshot, atMs: number): number | null {
  const h = snapshot.hourly.filter((p) => p.shortwave !== null);
  if (h.length < 2) return null;
  if (atMs <= h[0].time) return h[0].shortwave;
  const last = h[h.length - 1];
  if (atMs >= last.time) return last.shortwave;
  for (let i = 1; i < h.length; i++) {
    if (atMs <= h[i].time) {
      const a = h[i - 1];
      const b = h[i];
      const t = (atMs - a.time) / (b.time - a.time);
      return a.shortwave! + (b.shortwave! - a.shortwave!) * t;
    }
  }
  return last.shortwave;
}

export function describeWeather(code: number): { es: string; icon: string } {
  return WMO[code] ?? { es: 'Sin datos', icon: 'cloud' };
}
