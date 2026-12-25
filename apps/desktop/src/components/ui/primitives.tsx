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
    'bg-[#3B82F6] text-white border border-[#3B82F6] hover:bg-[#2563EB] hover:border-[#2563EB]',
  secondary:
    'bg-[#111827] text-[#E5E7EB] border border-[#263244] hover:bg-[#162032] hover:border-[#334155]',
  ghost:
    'bg-transparent text-[#94A3B8] border border-transparent hover:bg-[#162032] hover:text-[#E5E7EB]',
  danger:
    'bg-[#2A1419] text-[#FCA5A5] border border-[#5B222C] hover:bg-[#3B1921] hover:border-[#7F2D3A]',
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
      className={`h-8 w-full rounded-md border border-[#263244] bg-[#0D1320] px-2.5 text-[12.5px] text-[#E5E7EB] placeholder:text-[#64748B] focus:border-[#3B82F6] focus:outline-none ${className}`}
      {...props}
    />
  );
}

export function Kbd({ children, className = '' }: { children: ReactNode; className?: string }) {
  return (
    <kbd
      className={`inline-flex h-[18px] min-w-[18px] items-center justify-center rounded border border-[#263244] bg-[#0B0F19] px-1 font-mono text-[10px] font-medium text-[#94A3B8] ${className}`}
    >
      {children}
    </kbd>
  );
}

const STATE_STYLES: Record<string, { bg: string; border: string; text: string; dot: string }> = {
  Downloading: {
    bg: 'bg-[#10213D]',
    border: 'border-[#1E3A6D]',
    text: 'text-[#93C5FD]',
    dot: 'bg-[#3B82F6]',
  },
  Probing: {
    bg: 'bg-[#10213D]',
    border: 'border-[#1E3A6D]',
    text: 'text-[#93C5FD]',
    dot: 'bg-[#3B82F6]',
  },
  Verifying: {
    bg: 'bg-[#10213D]',
    border: 'border-[#1E3A6D]',
    text: 'text-[#93C5FD]',
    dot: 'bg-[#60A5FA]',
  },
  Pausing: {
    bg: 'bg-[#251D10]',
    border: 'border-[#543F18]',
    text: 'text-[#FCD34D]',
    dot: 'bg-[#F59E0B]',
  },
  Queued: {
    bg: 'bg-[#161D2B]',
    border: 'border-[#263244]',
    text: 'text-[#CBD5E1]',
    dot: 'bg-[#64748B]',
  },
  Paused: {
    bg: 'bg-[#251D10]',
    border: 'border-[#543F18]',
    text: 'text-[#FCD34D]',
    dot: 'bg-[#F59E0B]',
  },
  UrlRequired: {
    bg: 'bg-[#251D10]',
    border: 'border-[#543F18]',
    text: 'text-[#FCD34D]',
    dot: 'bg-[#F59E0B]',
  },
  Completed: {
    bg: 'bg-[#0F2418]',
    border: 'border-[#1E4D31]',
    text: 'text-[#86EFAC]',
    dot: 'bg-[#22C55E]',
  },
  Failed: {
    bg: 'bg-[#2A1419]',
    border: 'border-[#5B222C]',
    text: 'text-[#FCA5A5]',
    dot: 'bg-[#EF4444]',
  },
  Cancelled: {
    bg: 'bg-[#161D2B]',
    border: 'border-[#263244]',
    text: 'text-[#94A3B8]',
    dot: 'bg-[#64748B]',
  },
};

const DEFAULT_STYLE = {
  bg: 'bg-[#161D2B]',
  border: 'border-[#263244]',
  text: 'text-[#94A3B8]',
  dot: 'bg-[#64748B]',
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
        checked ? 'border-[#3B82F6] bg-[#3B82F6]' : 'border-[#334155] bg-[#0D1320]'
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
      className="fixed inset-0 z-50 flex items-start justify-center bg-[#060911]/75 px-4 pt-[8vh]"
      onMouseDown={(e) => {
        if (e.target === e.currentTarget) onClose();
      }}
    >
      <div
        ref={panelRef}
        role="dialog"
        aria-modal="true"
        aria-label={title}
        className={`w-full ${widthClass} rounded-lg border border-[#263244] bg-[#111827] shadow-2xl`}
      >
        <div className="flex items-start justify-between border-b border-[#263244] px-4 py-3">
          <div>
            <h2 className="text-[14px] font-semibold text-[#E5E7EB]">{title}</h2>
            {description && <p className="mt-0.5 text-[12px] text-[#94A3B8]">{description}</p>}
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
