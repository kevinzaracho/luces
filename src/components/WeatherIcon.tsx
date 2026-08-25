import { Cloud, CloudDrizzle, CloudFog, CloudLightning, CloudRain, CloudSnow, CloudSun, Sun } from 'lucide-react';

const WMO: Record<number, { es: string; Icon: typeof Sun }> = {
  0: { es: 'Despejado', Icon: Sun },
  1: { es: 'Mayormente despejado', Icon: Sun },
  2: { es: 'Parcialmente nublado', Icon: CloudSun },
  3: { es: 'Nublado', Icon: Cloud },
  45: { es: 'Niebla', Icon: CloudFog },
  48: { es: 'Niebla con escarcha', Icon: CloudFog },
  51: { es: 'Llovizna leve', Icon: CloudDrizzle },
  53: { es: 'Llovizna', Icon: CloudDrizzle },
  55: { es: 'Llovizna intensa', Icon: CloudDrizzle },
  56: { es: 'Llovizna helada', Icon: CloudDrizzle },
  57: { es: 'Llovizna helada intensa', Icon: CloudDrizzle },
  61: { es: 'Lluvia leve', Icon: CloudRain },
  63: { es: 'Lluvia', Icon: CloudRain },
  65: { es: 'Lluvia fuerte', Icon: CloudRain },
  66: { es: 'Lluvia helada', Icon: CloudRain },
  67: { es: 'Lluvia helada fuerte', Icon: CloudRain },
  71: { es: 'Nevada leve', Icon: CloudSnow },
  73: { es: 'Nevada', Icon: CloudSnow },
  75: { es: 'Nevada fuerte', Icon: CloudSnow },
  77: { es: 'Cellisca', Icon: CloudSnow },
  80: { es: 'Chaparrones leves', Icon: CloudRain },
  81: { es: 'Chaparrones', Icon: CloudRain },
  82: { es: 'Chaparrones fuertes', Icon: CloudRain },
  85: { es: 'Chaparrones de nieve', Icon: CloudSnow },
  86: { es: 'Chaparrones de nieve fuertes', Icon: CloudSnow },
  95: { es: 'Tormenta', Icon: CloudLightning },
  96: { es: 'Tormenta con granizo', Icon: CloudLightning },
  99: { es: 'Tormenta con granizo fuerte', Icon: CloudLightning },
};

export function describeWeather(code: number) {
  return WMO[code] ?? { es: 'Sin datos', Icon: Cloud };
}

export function WeatherIcon({ code, size = 20, className }: { code: number; size?: number; className?: string }) {
  const { Icon, es } = describeWeather(code);
  return <Icon size={size} className={className} aria-label={es} />;
}
