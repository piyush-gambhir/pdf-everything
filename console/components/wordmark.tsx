export function Mark({ className }: { className?: string }) {
  return (
    <svg viewBox="0 0 24 24" fill="none" aria-hidden className={className}>
      <path
        d="M4 3.5A1.5 1.5 0 0 1 5.5 2H14l6 6v12.5a1.5 1.5 0 0 1-1.5 1.5h-13A1.5 1.5 0 0 1 4 20.5z"
        fill="var(--brand)"
      />
      <path
        d="M14 2l6 6h-4.5A1.5 1.5 0 0 1 14 6.5z"
        fill="var(--brand-foreground)"
        fillOpacity=".55"
      />
      <path
        d="M8 13h8M8 17h5"
        stroke="var(--brand-foreground)"
        strokeWidth="1.75"
        strokeLinecap="round"
      />
    </svg>
  )
}

export function Wordmark() {
  return (
    <span className="inline-flex items-center gap-2 text-[0.9375rem] leading-none font-semibold tracking-[-0.015em]">
      <Mark className="size-6 shrink-0" />
      pdf-everything
    </span>
  )
}
