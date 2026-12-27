import { CopyFallback } from '@/components/docs/copy-fallback';
import type { Metadata, Viewport } from 'next';
import type { ReactNode } from 'react';
import { Geist, Geist_Mono } from 'next/font/google';
import { RootProvider } from 'fumadocs-ui/provider/next';

import SearchDialog from '@/components/search-dialog';

import './global.css';
import './design.css';

const geist = Geist({ subsets: ['latin'], variable: '--font-geist' });
const geistMono = Geist_Mono({ subsets: ['latin'], variable: '--font-geist-mono' });

export const metadata: Metadata = {
  metadataBase: new URL('https://projects.piyushgambhir.com/pdf-everything'),
  title: {
    default: 'pdf-everything — open-source PDF tools and API',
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
  colorScheme: 'light',
  themeColor: '#fbfaf8',
};

export default function RootLayout({ children }: { children: ReactNode }) {
  return (
    <html
      lang="en"
      suppressHydrationWarning
      className={`light ${geist.variable} ${geistMono.variable} font-sans antialiased`}
    >
      <body className="flex min-h-svh flex-col">
        <RootProvider search={{ SearchDialog }} theme={{ forcedTheme: 'light' }}>
          {children}
        </RootProvider>
        <CopyFallback />
      </body>
    </html>
  );
}
