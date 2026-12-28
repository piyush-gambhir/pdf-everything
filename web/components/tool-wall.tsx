import {
  Combine,
  Scissors,
  RotateCw,
  FileMinus,
  Copy,
  ListOrdered,
  Crop,
  Stamp,
  Hash,
  FilePen,
  Images,
  Code,
  FileCode,
  TextSearch,
  FormInput,
  ListChecks,
  Layers,
  Scaling,
  Maximize2,
  type LucideIcon,
} from 'lucide-react';
import { consoleToolUrl } from '@/lib/links';
import { TOOL_GROUPS } from '@/lib/tools';

const icons: Record<string, LucideIcon> = {
  merge: Combine,
  split: Scissors,
  rotate: RotateCw,
  'remove-pages': FileMinus,
  'extract-pages': Copy,
  reorder: ListOrdered,
  crop: Crop,
  watermark: Stamp,
  'page-numbers': Hash,
  metadata: FilePen,
  'images-to-pdf': Images,
  'html-to-pdf': Code,
  'markdown-to-pdf': FileCode,
  'extract-text': TextSearch,
  'forms-fill': FormInput,
  'forms-extract': ListChecks,
  'forms-flatten': Layers,
  'resize-pages': Scaling,
  'page-size-convert': Maximize2,
};

export function ToolWall() {
  return (
    <div className="grid gap-8 lg:gap-3">
      {TOOL_GROUPS.map((group) => (
        <div key={group.label} className="grid gap-3 lg:grid-cols-[9rem_minmax(0,1fr)]">
          <h3 className="text-xl font-semibold tracking-[-0.015em] lg:pt-4">{group.label}</h3>
          <ul className="grid grid-cols-2 gap-2 lg:grid-cols-3">
            {group.tools.map((tool) => {
              const Icon = icons[tool.id] ?? FilePen;
              return (
                <li key={tool.id}>
                  <a
                    href={consoleToolUrl(tool.id)}
                    className="group grid h-full grid-cols-[auto_minmax(0,1fr)] content-center items-center gap-x-2.5 gap-y-1 rounded-xl bg-raised p-3 leading-snug transition-colors hover:bg-accent hover:text-on-accent focus-visible:bg-accent focus-visible:text-on-accent sm:gap-x-4 sm:gap-y-0 sm:p-4"
                  >
                    <Icon
                      aria-hidden="true"
                      className="size-5 text-accent-ink group-hover:text-on-accent group-focus-visible:text-on-accent sm:row-span-2"
                    />
                    <span className="font-semibold max-sm:text-[0.9375rem]">{tool.title}</span>
                    <span className="text-soft group-hover:text-on-accent group-focus-visible:text-on-accent max-sm:col-span-2 max-sm:text-sm max-sm:leading-snug sm:text-[0.9375rem]">
                      {tool.description}
                    </span>
                  </a>
                </li>
              );
            })}
          </ul>
        </div>
      ))}
    </div>
  );
}
