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
  ArrowUpRight,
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
    <div className="tool-directory">
      {TOOL_GROUPS.map((group) => (
        <div key={group.label}>
          <h3>{group.label}</h3>
          <ul>
            {group.tools.map((tool) => {
              const Icon = icons[tool.id] ?? FilePen;
              return (
                <li key={tool.id}>
                  <a href={consoleToolUrl(tool.id)}>
                    <Icon aria-hidden="true" />
                    <span>
                      {tool.title}
                      <small>{tool.description}</small>
                    </span>
                    <ArrowUpRight aria-hidden="true" />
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
