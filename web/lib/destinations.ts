import type { Destination } from '@/components/tool-search';
import { BASE_PATH, consoleToolUrl } from '@/lib/links';
import { TOOL_GROUPS } from '@/lib/tools';

/** What the search in the header can find. */
export const destinations: Destination[] = [
  ...TOOL_GROUPS.flatMap((group) =>
    group.tools.map((tool) => ({
      title: tool.title,
      href: consoleToolUrl(tool.id),
      keywords: tool.description,
    })),
  ),
  {
    title: 'Quickstart',
    href: `${BASE_PATH}/docs/quickstart/`,
    keywords: 'docs install run local',
  },
  {
    title: 'API reference',
    href: `${BASE_PATH}/docs/api-reference/`,
    keywords: 'docs rest endpoint',
  },
  {
    title: 'Deployment',
    href: `${BASE_PATH}/docs/deployment/`,
    keywords: 'docs self host server docker',
  },
];
