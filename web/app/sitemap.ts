import type { MetadataRoute } from 'next';

import { source } from '@/lib/source';

export const dynamic = 'force-static';

const base = 'https://projects.piyushgambhir.com/pdf-everything';

export default function sitemap(): MetadataRoute.Sitemap {
  return ['', ...source.getPages().map(({ url }) => url)].map((path) => ({
    url: `${base}${path}/`,
  }));
}
