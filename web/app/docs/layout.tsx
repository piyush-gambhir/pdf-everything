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
import type { ReactNode } from 'react';
import { DocsLayout } from 'fumadocs-ui/layouts/docs';
import { source } from '@/lib/source';
import { baseOptions } from '@/lib/layout.shared';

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
    <DocsLayout tree={{ ...tree, children: childrenWithIcons }} {...baseOptions()}>
      {children}
    </DocsLayout>
  );
}
