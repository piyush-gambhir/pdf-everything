import type { Metadata, Viewport } from 'next';
import type { ReactNode } from 'react';

import { CopyFallback } from '@/components/docs/copy-fallback';
import { themeColor } from '@/lib/theme-color';

import './global.css';

export const metadata: Metadata = {
  metadataBase: new URL('https://projects.piyushgambhir.com/pdf-everything'),
  title: {
    default: 'pdf-everything: open-source PDF tools and API',
    template: '%s | pdf-everything',
  },
  description:
    'Nineteen PDF tools in one console and one REST API. Open source, self-hostable, and powered by independently scalable PDF workers.',
  alternates: { canonical: './' },
  openGraph: {
    type: 'website',
    siteName: 'pdf-everything',
    url: './',
    images: [
      {
        url: '/og.png',
        width: 1200,
        height: 630,
        alt: 'Every PDF tool you need, on your own server',
      },
    ],
  },
  twitter: { card: 'summary_large_image', images: ['/og.png'] },
};

export const viewport: Viewport = {
  colorScheme: 'dark',
  themeColor: themeColor.dark,
};

export default function RootLayout({ children }: { children: ReactNode }) {
  return (
    // Every page arrives dark. Only the docs may switch, before the first paint.
    <html lang="en" className="dark" suppressHydrationWarning>
      <body className="flex min-h-svh flex-col">
        {children}
        <CopyFallback />
      </body>
    </html>
  );
}
