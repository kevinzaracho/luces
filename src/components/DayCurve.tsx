import { useMemo, useRef, useState } from 'react';
import { cctToHsv } from '../../shared/cct.ts';
import { hsvToHex } from '../lib/light.ts';
import type { PreviewPoint, SunTimes } from '../types.ts';

/**
 * Curva del día: el alto es el brillo de la lámpara y el color es el color real que va a
 * tener. El fondo es oscuro a propósito en los dos temas — es una representación de luz,
 * y un blanco de 6000 K sobre fondo claro sería invisible.
 */
const GROUND = '#141119';
const W = 720;
const H = 190;
const PAD = { top: 14, right: 12, bottom: 24, left: 30 };

export function DayCurve({ points, sun, timezone, nowMs }: { points: PreviewPoint[]; sun: SunTimes | null; timezone: string; nowMs: number }) {
  const [hover, setHover] = useState<number | null>(null);
  const svgRef = useRef<SVGSVGElement>(null);

  const fmt = useMemo(
    () => new Intl.DateTimeFormat('es-AR', { hour: '2-digit', minute: '2-digit', hourCycle: 'h23', timeZone: timezone }),
    [timezone],
  );

  const geo = useMemo(() => {
    if (points.length < 2) return null;
    const t0 = points[0].at;
    const t1 = points[points.length - 1].at;
    const x = (t: number) => PAD.left + ((t - t0) / (t1 - t0)) * (W - PAD.left - PAD.right);
    const y = (b: number) => PAD.top + (1 - b / 100) * (H - PAD.top - PAD.bottom);
    const top = points.map((p) => `${x(p.at).toFixed(1)},${y(p.brightness).toFixed(1)}`).join(' ');
    const area = `M ${x(t0).toFixed(1)},${y(0).toFixed(1)} L ${top.split(' ').join(' L ')} L ${x(t1).toFixed(1)},${y(0).toFixed(1)} Z`;
    return { t0, t1, x, y, top, area };
  }, [points]);

  if (!geo) return <div className="h-[190px] animate-pulse rounded-2xl" style={{ background: GROUND }} />;

  const stops = points.map((p, i) => ({
    offset: (i / (points.length - 1)) * 100,
    colour: hsvToHex({ ...cctToHsv(p.cct, p.cct >= 4000), v: 1 }),
  }));

  // Los ticks se eligen por la hora LOCAL del lugar, no por UTC.
  const hourTicks = points.filter((p) => {
    const [hh, mm] = fmt.format(new Date(p.at)).split(':').map(Number);
    return mm === 0 && hh % 3 === 0;
  });

  const idx = hover ?? points.findIndex((p) => p.at >= nowMs);
  const active = points[Math.max(0, Math.min(points.length - 1, idx))];

  const onMove = (e: React.PointerEvent<SVGSVGElement>) => {
    const rect = svgRef.current?.getBoundingClientRect();
    if (!rect) return;
    const px = ((e.clientX - rect.left) / rect.width) * W;
    const t = geo.t0 + ((px - PAD.left) / (W - PAD.left - PAD.right)) * (geo.t1 - geo.t0);
    let best = 0;
    for (let i = 1; i < points.length; i++) if (Math.abs(points[i].at - t) < Math.abs(points[best].at - t)) best = i;
    setHover(best);
  };

  const marks = [
    { ms: sun?.sunrise, label: 'sale' },
    { ms: sun?.sunset, label: 'se pone' },
  ].filter((m): m is { ms: number; label: string } => typeof m.ms === 'number' && m.ms >= geo.t0 && m.ms <= geo.t1);

  return (
    <figure className="m-0">
      <svg
        ref={svgRef}
        viewBox={`0 0 ${W} ${H}`}
        className="w-full touch-none rounded-2xl"
        style={{ background: GROUND }}
        role="img"
        aria-label={`Curva de luz del día. Ahora: ${Math.round(active.brightness)} por ciento de brillo a ${Math.round(active.cct)} kelvin.`}
        onPointerMove={onMove}
        onPointerLeave={() => setHover(null)}
      >
        <defs>
          <linearGradient id="luz" x1="0" y1="0" x2="1" y2="0">
            {stops.map((s, i) => (
              <stop key={i} offset={`${s.offset}%`} stopColor={s.colour} />
            ))}
          </linearGradient>
          <linearGradient id="fade" x1="0" y1="0" x2="0" y2="1">
            <stop offset="0%" stopColor="#fff" stopOpacity="0.85" />
            <stop offset="100%" stopColor="#fff" stopOpacity="0.25" />
          </linearGradient>
          <mask id="suavizar">
            <rect x="0" y="0" width={W} height={H} fill="url(#fade)" />
          </mask>
        </defs>

        {[0, 50, 100].map((v) => (
          <g key={v}>
            <line x1={PAD.left} x2={W - PAD.right} y1={geo.y(v)} y2={geo.y(v)} stroke="#ffffff" strokeOpacity={v === 0 ? 0.22 : 0.09} strokeWidth="1" />
            <text x={PAD.left - 6} y={geo.y(v) + 3.5} textAnchor="end" fontSize="10" fill="#ffffff" fillOpacity="0.45">
              {v}
            </text>
          </g>
        ))}

        <path d={geo.area} fill="url(#luz)" mask="url(#suavizar)" />
        <polyline points={geo.top} fill="none" stroke="url(#luz)" strokeWidth="2" strokeLinejoin="round" strokeLinecap="round" />

        {hourTicks.map((p) => (
          <text key={p.at} x={geo.x(p.at)} y={H - 7} textAnchor="middle" fontSize="10" fill="#ffffff" fillOpacity="0.45">
            {fmt.format(new Date(p.at))}
          </text>
        ))}

        {marks.map((m) => (
          <g key={m.label}>
            <line x1={geo.x(m.ms)} x2={geo.x(m.ms)} y1={PAD.top} y2={geo.y(0)} stroke="#ffffff" strokeOpacity="0.28" strokeWidth="1" strokeDasharray="3 3" />
            <text x={geo.x(m.ms)} y={PAD.top - 3} textAnchor="middle" fontSize="9.5" fill="#ffffff" fillOpacity="0.6">
              {m.label}
            </text>
          </g>
        ))}

        <line x1={geo.x(nowMs)} x2={geo.x(nowMs)} y1={PAD.top - 8} y2={geo.y(0)} stroke="#fff" strokeOpacity="0.9" strokeWidth="1.5" />

        {hover !== null && (
          <g>
            <line x1={geo.x(active.at)} x2={geo.x(active.at)} y1={PAD.top} y2={geo.y(0)} stroke="#fff" strokeOpacity="0.5" strokeWidth="1" />
            <circle cx={geo.x(active.at)} cy={geo.y(active.brightness)} r="4.5" fill={hsvToHex({ ...cctToHsv(active.cct, active.cct >= 4000), v: 1 })} stroke={GROUND} strokeWidth="2" />
          </g>
        )}
      </svg>

      <figcaption className="mt-2 flex flex-wrap items-baseline gap-x-4 gap-y-1 text-[13px] text-muted">
        <span className="num font-semibold text-ink">{fmt.format(new Date(active.at))}</span>
        <span className="num">{Math.round(active.brightness)}% de brillo</span>
        <span className="num">{Math.round(active.cct)} K</span>
        <span className="num">{formatLux(active.illuminance)} afuera</span>
        <span className="num">sol {active.elevation.toFixed(1)}°</span>
      </figcaption>
    </figure>
  );
}

export function formatLux(lux: number): string {
  if (lux >= 10_000) return `${(lux / 1000).toFixed(0)} klux`;
  if (lux >= 1000) return `${(lux / 1000).toFixed(1)} klux`;
  if (lux >= 10) return `${Math.round(lux)} lux`;
  if (lux >= 1) return `${lux.toFixed(1)} lux`;
  if (lux >= 0.01) return `${lux.toFixed(2)} lux`;
  return 'oscuridad';
}
