export type FunctionSpec = { type: string; values: string };

export type LightSnapshot = {
  id: string;
  name: string;
  ip?: string;
  version: string;
  online: boolean;
  hasKey: boolean;
  productId?: string;
  category?: string;
  dps: Record<string, string>;
  functions: Record<string, FunctionSpec>;
  state: Record<string, unknown>;
  rawDps: Record<string, unknown>;
};

export type Found = { id: string; ip: string; version: string; productKey?: string; lastSeen: number };

export type Status = {
  configured: boolean;
  session: boolean;
  hostIps: string[];
  port: number;
  discovered: Found[];
  devices: LightSnapshot[];
  party: PartyStatus;
  daylight: DaylightStatus;
  schedules: SchedulesStatus;
  weatherAttribution: { text: string; url: string };
};

export type PartyConfig = {
  intervalMs: number;
  hueMode: 'random' | 'palette';
  minHueDistance: number;
  palette: number[];
  paletteOrder: 'cycle' | 'shuffle';
  perLight: boolean;
  fade: boolean;
  brightness: number;
  saturation: number;
  restoreOnStop: boolean;
};

export type PartyStatus = { running: boolean; config: PartyConfig };

export type SkyPhase = 'noche' | 'astronomico' | 'nautico' | 'civil' | 'dorada' | 'dia';

export type DaylightConfig = {
  version: number;
  latitude: number;
  longitude: number;
  placeName: string;
  timezone: string;
  directWeight: number;
  useClouds: boolean;
  heavyClouds: boolean;
  extendedColour: boolean;
  minBrightness: number;
  maxBrightness: number;
  luxMin: number;
  luxMax: number;
  nightBehaviour: 'apagar' | 'calido' | 'fiel';
  nightCct: number;
  nightBrightness: number;
  nightLux: number;
  whiteMinK: number;
  whiteMaxK: number;
  intervalSec: number;
  transitionMs: number;
};

export type HourlyPoint = {
  time: number;
  temperature: number;
  cloudCover: number;
  weatherCode: number;
  precipitationProbability: number | null;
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
  place: { name: string; latitude: number; longitude: number; timezone: string; elevation: number; utcOffsetSeconds: number; timezoneAbbreviation: string; country?: string; admin1?: string };
  current: {
    time: number; temperature: number; apparentTemperature: number; cloudCover: number;
    weatherCode: number; isDay: boolean; precipitation: number; humidity: number; windSpeed: number;
  };
  hourly: HourlyPoint[];
  daily: DailyPoint[];
};

export type SunTimes = {
  sunrise: number | null; sunset: number | null; solarNoon: number;
  civilDawn: number | null; civilDusk: number | null;
  nauticalDawn: number | null; nauticalDusk: number | null;
  astronomicalDawn: number | null; astronomicalDusk: number | null;
  goldenMorning: number | null; goldenEvening: number | null;
};

export type DaylightStatus = {
  running: boolean;
  config: DaylightConfig;
  sky: { elevation: number; azimuth: number; at: number; cloudCover: number; illuminance: number; clearIlluminance: number; cct: number; phase: SkyPhase } | null;
  target: { on: boolean; mode: 'white' | 'colour'; cct: number; renderedCct: number; brightness: number; hsv: { h: number; s: number; v: number } | null; nightBlend: number } | null;
  sun: SunTimes | null;
  weather: WeatherSnapshot | null;
  weatherError: string | null;
  cloud: { value: number; source: 'radiacion' | 'pronostico' | 'sin datos' } | null;
  phaseLabel: string | null;
};

export type PreviewPoint = { at: number; cct: number; brightness: number; elevation: number; illuminance: number; on: boolean };

export type Place = { name: string; latitude: number; longitude: number; timezone: string; country?: string; admin1?: string };

export type SetupDevice = { id: string; name: string; hasKey: boolean };

export type Schedule = {
  id: string;
  enabled: boolean;
  action: 'on' | 'off';
  trigger: 'time' | 'sunrise' | 'sunset';
  /** "HH:MM", hora de la Mac */
  time: string;
  /** minutos antes (-) o después (+) del sol */
  offsetMin: number;
  /** 0 = domingo … 6 = sábado; vacío = una sola vez */
  days: number[];
  /** ids; vacío = todas */
  lights: string[];
  look: 'keep' | 'natural' | 'white';
  brightness: number;
  temperature: number;
  fadeMin: number;
  armedAt: number;
  last?: { at: number; ok: boolean; note: string };
  /** próxima vez que corre (ms), si está activo */
  next: number | null;
};

export type ScheduleDraft = Omit<Schedule, 'id' | 'armedAt' | 'last' | 'next'>;

export type SchedulesStatus = { schedules: Schedule[]; timezone: string };
