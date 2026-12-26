import type { BaseLayoutProps } from 'fumadocs-ui/layouts/shared';

import { Wordmark } from '@/components/wordmark';
import { CONSOLE_URL, REPOSITORY_URL } from '@/lib/links';

export { CONSOLE_URL, REPOSITORY_URL };

export function baseOptions(): BaseLayoutProps {
  return {
    themeSwitch: { enabled: false },
    nav: { title: <Wordmark /> },
    githubUrl: REPOSITORY_URL,
    links: [{ text: 'Open console', url: CONSOLE_URL, external: true }],
  };
}
