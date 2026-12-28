import {
  BookOpen,
  Braces,
  CircleHelp,
  Cpu,
  Network,
  Rocket,
  Settings,
  Wrench,
  Zap,
} from 'lucide-react';
import type { Viewport } from 'next';
import type { ReactNode } from 'react';
import { DocsLayout } from 'fumadocs-ui/layouts/docs';
import { DocsProvider } from '@/components/provider';
import { baseOptions } from '@/lib/layout.shared';
import { source } from '@/lib/source';
import { themeColor } from '@/lib/theme-color';

export const viewport: Viewport = {
  colorScheme: 'light dark',
  themeColor: [
    { media: '(prefers-color-scheme: light)', color: themeColor.light },
    { media: '(prefers-color-scheme: dark)', color: themeColor.dark },
  ],
};

const pageIcons = new Map([
  ['api-reference', Braces],
  ['architecture', Network],
  ['configuration', Settings],
  ['deployment', Rocket],
  ['index', BookOpen],
  ['quickstart', Zap],
  ['tools', Wrench],
  ['troubleshooting', CircleHelp],
  ['workers', Cpu],
]);
export default function Layout({ children }: { children: ReactNode }) {
  const tree = source.getPageTree();
  const childrenWithIcons = tree.children.map((item) => {
    if (item.type !== 'page' || item.icon) return item;
    const slug = item.url.split('/').filter(Boolean).at(-1);
    const Icon = pageIcons.get(slug === 'docs' ? 'index' : (slug ?? ''));
    return Icon ? { ...item, icon: <Icon aria-hidden="true" className="size-4 shrink-0" /> } : item;
  });
  return (
    <DocsProvider>
      <DocsLayout tree={{ ...tree, children: childrenWithIcons }} {...baseOptions()}>
        {children}
      </DocsLayout>
    </DocsProvider>
  );
}
