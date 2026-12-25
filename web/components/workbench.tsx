'use client';

import { useEffect, useRef, useState } from 'react';
import { Check, FileText } from 'lucide-react';

import { ReportPage } from '@/components/report-page';

type Placement = { x: number; y: number; rotate?: number };

interface Operation {
  id: string;
  label: string;
  endpoint: string;
  input: string;
  options: [name: string, value: string][];
  json: string;
  result: string;
  before: Placement[];
  after: Placement[];
  overlay?: 'watermark' | 'numbers';
}

const SLOTS: Placement[] = [0, 1, 2, 3, 4, 5].map((slot) => ({
  x: 8 + (slot % 3) * 31,
  y: slot < 3 ? 5.5 : 53,
}));

const grid = (order = [0, 1, 2, 3, 4, 5]) => order.map((slot) => SLOTS[slot]!);

const STACKS: Placement[] = [0, 1, 2, 3, 4, 5].map((page) => ({
  x: (page < 3 ? 19 : 55) + (page % 3) * 1.6,
  y: 27 + (page % 3) * 2.2,
}));

const OPERATIONS: Operation[] = [
  {
    id: 'merge',
    label: 'Merge',
    endpoint: '/api/v1/organize/merge',
    input: 'report.pdf, appendix.pdf',
    options: [['Files', '2, in this order']],
    json: '{}',
    result: 'One PDF, 6 pages',
    before: STACKS,
    after: grid(),
  },
  {
    id: 'split',
    label: 'Split',
    endpoint: '/api/v1/organize/split',
    input: 'report.pdf',
    options: [
      ['Mode', 'Page ranges'],
      ['Ranges', '1-3, 4-6'],
    ],
    json: '{\n  "mode": "ranges",\n  "ranges": ["1-3", "4-6"]\n}',
    result: 'Two PDFs, 3 pages each',
    before: grid(),
    after: STACKS,
  },
  {
    id: 'reorder',
    label: 'Reorder',
    endpoint: '/api/v1/organize/reorder',
    input: 'report.pdf',
    options: [['Order', '1, 3, 4, 2, 6, 5']],
    json: '{\n  "order": [1, 3, 4, 2, 6, 5]\n}',
    result: '6 pages in a new order',
    before: grid(),
    after: grid([0, 3, 1, 2, 5, 4]),
  },
  {
    id: 'rotate',
    label: 'Rotate',
    endpoint: '/api/v1/organize/rotate',
    input: 'report.pdf',
    options: [
      ['Angle', '90°'],
      ['Pages', '3, 5'],
    ],
    json: '{\n  "angle": 90,\n  "pages": "3, 5"\n}',
    result: 'Pages 3 and 5 turned',
    before: grid(),
    after: grid().map((place, index) => (index === 2 || index === 4 ? { ...place, rotate: 90 } : place)),
  },
  {
    id: 'watermark',
    label: 'Watermark',
    endpoint: '/api/v1/edit/watermark',
    input: 'report.pdf',
    options: [
      ['Text', 'DRAFT'],
      ['Rotation', '-45°'],
      ['Opacity', '25%'],
    ],
    json: '{\n  "text": "DRAFT",\n  "rotation": -45,\n  "opacity": 0.25\n}',
    result: 'Stamped on 6 pages',
    before: grid(),
    after: grid(),
    overlay: 'watermark',
  },
  {
    id: 'page-numbers',
    label: 'Page numbers',
    endpoint: '/api/v1/edit/page-numbers',
    input: 'report.pdf',
    options: [
      ['Format', '1 of 6'],
      ['Position', 'Bottom center'],
    ],
    json: '{\n  "format": "n_of_m",\n  "position": "bottom-center"\n}',
    result: 'Numbered 1 of 6 to 6 of 6',
    before: grid(),
    after: grid(),
    overlay: 'numbers',
  },
];

export function Workbench() {
  const [active, setActive] = useState(0);
  const [applied, setApplied] = useState(false);
  const [touched, setTouched] = useState(false);
  const [visible, setVisible] = useState(false);
  const root = useRef<HTMLDivElement>(null);
  const operation = OPERATIONS[active]!;
  const placements = applied ? operation.after : operation.before;

  useEffect(() => {
    const observer = new IntersectionObserver(([entry]) => setVisible(entry!.isIntersecting), { threshold: 0.3 });
    if (root.current) observer.observe(root.current);
    return () => observer.disconnect();
  }, []);

  // Apply the operation, then move to the next one until someone takes over.
  useEffect(() => {
    if (!visible) return;
    const apply = setTimeout(() => setApplied(true), 1000);
    const still = window.matchMedia('(prefers-reduced-motion: reduce)').matches;
    const next =
      touched || still
        ? undefined
        : setTimeout(() => {
            setApplied(false);
            setActive((index) => (index + 1) % OPERATIONS.length);
          }, 4600);
    return () => {
      clearTimeout(apply);
      clearTimeout(next);
    };
  }, [active, touched, visible]);

  const select = (index: number) => {
    setTouched(true);
    if (index === active) return;
    setApplied(false);
    setActive(index);
  };

  return (
    <div ref={root} className="frame">
      <div className="flex items-center gap-4 border-b px-3 py-2.5">
        <div
          role="group"
          aria-label="Try an operation"
          className="flex min-w-0 gap-1 overflow-x-auto [scrollbar-width:none]"
        >
          {OPERATIONS.map((item, index) => (
            <button
              key={item.id}
              type="button"
              aria-pressed={index === active}
              onClick={() => select(index)}
              className="segment"
            >
              {item.label}
            </button>
          ))}
        </div>
      </div>

      <div className="grid lg:grid-cols-[minmax(0,1fr)_20rem]">
        <div className="bg-surface-1 px-0 sm:px-10 lg:px-14">
          <div className="relative mx-auto aspect-[1.27/1] w-full max-w-[46rem]" aria-hidden>
            {placements.map((place, index) => (
              <div
                key={index}
                className="absolute w-[22%] transition-[left,top,transform] duration-700 ease-[cubic-bezier(0.3,0.9,0.25,1)]"
                style={{
                  left: `${place.x}%`,
                  top: `${place.y}%`,
                  transform: `rotate(${place.rotate ?? 0}deg)`,
                  transitionDelay: `${index * 30}ms`,
                }}
              >
                <div className="relative overflow-hidden rounded-[2px] bg-white shadow-[0_0_0_1px_rgb(0_0_0/0.07),0_6px_16px_-6px_rgb(0_0_0/0.16)]">
                  <ReportPage index={index} />
                  <span
                    className="absolute inset-0 grid place-items-center text-[clamp(0.9rem,3.1vw,2.4rem)] font-bold text-[#c8371f] transition-opacity duration-500"
                    style={{ opacity: applied && operation.overlay === 'watermark' ? 0.32 : 0 }}
                  >
                    <span className="-rotate-45">DRAFT</span>
                  </span>
                  <span
                    className="absolute inset-x-0 bottom-[3%] text-center text-[clamp(0.35rem,0.8vw,0.625rem)] font-medium text-[#1c1c1c] transition-opacity duration-500"
                    style={{ opacity: applied && operation.overlay === 'numbers' ? 1 : 0 }}
                  >
                    {index + 1} of 6
                  </span>
                </div>
              </div>
            ))}
          </div>
        </div>

        <div className="flex flex-col border-t text-sm lg:border-t-0 lg:border-l">
          <div className="p-5">
            <p className="font-medium">{operation.label}</p>
            <dl className="mt-3">
              {[['Input', operation.input], ...operation.options].map(([name, value]) => (
                <div key={name} className="flex justify-between gap-4 py-1.5">
                  <dt className="text-muted-foreground">{name}</dt>
                  <dd className="text-right">{value}</dd>
                </div>
              ))}
            </dl>
          </div>
          <div className="flex-1 border-t p-5">
            <p className="text-muted-foreground">Same thing over HTTP</p>
            <div className="mt-3 min-h-28 font-mono text-xs leading-relaxed lg:min-h-36">
              <p className="break-all">
                <span className="text-brand">POST</span> {operation.endpoint}
              </p>
              <pre className="mt-2 whitespace-pre-wrap text-muted-foreground">{operation.json}</pre>
            </div>
          </div>
          <div className="flex items-center gap-3 border-t p-5">
            {applied ? (
              <Check aria-hidden className="size-4 shrink-0 text-brand" />
            ) : (
              <FileText aria-hidden className="size-4 shrink-0 text-muted-foreground" />
            )}
            <span className={applied ? 'font-medium' : 'text-muted-foreground'}>
              {applied ? operation.result : 'Ready'}
            </span>
          </div>
        </div>
      </div>
    </div>
  );
}
