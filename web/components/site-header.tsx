'use client';

import { useEffect, useRef, useState } from 'react';
import Link from 'next/link';
import { Brand } from '@/components/brand';
import { GithubIcon } from '@/components/github-icon';
import { type Destination, ToolSearch } from '@/components/tool-search';
import { site } from '@/lib/site';
import { fieldColor, themeColor } from '@/lib/theme-color';

const link =
  'flex h-11 items-center gap-2 rounded-lg px-3 text-[0.9375rem] font-medium text-soft hover:bg-raised hover:text-ink';

export function SiteHeader({
  overField = false,
  destinations,
}: {
  /** Wear the hero's colour until the hero has scrolled away. */
  overField?: boolean;
  /** What the search can find. */
  destinations: Destination[];
}) {
  const [onField, setOnField] = useState(overField);
  const bar = useRef<HTMLElement>(null);

  useEffect(() => {
    const end = overField && document.querySelector('[data-field-end]');
    if (!end) return;
    const check = () =>
      setOnField(end.getBoundingClientRect().top > (bar.current?.offsetHeight ?? 0));
    check();
    window.addEventListener('scroll', check, { passive: true });
    window.addEventListener('resize', check);
    return () => {
      window.removeEventListener('scroll', check);
      window.removeEventListener('resize', check);
    };
  }, [overField]);

  // The browser's own bar goes with ours.
  useEffect(() => {
    if (!overField) return;
    for (const meta of document.querySelectorAll('meta[name="theme-color"]'))
      meta.setAttribute('content', onField ? fieldColor : themeColor.dark);
  }, [overField, onField]);

  return (
    <header
      ref={bar}
      className={`site-header sticky top-0 z-40 bg-page text-ink ${onField ? 'on-field' : ''}`}
    >
      <div className="wrap flex h-16 items-center">
        <Link href="/" className="mr-auto flex h-11 items-center">
          <Brand />
        </Link>
        <nav aria-label="Main" className="flex items-center">
          {site.nav.map(({ label, href, wide }) => (
            <Link
              key={label}
              href={href}
              className={`${link} ${wide ? 'max-sm:hidden' : 'max-sm:px-2'} ${label === 'Tools' ? 'max-[24rem]:hidden' : ''}`}
            >
              {label}
            </Link>
          ))}
          <a href={site.repository} className={`${link} max-sm:hidden`}>
            <GithubIcon />
            GitHub
          </a>
        </nav>
        <ToolSearch items={destinations} />
      </div>
    </header>
  );
}
