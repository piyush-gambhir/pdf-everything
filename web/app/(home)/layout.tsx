import type { ReactNode } from 'react';

import { SiteFooter } from '@/components/site-footer';

export default function Layout({ children }: { children: ReactNode }) {
  return (
    <>
      <main className="dark flex-1 bg-background text-foreground">{children}</main>
      <SiteFooter />
    </>
  );
}
