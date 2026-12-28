'use client';

import { Moon, Sun } from 'lucide-react';
import { useTheme } from 'fumadocs-ui/provider/base';

/** Follows the system until someone picks a side. For the docs only: the website is always dark. */
export function ThemeToggle({ className = '' }: { className?: string }) {
  const { resolvedTheme, setTheme } = useTheme();

  return (
    <button
      type="button"
      aria-label="Switch between light and dark"
      onClick={() => setTheme(resolvedTheme === 'dark' ? 'light' : 'dark')}
      className={`grid size-11 shrink-0 place-items-center rounded-lg text-soft hover:bg-lift hover:text-ink ${className}`}
    >
      <Moon className="size-[1.125rem] dark:hidden" />
      <Sun className="hidden size-[1.125rem] dark:block" />
    </button>
  );
}
