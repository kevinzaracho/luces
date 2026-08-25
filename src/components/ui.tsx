import { AnimatePresence, motion } from 'motion/react';
import { X } from 'lucide-react';
import { useEffect, useRef, useState, type ReactNode } from 'react';
import { createPortal } from 'react-dom';

export function Slider({
  label,
  value,
  display,
  onChange,
  gradient,
  disabled,
}: {
  label: string;
  value: number;
  display?: string;
  onChange: (p: number) => void;
  gradient: string;
  disabled?: boolean;
}) {
  const [local, setLocal] = useState(value);
  const dragging = useRef(false);
  useEffect(() => {
    if (!dragging.current) setLocal(value);
  }, [value]);
  return (
    <label className="block">
      <span className="mb-2 flex items-baseline justify-between">
        <span className="text-[11px] font-semibold uppercase tracking-[0.14em] text-muted">{label}</span>
        <span className="num font-display text-[15px] font-bold text-ink-2">{display ?? `${local}%`}</span>
      </span>
      <input
        type="range"
        min={0}
        max={100}
        value={local}
        disabled={disabled}
        style={{ background: gradient }}
        className="track"
        onPointerDown={() => (dragging.current = true)}
        onPointerUp={() => (dragging.current = false)}
        onPointerCancel={() => (dragging.current = false)}
        onChange={(e) => {
          const p = Number(e.target.value);
          setLocal(p);
          onChange(p);
        }}
      />
    </label>
  );
}

export function Segmented<T extends string>({
  value,
  options,
  onChange,
  disabled,
}: {
  value: T;
  options: { value: T; label: string }[];
  onChange: (v: T) => void;
  disabled?: boolean;
}) {
  return (
    <div className="flex rounded-full bg-surface-2 p-1 text-[14px] font-semibold">
      {options.map((o) => (
        <button
          key={o.value}
          type="button"
          disabled={disabled}
          onClick={() => onChange(o.value)}
          className={`flex-1 rounded-full px-4 py-2 transition-colors disabled:opacity-40 ${
            value === o.value ? 'bg-surface-3 text-ink shadow-sm' : 'text-muted hover:text-ink-2'
          }`}
        >
          {o.label}
        </button>
      ))}
    </div>
  );
}

export function Chip({ active, children, onClick, disabled, swatch }: { active?: boolean; children: ReactNode; onClick?: () => void; disabled?: boolean; swatch?: string }) {
  return (
    <button
      type="button"
      disabled={disabled}
      onClick={onClick}
      className={`flex items-center gap-2 rounded-full border px-3.5 py-2 text-[14px] font-semibold transition-colors disabled:opacity-40 ${
        active ? 'border-line-strong bg-surface-3 text-ink' : 'border-line bg-surface-2 text-ink-2 hover:bg-surface-3'
      }`}
    >
      {swatch && <span className="h-3 w-3 rounded-full" style={{ background: swatch }} />}
      {children}
    </button>
  );
}

export function Sheet({ open, onClose, title, children }: { open: boolean; onClose: () => void; title: string; children: ReactNode }) {
  useEffect(() => {
    if (!open) return;
    const onKey = (e: KeyboardEvent) => e.key === 'Escape' && onClose();
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, [open, onClose]);
  // Portal: un fixed dentro de un ancestro con transform (motion) queda contenido y recortado.
  // El blur/oscurecido y la opacidad del panel son ESTÁTICOS (CSS), no animados: si el
  // navegador congela el rAF (pestaña sin foco) igual se ven a full en vez de translúcidos.
  return createPortal(
    <AnimatePresence>
      {open && (
        <motion.div className="fixed inset-0 z-50 flex items-end justify-center sm:items-center">
          {/* backdrop estático (blur + oscuro siempre a full): nada de animar opacidad,
              así ni un frame con el rAF congelado se ve transparente. */}
          <button
            aria-label="cerrar"
            className="absolute inset-0 bg-black/55 backdrop-blur-xl [backdrop-filter:blur(20px)] [-webkit-backdrop-filter:blur(20px)]"
            onClick={onClose}
          />
          <motion.div
            role="dialog"
            aria-modal="true"
            className="glass-solid relative max-h-[92dvh] w-full max-w-lg overflow-y-auto rounded-t-[32px] border border-line p-6 pb-[calc(1.5rem+env(safe-area-inset-bottom))] shadow-2xl sm:max-h-[85dvh] sm:rounded-[32px]"
            initial={{ y: 40 }}
            animate={{ y: 0 }}
            exit={{ y: 40 }}
            transition={{ type: 'spring', stiffness: 380, damping: 34 }}
          >
            <div className="mb-5 flex items-center justify-between">
              <h2 className="text-[22px] font-bold">{title}</h2>
              <button onClick={onClose} className="rounded-full bg-surface-2 p-2 text-muted hover:text-ink" aria-label="cerrar">
                <X size={18} />
              </button>
            </div>
            {children}
          </motion.div>
        </motion.div>
      )}
    </AnimatePresence>,
    document.body,
  );
}

export function Field({ label, hint, children }: { label: string; hint?: string; children: ReactNode }) {
  return (
    <div className="mb-5">
      <div className="mb-2 text-[11px] font-semibold uppercase tracking-[0.14em] text-muted">{label}</div>
      {children}
      {hint && <p className="mt-2 text-[13px] leading-snug text-muted">{hint}</p>}
    </div>
  );
}

export function Toggle({ checked, onChange, disabled }: { checked: boolean; onChange: (v: boolean) => void; disabled?: boolean }) {
  return (
    <button
      type="button"
      role="switch"
      aria-checked={checked}
      disabled={disabled}
      onClick={() => onChange(!checked)}
      className={`relative h-8 w-14 shrink-0 rounded-full transition-colors disabled:opacity-40 ${checked ? 'bg-amber' : 'bg-surface-3'}`}
    >
      <span className={`absolute top-1 h-6 w-6 rounded-full bg-white shadow transition-all ${checked ? 'left-7' : 'left-1'}`} />
    </button>
  );
}
