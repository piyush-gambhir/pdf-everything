import { CONSOLE_URL, REPOSITORY_URL } from '@/lib/links';

export const site = {
  name: 'PDF Everything',
  repository: REPOSITORY_URL,
  /** Matches --site-accent in global.css. */
  accent: 'oklch(0.7 0.18 27)',
  nav: [
    { label: 'Tools', href: '/#tools' },
    { label: 'Docs', href: '/docs' },
    { label: 'Self-host', href: '/docs/deployment', wide: true },
  ],
  footer: [
    { label: 'Console', href: CONSOLE_URL },
    { label: 'Quickstart', href: '/docs/quickstart' },
    { label: 'API reference', href: '/docs/api-reference' },
    { label: 'Deployment', href: '/docs/deployment' },
    { label: 'GitHub', href: REPOSITORY_URL },
    { label: 'License', href: `${REPOSITORY_URL}/blob/main/LICENSE` },
  ],
  sisters: [
    { label: 'Image Everything', href: 'https://projects.piyushgambhir.com/image-everything/' },
    {
      label: 'Scraping Everything',
      href: 'https://projects.piyushgambhir.com/scraping-everything/',
    },
  ],
};
