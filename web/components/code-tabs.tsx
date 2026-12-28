'use client';

import { useId, useState, type KeyboardEvent, type ReactNode } from 'react';

export function CodeTabs({ tabs }: { tabs: { label: string; content: ReactNode }[] }) {
  const [active, setActive] = useState(0);
  const id = useId();

  const onKeyDown = (event: KeyboardEvent<HTMLDivElement>) => {
    if (event.key !== 'ArrowRight' && event.key !== 'ArrowLeft') return;
    event.preventDefault();
    const next = (active + (event.key === 'ArrowRight' ? 1 : -1) + tabs.length) % tabs.length;
    setActive(next);
    document.getElementById(`${id}-tab-${next}`)?.focus();
  };

  return (
    <div className="min-w-0 self-start overflow-hidden rounded-xl bg-raised">
      <div
        role="tablist"
        aria-label="Language"
        onKeyDown={onKeyDown}
        className="flex flex-wrap gap-1 p-2"
      >
        {tabs.map((tab, index) => (
          <button
            key={tab.label}
            id={`${id}-tab-${index}`}
            type="button"
            role="tab"
            aria-selected={active === index}
            aria-controls={`${id}-panel-${index}`}
            tabIndex={active === index ? 0 : -1}
            onClick={() => setActive(index)}
            className="h-11 rounded-lg px-4 text-[0.9375rem] font-medium text-soft hover:text-ink aria-selected:bg-accent aria-selected:text-on-accent"
          >
            {tab.label}
          </button>
        ))}
      </div>
      {tabs.map((tab, index) => (
        <div
          key={tab.label}
          id={`${id}-panel-${index}`}
          role="tabpanel"
          aria-labelledby={`${id}-tab-${index}`}
          hidden={active !== index}
          className="plain-code"
        >
          {tab.content}
        </div>
      ))}
    </div>
  );
}
