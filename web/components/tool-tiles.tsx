import type { CSSProperties, ReactNode } from 'react';

import { Play } from '@/components/play';
import { ReportPage } from '@/components/report-page';
import { consoleToolUrl } from '@/lib/links';

const delay = (ms: number) => ({ '--d': `${ms}ms` }) as CSSProperties;

const TILES: { id: string; title: string; detail: string; art: ReactNode }[] = [
  {
    id: 'watermark',
    title: 'Stamp a draft',
    detail: 'Put a word across every page, at the angle and opacity you choose.',
    art: (
      <div className="m-sheet absolute inset-x-[24%] top-[12%]">
        <Sheet>
          <ReportPage index={3} />
          <span className="m-stamp absolute inset-0 grid place-items-center text-4xl font-bold text-[#c8371f] opacity-30">
            <span className="-rotate-45">DRAFT</span>
          </span>
        </Sheet>
      </div>
    ),
  },
  {
    id: 'forms-fill',
    title: 'Fill in a form',
    detail: 'Read the fields, set their values from JSON, then make them permanent.',
    art: (
      <div className="tile-card absolute inset-x-[14%] top-[16%] grid gap-3.5 p-5 pb-16 text-sm">
        {[
          ['full_name', 'Ines Okafor'],
          ['start_date', '2 March 2026'],
        ].map(([name, value], index) => (
          <div key={name}>
            <p className="font-mono text-xs text-muted-foreground">{name}</p>
            <p className="mt-1.5 rounded-md border bg-surface-1 px-3 py-2">
              <span className="m-type inline-block" style={delay(300 + index * 900)}>
                {value}
              </span>
            </p>
          </div>
        ))}
        <p className="flex items-center gap-2.5">
          <svg viewBox="0 0 16 16" className="size-4" aria-hidden>
            <rect width="16" height="16" rx="4" fill="var(--brand)" />
            <path
              className="m-pop origin-center"
              style={delay(2100)}
              d="m4.5 8.2 2.3 2.3 4.7-5"
              fill="none"
              stroke="var(--brand-foreground)"
              strokeWidth="1.6"
            />
          </svg>
          I agree to the terms
        </p>
      </div>
    ),
  },
  {
    id: 'markdown-to-pdf',
    title: 'Turn Markdown into a PDF',
    detail: 'Start from the GitHub, academic or incident report template.',
    art: (
      <>
        <pre className="tile-card absolute top-[14%] left-[8%] w-[62%] p-4 pb-20 font-mono text-xs leading-relaxed text-muted-foreground">
          {
            '# Summary\n\nThe network grew for\nthe sixth year in a\nrow.\n\n- 438 tide gauges\n- 1,316 survey days'
          }
        </pre>
        <div className="m-rise absolute top-[26%] right-[8%] w-[42%]" style={delay(700)}>
          <Sheet>
            <ReportPage index={1} />
          </Sheet>
        </div>
      </>
    ),
  },
];

function Sheet({ children }: { children: ReactNode }) {
  return (
    <div className="relative overflow-hidden rounded-[2px] bg-white shadow-[0_0_0_1px_rgb(0_0_0/0.07),0_12px_28px_-12px_rgb(0_0_0/0.25)]">
      {children}
    </div>
  );
}

export function ToolTiles() {
  return (
    <ul className="mt-14 grid gap-x-5 gap-y-12 md:grid-cols-3">
      {TILES.map((tile) => (
        <li key={tile.id}>
          <a href={consoleToolUrl(tile.id)} className="focus-ring group block rounded-xl">
            <Play className="tile" aria-hidden>
              {tile.art}
            </Play>
            <h3 className="display-3 mt-5 group-hover:text-brand">{tile.title}</h3>
            <p className="mt-1 text-[0.9375rem] leading-relaxed text-muted-foreground">
              {tile.detail}
            </p>
          </a>
        </li>
      ))}
    </ul>
  );
}
