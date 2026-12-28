'use client';

import { type CSSProperties, type PointerEvent, useRef, useState } from 'react';

import { ReportPage } from '@/components/report-page';

const ROWS = ['top', 'middle', 'bottom'];
const COLUMNS = ['left', 'center', 'right'];

interface Mark {
  id: number;
  x: number;
  y: number;
  text: string;
  rotation: number;
  opacity: number;
}

const START: Mark[] = [{ id: 0, x: 0.5, y: 0.5, text: 'DRAFT', rotation: 20, opacity: 0.8 }];

/** A page to stamp. The request on the left keeps up with the last stamp. */
export function StampPad() {
  const [text, setText] = useState('DRAFT');
  const [rotation, setRotation] = useState(20);
  const [opacity, setOpacity] = useState(0.8);
  const [marks, setMarks] = useState(START);
  const [hits, setHits] = useState(0);
  const ghost = useRef<HTMLSpanElement>(null);
  const page = useRef<HTMLButtonElement>(null);
  const word = text.trim() || 'DRAFT';
  const last = marks.at(-1);

  const stamp = (x: number, y: number) => {
    setHits(hits + 1);
    setMarks([...marks.slice(-17), { id: hits + 1, x, y, text: word, rotation, opacity }]);
  };

  const place = (event: PointerEvent<HTMLButtonElement>) => {
    const box = event.currentTarget.getBoundingClientRect();
    ghost.current?.style.setProperty('left', `${event.clientX - box.left}px`);
    ghost.current?.style.setProperty('top', `${event.clientY - box.top}px`);
  };

  const third = (value: number) => Math.min(2, Math.floor(value * 3));
  const request = {
    text: last?.text ?? word,
    position: last ? `${ROWS[third(last.y)]}-${COLUMNS[third(last.x)]}` : 'middle-center',
    rotation: last?.rotation ?? rotation,
    opacity: last?.opacity ?? opacity,
  };

  return (
    <div className="pad">
      <div>
        <h2 className="title">Go on, stamp it.</h2>
        <div className="mt-7 grid gap-5">
          <label className="grid gap-2 font-medium">
            Your word
            <input
              value={text}
              maxLength={12}
              onChange={(event) => setText(event.target.value.toUpperCase())}
              className="pad-word"
              spellCheck={false}
            />
          </label>
          <div className="grid gap-x-8 gap-y-3 sm:grid-cols-2">
            <label className="grid font-medium">
              <span className="flex justify-between">
                Angle <span className="tabular-nums">{rotation}°</span>
              </span>
              <input
                type="range"
                min={-90}
                max={90}
                step={5}
                value={rotation}
                onChange={(event) => setRotation(Number(event.target.value))}
              />
            </label>
            <label className="grid font-medium">
              <span className="flex justify-between">
                Opacity <span className="tabular-nums">{Math.round(opacity * 100)}%</span>
              </span>
              <input
                type="range"
                min={0.1}
                max={1}
                step={0.05}
                value={opacity}
                onChange={(event) => setOpacity(Number(event.target.value))}
              />
            </label>
          </div>
        </div>
        <pre
          className="terminal mt-5 overflow-x-auto rounded-xl bg-page px-4 py-3.5 text-soft"
          aria-live="polite"
        >
          <span className="text-ink">POST /api/v1/edit/watermark</span>
          {`\n${JSON.stringify(request, null, 2)}`}
        </pre>
      </div>

      <div className="grid justify-items-center gap-2">
        <button
          ref={page}
          type="button"
          aria-label={`Stamp ${word} on the page`}
          onPointerMove={place}
          onClick={(event) => {
            const box = event.currentTarget.getBoundingClientRect();
            // A key press has no position, so it stamps the middle.
            const keyed = event.detail === 0;
            stamp(
              keyed ? 0.5 : (event.clientX - box.left) / box.width,
              keyed ? 0.5 : (event.clientY - box.top) / box.height,
            );
            page.current?.animate(
              [
                { transform: 'none' },
                { transform: 'translateY(10px) rotate(-0.8deg) scale(0.985)', offset: 0.35 },
                { transform: 'translateY(-3px) rotate(0.3deg)', offset: 0.7 },
                { transform: 'none' },
              ],
              {
                duration: window.matchMedia('(prefers-reduced-motion: reduce)').matches ? 0 : 280,
                easing: 'ease-out',
              },
            );
          }}
          className="pad-sheet"
        >
          <ReportPage index={3} />
          {marks.map((mark) => (
            <span
              key={mark.id}
              className="pad-mark"
              style={
                {
                  left: `${mark.x * 100}%`,
                  top: `${mark.y * 100}%`,
                  opacity: mark.opacity,
                  // PDF angles run counterclockwise.
                  '--turn': `${-mark.rotation}deg`,
                } as CSSProperties
              }
            >
              {mark.text}
            </span>
          ))}
          <span
            ref={ghost}
            className="pad-mark pad-ghost"
            style={{ '--turn': `${-rotation}deg` } as CSSProperties}
          >
            {word}
          </span>
        </button>
        <button
          type="button"
          onClick={() => setMarks([])}
          disabled={marks.length === 0}
          className="h-11 rounded-lg px-4 font-medium underline underline-offset-4 disabled:invisible"
        >
          Get a clean page
        </button>
      </div>
    </div>
  );
}
