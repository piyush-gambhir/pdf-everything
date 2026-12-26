'use client';

import { type CSSProperties, useRef, useState } from 'react';

import { consoleToolUrl } from '@/lib/links';
import { TOOL_GROUPS } from '@/lib/tools';

const COLORS = ['#ff7350', '#ffc83d', '#6f9cff', '#4fd68c', '#bb9bff'];
const TOOLS = TOOL_GROUPS.flatMap((group, index) =>
  group.tools.map((tool) => ({ ...tool, color: COLORS[index]! })),
);

/** All the tools in one run of large type. A note with the details follows the cursor. */
export function ToolWall() {
  const [active, setActive] = useState<(typeof TOOLS)[number]>();
  const wall = useRef<HTMLDivElement>(null);
  const note = useRef<HTMLDivElement>(null);

  const move = (x: number, y: number) => {
    const box = wall.current!.getBoundingClientRect();
    const left = Math.min(Math.max(x - box.left, 150), box.width - 150);
    note.current!.style.translate = `${left}px ${y - box.top}px`;
  };

  return (
    <div
      ref={wall}
      className="wall"
      data-active={active ? '' : undefined}
      onPointerMove={(event) => event.pointerType === 'mouse' && move(event.clientX, event.clientY)}
      onPointerLeave={() => setActive(undefined)}
    >
      <ul>
        {TOOLS.map((tool) => (
          <li key={tool.id} style={{ '--tool': tool.color } as CSSProperties}>
            <a
              href={consoleToolUrl(tool.id)}
              onPointerEnter={(event) => event.pointerType === 'mouse' && setActive(tool)}
              onFocus={(event) => {
                const box = event.currentTarget.getBoundingClientRect();
                move(box.left + box.width / 2, box.bottom);
                setActive(tool);
              }}
              onBlur={() => setActive(undefined)}
            >
              {tool.title}
            </a>
            <p>{tool.description}</p>
          </li>
        ))}
      </ul>
      <div ref={note} aria-hidden className="wall-note">
        <div key={active?.id} style={{ background: active?.color }}>
          {active?.description}
        </div>
      </div>
    </div>
  );
}
