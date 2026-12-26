import { useEffect, useRef, type ComponentProps, type ReactNode } from 'react';
import { X } from 'lucide-react';
import { formatStateLabel, getMessages } from '../../lib/i18n';
import { useAppStore } from '../../store/useAppStore';

export type ButtonVariant = 'primary' | 'secondary' | 'ghost' | 'danger';
export type ButtonSize = 'sm' | 'md' | 'icon';

interface ButtonProps extends ComponentProps<'button'> {
  variant?: ButtonVariant;
  size?: ButtonSize;
}

const BUTTON_VARIANTS: Record<ButtonVariant, string> = {
  primary:
    'bg-[var(--c-3b82f6)] text-white border border-[var(--c-3b82f6)] hover:bg-[var(--c-2563eb)] hover:border-[var(--c-2563eb)]',
  secondary:
    'bg-[var(--c-111827)] text-[var(--c-e5e7eb)] border border-[var(--c-263244)] hover:bg-[var(--c-162032)] hover:border-[var(--c-334155)]',
  ghost:
    'bg-transparent text-[var(--c-94a3b8)] border border-transparent hover:bg-[var(--c-162032)] hover:text-[var(--c-e5e7eb)]',
  danger:
    'bg-[var(--c-2a1419)] text-[var(--c-fca5a5)] border border-[var(--c-5b222c)] hover:bg-[var(--c-3b1921)] hover:border-[var(--c-7f2d3a)]',
};

const BUTTON_SIZES: Record<ButtonSize, string> = {
  sm: 'h-7 px-2.5 text-[12px] gap-1.5',
  md: 'h-8 px-3 text-[12.5px] gap-1.5',
  icon: 'h-7 w-7 p-0 justify-center',
};

export function Button({
  variant = 'secondary',
  size = 'md',
  className = '',
  type = 'button',
  ...props
}: ButtonProps) {
  return (
    <button
      type={type}
      className={`inline-flex items-center rounded-md font-medium transition-colors disabled:opacity-45 disabled:pointer-events-none ${BUTTON_VARIANTS[variant]} ${BUTTON_SIZES[size]} ${className}`}
      {...props}
    />
  );
}

export function Input({ className = '', ...props }: ComponentProps<'input'>) {
  return (
    <input
      className={`h-8 w-full rounded-md border border-[var(--c-263244)] bg-[var(--c-0d1320)] px-2.5 text-[12.5px] text-[var(--c-e5e7eb)] placeholder:text-[var(--c-64748b)] focus:border-[var(--c-3b82f6)] focus:outline-none ${className}`}
      {...props}
    />
  );
}

export function Kbd({ children, className = '' }: { children: ReactNode; className?: string }) {
  return (
    <kbd
      className={`inline-flex h-[18px] min-w-[18px] items-center justify-center rounded border border-[var(--c-263244)] bg-[var(--c-0b0f19)] px-1 font-mono text-[10px] font-medium text-[var(--c-94a3b8)] ${className}`}
    >
      {children}
    </kbd>
  );
}

const STATE_STYLES: Record<string, { bg: string; border: string; text: string; dot: string }> = {
  Downloading: {
    bg: 'bg-[var(--c-10213d)]',
    border: 'border-[var(--c-1e3a6d)]',
    text: 'text-[var(--c-93c5fd)]',
    dot: 'bg-[var(--c-3b82f6)]',
  },
  Probing: {
    bg: 'bg-[var(--c-10213d)]',
    border: 'border-[var(--c-1e3a6d)]',
    text: 'text-[var(--c-93c5fd)]',
    dot: 'bg-[var(--c-3b82f6)]',
  },
  Verifying: {
    bg: 'bg-[var(--c-10213d)]',
    border: 'border-[var(--c-1e3a6d)]',
    text: 'text-[var(--c-93c5fd)]',
    dot: 'bg-[var(--c-60a5fa)]',
  },
  Pausing: {
    bg: 'bg-[var(--c-251d10)]',
    border: 'border-[var(--c-543f18)]',
    text: 'text-[var(--c-fcd34d)]',
    dot: 'bg-[var(--c-f59e0b)]',
  },
  Queued: {
    bg: 'bg-[var(--c-161d2b)]',
    border: 'border-[var(--c-263244)]',
    text: 'text-[var(--c-cbd5e1)]',
    dot: 'bg-[var(--c-64748b)]',
  },
  Paused: {
    bg: 'bg-[var(--c-251d10)]',
    border: 'border-[var(--c-543f18)]',
    text: 'text-[var(--c-fcd34d)]',
    dot: 'bg-[var(--c-f59e0b)]',
  },
  UrlRequired: {
    bg: 'bg-[var(--c-251d10)]',
    border: 'border-[var(--c-543f18)]',
    text: 'text-[var(--c-fcd34d)]',
    dot: 'bg-[var(--c-f59e0b)]',
  },
  Completed: {
    bg: 'bg-[var(--c-0f2418)]',
    border: 'border-[var(--c-1e4d31)]',
    text: 'text-[var(--c-86efac)]',
    dot: 'bg-[var(--c-22c55e)]',
  },
  Failed: {
    bg: 'bg-[var(--c-2a1419)]',
    border: 'border-[var(--c-5b222c)]',
    text: 'text-[var(--c-fca5a5)]',
    dot: 'bg-[var(--c-ef4444)]',
  },
  Cancelled: {
    bg: 'bg-[var(--c-161d2b)]',
    border: 'border-[var(--c-263244)]',
    text: 'text-[var(--c-94a3b8)]',
    dot: 'bg-[var(--c-64748b)]',
  },
};

const DEFAULT_STYLE = {
  bg: 'bg-[var(--c-161d2b)]',
  border: 'border-[var(--c-263244)]',
  text: 'text-[var(--c-94a3b8)]',
  dot: 'bg-[var(--c-64748b)]',
};

export function StateBadge({ state }: { state: string }) {
  const locale = useAppStore((s) => s.locale);
  const s = STATE_STYLES[state] ?? DEFAULT_STYLE;
  return (
    <span
      className={`inline-flex h-5 items-center gap-1.5 rounded border px-1.5 text-[11px] font-medium whitespace-nowrap ${s.bg} ${s.border} ${s.text}`}
    >
      <span className={`h-1.5 w-1.5 rounded-full ${s.dot}`} aria-hidden="true" />
      {formatStateLabel(state, locale)}
    </span>
  );
}

interface SwitchProps {
  checked: boolean;
  onChange: (checked: boolean) => void;
  id?: string;
  label?: string;
}

export function Switch({ checked, onChange, id, label }: SwitchProps) {
  return (
    <button
      id={id}
      type="button"
      role="switch"
      aria-checked={checked}
      aria-label={label}
      onClick={() => onChange(!checked)}
      className={`relative inline-flex h-5 w-9 shrink-0 items-center rounded-full border transition-colors ${
        checked
          ? 'border-[var(--c-3b82f6)] bg-[var(--c-3b82f6)]'
          : 'border-[var(--c-334155)] bg-[var(--c-0d1320)]'
      }`}
    >
      <span
        className={`inline-block h-3.5 w-3.5 rounded-full bg-white transition-transform ${
          checked ? 'translate-x-[18px]' : 'translate-x-[2px]'
        }`}
      />
    </button>
  );
}

interface DialogProps {
  open: boolean;
  onClose: () => void;
  title: string;
  description?: string;
  widthClass?: string;
  children: ReactNode;
}

export function Dialog({
  open,
  onClose,
  title,
  description,
  widthClass = 'max-w-[520px]',
  children,
}: DialogProps) {
  const locale = useAppStore((s) => s.locale);
  const t = getMessages(locale);
  const panelRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    if (!open) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.key === 'Escape') {
        e.stopPropagation();
        onClose();
      }
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, [open, onClose]);

  if (!open) return null;

  return (
    <div
      className="fixed inset-0 z-50 flex items-start justify-center bg-[var(--c-060911)]/75 px-4 pt-[8vh]"
      onMouseDown={(e) => {
        if (e.target === e.currentTarget) onClose();
      }}
    >
      <div
        ref={panelRef}
        role="dialog"
        aria-modal="true"
        aria-label={title}
        className={`w-full ${widthClass} rounded-lg border border-[var(--c-263244)] bg-[var(--c-111827)] shadow-2xl`}
      >
        <div className="flex items-start justify-between border-b border-[var(--c-263244)] px-4 py-3">
          <div>
            <h2 className="text-[14px] font-semibold text-[var(--c-e5e7eb)]">{title}</h2>
            {description && (
              <p className="mt-0.5 text-[12px] text-[var(--c-94a3b8)]">{description}</p>
            )}
          </div>
          <Button variant="ghost" size="icon" onClick={onClose} aria-label={t.closeDialog}>
            <X size={15} />
          </Button>
        </div>
        <div className="p-4">{children}</div>
      </div>
    </div>
  );
}
