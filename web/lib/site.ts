import { CONSOLE_URL, REPOSITORY_URL } from '@/lib/links';

export const site = {
  name: 'pdf-everything',
  repository: REPOSITORY_URL,
  footnote: 'Open source under the MIT license.',
  action: { label: 'Open console', href: CONSOLE_URL },
  nav: [
    { label: 'Tools', href: '/#tools' },
    { label: 'API', href: '/#api' },
    { label: 'Self-host', href: '/#self-host' },
    { label: 'Docs', href: '/docs' },
  ],
  footer: [
    { label: 'Console', href: CONSOLE_URL },
    { label: 'Quickstart', href: '/docs/quickstart' },
    { label: 'API reference', href: '/docs/api-reference' },
    { label: 'Deployment', href: '/docs/deployment' },
    { label: 'GitHub', href: REPOSITORY_URL },
  ],
};
