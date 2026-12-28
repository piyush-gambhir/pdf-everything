import type { BaseLayoutProps } from 'fumadocs-ui/layouts/shared';

import { Brand } from '@/components/brand';
import { ThemeToggle } from '@/components/theme-toggle';
import { CONSOLE_URL, REPOSITORY_URL } from '@/lib/links';

export function baseOptions(): BaseLayoutProps {
  return {
    slots: { themeSwitch: ThemeToggle },
    nav: { title: <Brand /> },
    githubUrl: REPOSITORY_URL,
    links: [{ text: 'Open console', url: CONSOLE_URL, external: true }],
  };
}
