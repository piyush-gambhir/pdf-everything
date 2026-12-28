'use client';

import { useEffect, useRef, useState } from 'react';
import { ArrowUpRight, Search, X } from 'lucide-react';

export type Destination = { title: string; href: string; keywords?: string };

const SMALL_WORDS = ['a', 'an', 'how', 'can', 'do', 'the', 'i', 'my', 'to', 'from', 'two', 'get'];

/** Finds a tool by name or by what it does. */
export function ToolSearch({ items }: { items: Destination[] }) {
  const [query, setQuery] = useState('');
  const palette = useRef<HTMLDialogElement>(null);
  const input = useRef<HTMLInputElement>(null);

  function launch() {
    palette.current?.showModal();
    input.current?.focus();
    input.current?.select();
  }

  useEffect(() => {
    function onKey(event: KeyboardEvent) {
      if (event.defaultPrevented || event.isComposing || event.altKey || event.shiftKey) return;
      if (!(event.ctrlKey || event.metaKey) || event.key.toLowerCase() !== 'k') return;
      event.preventDefault();
      launch();
    }
    document.addEventListener('keydown', onKey);
    return () => document.removeEventListener('keydown', onKey);
  }, []);

  const terms =
    query
      .toLowerCase()
      .match(/[a-z0-9]+/g)
      ?.filter((word) => !SMALL_WORDS.includes(word)) ?? [];
  const score = (item: Destination) => {
    const title = item.title.toLowerCase();
    if (title === query.trim().toLowerCase()) return 100;
    return terms.reduce((sum, term) => {
      const word = term.replace(/s$/, '');
      if (!word) return sum;
      if (title.startsWith(word)) return sum + 6;
      if (title.includes(word)) return sum + 4;
      return sum + (item.keywords?.toLowerCase().includes(word) ? 1 : 0);
    }, 0);
  };
  const matches = (
    terms.length ? items.filter(score).sort((a, b) => score(b) - score(a)) : items
  ).slice(0, 6);

  return (
    <>
      <button
        type="button"
        aria-label="Find a tool"
        aria-haspopup="dialog"
        title="Find a tool (Ctrl or ⌘ K)"
        onClick={launch}
        className="-mr-3 grid size-11 shrink-0 place-items-center rounded-lg text-soft hover:bg-raised hover:text-ink"
      >
        <Search className="size-[1.125rem]" />
      </button>
      <dialog
        ref={palette}
        className="palette"
        aria-label="Find a tool"
        onClick={(event) => {
          if (event.target === event.currentTarget) palette.current?.close();
        }}
      >
        <form
          role="search"
          onSubmit={(event) => {
            event.preventDefault();
            event.currentTarget.querySelector('a')?.click();
          }}
          onKeyDown={(event) => {
            const step = event.key === 'ArrowDown' ? 1 : event.key === 'ArrowUp' ? -1 : 0;
            if (!step) return;
            event.preventDefault();
            const stops = [
              input.current,
              ...event.currentTarget.querySelectorAll<HTMLElement>('a'),
            ];
            const now = stops.findIndex((stop) => stop === document.activeElement);
            stops.at((Math.max(now, 0) + step) % stops.length)?.focus();
          }}
        >
          <div className="flex items-center gap-2 rounded-lg bg-page pl-3">
            <Search aria-hidden="true" className="size-[1.125rem] shrink-0 text-soft" />
            <input
              ref={input}
              type="search"
              autoComplete="off"
              enterKeyHint="search"
              aria-label="Find a tool"
              aria-keyshortcuts="Control+k Meta+k"
              placeholder="Find a tool"
              value={query}
              onChange={(event) => setQuery(event.target.value)}
            />
            <button
              type="button"
              aria-label="Close search"
              onClick={() => palette.current?.close()}
              className="grid size-11 shrink-0 place-items-center rounded-lg text-soft hover:text-ink"
            >
              <X className="size-[1.125rem]" />
            </button>
          </div>
          <p role="status" className={matches.length ? 'sr-only' : 'px-3 py-4 text-soft'}>
            {matches.length ? `${matches.length} found` : 'No tool matches that. Try another word.'}
          </p>
          <ul className="mt-2">
            {matches.map((item) => (
              <li key={item.href}>
                <a
                  href={item.href}
                  onClick={() => palette.current?.close()}
                  className="flex min-h-11 items-center justify-between gap-4 rounded-lg px-3 font-medium"
                >
                  {item.title}
                  <ArrowUpRight aria-hidden="true" className="size-4 shrink-0 text-soft" />
                </a>
              </li>
            ))}
          </ul>
        </form>
      </dialog>
    </>
  );
}
